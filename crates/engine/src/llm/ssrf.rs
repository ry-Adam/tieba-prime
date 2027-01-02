//! 模型服务 Base URL 规范化、候选探测路径与 DNS 固定 SSRF 防护

use std::net::{IpAddr, SocketAddr};

use tieba_prime_domain::{DiscoveredModel, ModelProtocol};
use url::Url;

use crate::EngineError;
use crate::catalog::{active_catalog, resolve_model_profile};

pub(super) fn trim_base(url: &str) -> &str {
    url.trim().trim_end_matches('/')
}

pub(super) fn is_blocked_metadata_or_link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || oct[0] == 0
                || (oct[0] == 100 && (64..=127).contains(&oct[1]))
                || oct[0] >= 240
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            // 保留 ::1（本地 Ollama 等），仅检查非 ::1 的 IPv4-compatible / 6to4 / NAT64 映射地址
            let is_compat_v4 = !v6.is_loopback()
                && seg[..6] == [0; 6]
                && (seg[6] != 0 || seg[7] != 0)
                && is_blocked_metadata_or_link_local(IpAddr::V4(std::net::Ipv4Addr::new(
                    (seg[6] >> 8) as u8,
                    seg[6] as u8,
                    (seg[7] >> 8) as u8,
                    seg[7] as u8,
                )));
            let is_6to4_blocked = seg[0] == 0x2002
                && is_blocked_metadata_or_link_local(IpAddr::V4(std::net::Ipv4Addr::new(
                    (seg[1] >> 8) as u8,
                    seg[1] as u8,
                    (seg[2] >> 8) as u8,
                    seg[2] as u8,
                )));
            let is_nat64_blocked = seg[0] == 0x0064
                && seg[1] == 0xff9b
                && (seg[2] == 0x0000 || seg[2] == 0x0001);
            v6.is_unicast_link_local()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xffc0) == 0xfec0 // deprecated site-local fec0::/10
                || is_nat64_blocked
                || is_compat_v4
                || is_6to4_blocked
                || v6.to_ipv4_mapped()
                    .is_some_and(|v4| is_blocked_metadata_or_link_local(IpAddr::V4(v4)))
        }
    }
}

pub(super) fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()),
    }
}

pub(super) fn normalize_host_for_check(host: &str) -> String {
    host.trim()
        .trim_matches(|c| c == '[' || c == ']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

/// 判断主机名或 IP 字面量是否为显式配置的本机回环地址（用于保留 Ollama 本地模型等合法用法）
pub(super) fn is_explicit_loopback_host(host: &str) -> bool {
    let h = normalize_host_for_check(host);
    h == "localhost" || h.parse::<IpAddr>().is_ok_and(is_loopback_ip)
}

/// 校验 DNS 解析得到的地址集合，防止非显式回环域名通过 DNS 重绑定访问内网/云元数据/回环地址
pub(super) fn validate_resolved_provider_addrs(
    host_lower: &str,
    addrs: Vec<SocketAddr>,
) -> Result<Vec<SocketAddr>, EngineError> {
    if addrs.is_empty() {
        return Err(EngineError::InvalidInput(format!(
            "无法解析模型服务域名：{host_lower}"
        )));
    }
    if host_lower == "localhost" {
        if addrs.iter().any(|a| !is_loopback_ip(a.ip())) {
            return Err(EngineError::InvalidInput(
                "localhost 解析结果包含非回环地址，已拒绝连接".to_string(),
            ));
        }
        return Ok(addrs);
    }
    if addrs
        .iter()
        .any(|a| crate::qr::is_private_or_reserved_ip(a.ip()))
    {
        return Err(EngineError::InvalidInput(format!(
            "出于安全考虑，模型服务域名「{host_lower}」解析到内网、回环、链路本地或云元数据地址，已拒绝连接"
        )));
    }
    Ok(addrs)
}

/// 校验模型接口 URL 并在非显式 IP 字面量场景下执行异步 DNS 解析，返回待固定的地址列表
pub async fn resolve_and_validate_provider_url(
    raw_url: &str,
) -> Result<(Url, Option<(String, Vec<SocketAddr>)>), EngineError> {
    let parsed = Url::parse(raw_url)
        .map_err(|e| EngineError::InvalidInput(format!("模型接口地址格式无效：{e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(EngineError::InvalidInput(
            "模型接口仅支持 http:// 或 https:// 协议".to_string(),
        ));
    }
    let raw_host = parsed
        .host_str()
        .ok_or_else(|| EngineError::InvalidInput("模型接口地址缺少主机名".to_string()))?;
    let host_lower = normalize_host_for_check(raw_host);
    if host_lower.is_empty() {
        return Err(EngineError::InvalidInput("模型接口地址缺少有效主机名".to_string()));
    }

    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if is_blocked_metadata_or_link_local(ip) {
            return Err(EngineError::InvalidInput(
                "出于安全考虑，不允许使用链路本地、未指定或云元数据地址作为模型接口".to_string(),
            ));
        }
        return Ok((parsed, None));
    }

    if !is_explicit_loopback_host(&host_lower) && host_lower.ends_with(".internal") {
        return Err(EngineError::InvalidInput(
            "出于安全考虑，不允许使用内网保留域名作为模型接口".to_string(),
        ));
    }

    let port = parsed
        .port_or_known_default()
        .unwrap_or(if parsed.scheme() == "https" { 443 } else { 80 });
    let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host_lower.as_str(), port))
        .await
        .map_err(|e| EngineError::InvalidInput(format!("解析模型服务域名失败：{e}")))?
        .collect();
    let safe_addrs = validate_resolved_provider_addrs(&host_lower, resolved)?;
    Ok((parsed, Some((host_lower, safe_addrs))))
}

pub(super) fn is_local_or_lan_host(raw_without_scheme: &str) -> bool {
    let authority = raw_without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    let host_only = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else if authority.matches(':').count() == 1 {
        authority.split(':').next().unwrap_or("")
    } else {
        authority
    };
    let h = host_only.to_ascii_lowercase();
    if h == "localhost" || h == "::1" || h.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                let oct = v4.octets();
                oct[0] == 127
                    || oct[0] == 10
                    || (oct[0] == 192 && oct[1] == 168)
                    || (oct[0] == 172 && (16..=31).contains(&oct[1]))
            }
            IpAddr::V6(v6) => v6.is_loopback(),
        };
    }
    false
}

fn ends_with_version_segment(path: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    let seg = trimmed.rsplit('/').next().unwrap_or("");
    if let Some(rest) = seg.strip_prefix('v') {
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
    } else {
        false
    }
}

fn strip_last_path_segment(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let path = parsed.path().trim_end_matches('/');
    if path.is_empty() || path == "/" {
        return None;
    }
    let idx = path.rfind('/')?;
    let parent = &path[..idx];
    let mut origin = format!("{}://{}", parsed.scheme(), parsed.host_str()?);
    if let Some(port) = parsed.port() {
        origin.push_str(&format!(":{port}"));
    }
    if parent.is_empty() {
        Some(origin)
    } else {
        Some(format!("{origin}{parent}"))
    }
}

fn url_origin(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let mut origin = format!("{}://{}", parsed.scheme(), parsed.host_str()?);
    if let Some(port) = parsed.port() {
        origin.push_str(&format!(":{port}"));
    }
    Some(origin)
}

/// 傻瓜式清洗模型服务 Base URL（保留合法厂商前缀，剥离误粘末端路径，自动补 http/https，拒绝非法协议）
pub fn normalize_provider_base_url(
    protocol: ModelProtocol,
    raw: &str,
) -> Result<String, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError::InvalidInput("接口地址不能为空".to_string()));
    }

    let with_scheme = if let Some((scheme, _)) = trimmed.split_once("://") {
        let lower = scheme.to_ascii_lowercase();
        if lower != "http" && lower != "https" {
            return Err(EngineError::InvalidInput(format!(
                "仅支持 http:// 或 https:// 接口地址，不支持 {scheme}://"
            )));
        }
        trimmed.to_string()
    } else {
        let lower = trimmed.to_ascii_lowercase();
        for forbidden in ["file:", "javascript:", "data:", "ftp:", "ws:", "wss:"] {
            if lower.starts_with(forbidden) {
                return Err(EngineError::InvalidInput(
                    "仅支持 http:// 或 https:// 接口地址".to_string(),
                ));
            }
        }
        let scheme = if is_local_or_lan_host(trimmed) {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{trimmed}")
    };

    let mut parsed = Url::parse(&with_scheme)
        .map_err(|e| EngineError::InvalidInput(format!("接口地址格式无效：{e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(EngineError::InvalidInput(
            "仅支持包含有效域名的 http:// 或 https:// 接口地址".to_string(),
        ));
    }
    let host_trimmed = parsed
        .host_str()
        .unwrap_or_default()
        .trim_matches(|c| c == '[' || c == ']')
        .trim_end_matches('.');
    if let Ok(ip) = host_trimmed.parse::<IpAddr>()
        && is_blocked_metadata_or_link_local(ip)
    {
        return Err(EngineError::InvalidInput(
            "出于安全考虑，不允许使用链路本地或云元数据地址作为模型接口".to_string(),
        ));
    }
    parsed.set_query(None);
    parsed.set_fragment(None);

    let mut origin = format!(
        "{}://{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or_default()
    );
    if let Some(port) = parsed.port() {
        origin.push_str(&format!(":{port}"));
    }
    let mut path = parsed.path().trim_end_matches('/').to_string();

    // 剥离用户常见误粘贴的完整末端接口路径（保留 /compatible-mode/v1、/api/paas/v4、/api/v3、/openai/v1 等合法前缀）
    let suffixes = [
        ":streamgeneratecontent",
        ":generatecontent",
        "/chat/completions",
        "/responses",
        "/messages",
        "/models",
        "/api/chat",
        "/api/tags",
    ];
    loop {
        let lower = path.to_ascii_lowercase();
        if let Some(suffix) = suffixes.iter().find(|s| lower.ends_with(*s)) {
            path.truncate(path.len() - suffix.len());
            path = path.trim_end_matches('/').to_string();
            continue;
        }
        if protocol == ModelProtocol::Gemini
            && let Some(pos) = lower.find("/models/")
        {
            let before = path[..pos].trim_end_matches('/');
            if before.to_ascii_lowercase().ends_with("/v1beta")
                || before.to_ascii_lowercase().ends_with("/v1")
                || before.is_empty()
            {
                path = before.to_string();
                continue;
            }
        }
        break;
    }

    if path.is_empty() {
        Ok(origin)
    } else {
        Ok(format!("{origin}{path}"))
    }
}

/// 生成按协议向上/向下探测的候选 Base URL 链（去重保序，最多 6 个防放大）
pub fn candidate_base_urls(
    protocol: ModelProtocol,
    raw: &str,
) -> Result<Vec<String>, EngineError> {
    let base = normalize_provider_base_url(protocol, raw)?;
    let parsed = Url::parse(&base)
        .map_err(|e| EngineError::InvalidInput(format!("接口地址格式无效：{e}")))?;
    let path = parsed.path().trim_end_matches('/');
    let origin = url_origin(&base).unwrap_or_else(|| base.clone());

    let mut out: Vec<String> = Vec::with_capacity(6);
    let mut push = |u: String| {
        let clean = u.trim_end_matches('/').to_string();
        if !clean.is_empty() && !out.contains(&clean) && out.len() < 6 {
            out.push(clean);
        }
    };

    match protocol {
        ModelProtocol::OpenAiCompat => {
            push(base.clone());
            if !ends_with_version_segment(path) {
                push(format!("{base}/v1"));
            }
            if path.ends_with("/v1")
                && let Some(parent) = strip_last_path_segment(&base)
            {
                push(parent);
            }
            if !path.is_empty() && path != "/v1" {
                push(format!("{origin}/v1"));
            }
            if !path.ends_with("/api/v1") {
                push(format!("{base}/api/v1"));
            }
            push(format!("{origin}/api/v1"));
        }
        ModelProtocol::Anthropic => {
            push(base.clone());
            if path.ends_with("/v1") {
                if let Some(parent) = strip_last_path_segment(&base) {
                    push(parent);
                }
            } else {
                push(format!("{base}/v1"));
            }
        }
        ModelProtocol::Gemini => {
            push(base.clone());
            let lower_path = path.to_ascii_lowercase();
            let parent = if lower_path.ends_with("/v1beta") || lower_path.ends_with("/v1") {
                strip_last_path_segment(&base).unwrap_or_else(|| origin.clone())
            } else {
                base.clone()
            };
            push(format!("{parent}/v1beta"));
            push(format!("{parent}/v1"));
            push(parent);
        }
        ModelProtocol::Ollama => {
            let root = if path.ends_with("/v1") {
                strip_last_path_segment(&base).unwrap_or_else(|| base.clone())
            } else {
                base.clone()
            };
            push(root.clone());
            push(format!("{root}/v1"));
            push(base);
        }
    }

    Ok(out)
}

pub(super) fn normalized_base_or_trim(protocol: ModelProtocol, raw: &str) -> String {
    normalize_provider_base_url(protocol, raw).unwrap_or_else(|_| trim_base(raw).to_string())
}

pub(super) fn infer_discovered_model(
    protocol: ModelProtocol,
    base_url: &str,
    id: String,
    display_name: Option<String>,
) -> DiscoveredModel {
    let profile = resolve_model_profile(&active_catalog(), protocol, base_url, &id);
    let label = display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| id.clone());
    DiscoveredModel {
        id,
        label,
        display_name,
        group: profile.group,
        supports_vision: profile.supports_vision,
        supports_tools: profile.supports_tools,
        supports_reasoning: profile.supports_reasoning,
    }
}

