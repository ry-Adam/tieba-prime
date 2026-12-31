//! 数据驱动的模型厂商与能力规则目录（内置基线 + 在线同步合并 + 安全校验）

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use chrono::Utc;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::Value;
use tieba_prime_domain::{ModelCapabilityRule, ModelProtocol, ProviderCatalog, VendorPreset};
use url::Url;

use crate::EngineError;
use crate::qr::{is_private_or_reserved_ip, select_safe_public_addr};

/// 默认在线模型目录同步源（开源社区每日维护的 models.dev API）
pub const DEFAULT_MODELS_DEV_URL: &str = "https://models.dev/api.json";

/// 远程目录响应体硬上限：4 MiB
pub const MAX_CATALOG_BYTES: usize = 4 * 1024 * 1024;

const BUILTIN_CATALOG_JSON: &str = include_str!("catalog/provider_catalog.json");

static BUILTIN_CATALOG: OnceLock<ProviderCatalog> = OnceLock::new();
static ACTIVE_CATALOG: OnceLock<RwLock<ProviderCatalog>> = OnceLock::new();

/// 目录合并统计信息
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CatalogMergeStats {
    pub added_vendors: u32,
    pub updated_vendors: u32,
    pub added_rules: u32,
    pub updated_rules: u32,
}

/// 由目录规则解析出的模型能力与思考适配画像
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedModelProfile {
    pub group: String,
    pub supports_vision: bool,
    pub supports_tools: bool,
    pub supports_reasoning: bool,
    pub thinking_adapter: String,
    pub uses_max_completion_tokens: bool,
    pub disallows_temperature_when_thinking: bool,
}

/// 获取内置基线目录（断网离线兜底）
pub fn builtin_catalog() -> ProviderCatalog {
    BUILTIN_CATALOG
        .get_or_init(|| {
            serde_json::from_str::<ProviderCatalog>(BUILTIN_CATALOG_JSON)
                .expect("内置 provider_catalog.json 必须是合法 JSON")
        })
        .clone()
}

fn active_lock() -> &'static RwLock<ProviderCatalog> {
    ACTIVE_CATALOG.get_or_init(|| RwLock::new(builtin_catalog()))
}

/// 获取当前进程生效的目录（内置基线 + 已加载的本地同步增量）
pub fn active_catalog() -> ProviderCatalog {
    active_lock()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// 更新当前进程生效的目录
pub fn set_active_catalog(catalog: ProviderCatalog) {
    let mut guard = active_lock().write().unwrap_or_else(|e| e.into_inner());
    *guard = catalog;
}

/// 重置为内置基线目录（主要用于测试隔离）
pub fn reset_active_catalog() {
    set_active_catalog(builtin_catalog());
}

fn normalize_non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn is_valid_http_or_https_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw.trim()) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
}

fn default_adapter_for_protocol(protocol: ModelProtocol) -> &'static str {
    match protocol {
        ModelProtocol::OpenAiCompat => "openai_effort",
        ModelProtocol::Anthropic => "anthropic_budget",
        ModelProtocol::Gemini => "gemini_budget",
        ModelProtocol::Ollama => "ollama_think",
    }
}

fn extract_host_lower(raw: &str) -> String {
    Url::parse(raw.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default()
}

/// 按规则与厂商预设解析指定模型的分组、能力标签和思考参数适配器
pub fn resolve_model_profile(
    catalog: &ProviderCatalog,
    protocol: ModelProtocol,
    base_url: &str,
    model_id: &str,
) -> ResolvedModelProfile {
    let url_lower = base_url.trim().to_ascii_lowercase();
    let host_lower = extract_host_lower(base_url);
    let model_lower = model_id.trim().to_ascii_lowercase();

    let mut group: Option<String> = None;
    let mut supports_vision: Option<bool> = None;
    let mut supports_tools: Option<bool> = None;
    let mut supports_reasoning: Option<bool> = None;
    let mut url_adapter: Option<String> = None;
    let mut model_adapter: Option<String> = None;
    let mut uses_max_completion_tokens: Option<bool> = None;
    let mut disallows_temperature_when_thinking: Option<bool> = None;

    for rule in &catalog.capability_rules {
        let has_url_cond = !rule.match_url_substrings.is_empty();
        let has_model_cond =
            !rule.match_prefixes.is_empty() || !rule.match_substrings.is_empty();

        let url_matched = has_url_cond
            && rule
                .match_url_substrings
                .iter()
                .any(|sub| !sub.is_empty() && url_lower.contains(&sub.to_ascii_lowercase()));

        let model_matched = has_model_cond
            && (rule
                .match_prefixes
                .iter()
                .any(|p| !p.is_empty() && model_lower.starts_with(&p.to_ascii_lowercase()))
                || rule
                    .match_substrings
                    .iter()
                    .any(|s| !s.is_empty() && model_lower.contains(&s.to_ascii_lowercase())));

        let matched = match (has_url_cond, has_model_cond) {
            (true, false) => url_matched,
            (false, true) => model_matched,
            (true, true) => url_matched && model_matched,
            (false, false) => false,
        };
        if !matched {
            continue;
        }

        if group.is_none() {
            group = rule.group.clone();
        }
        if supports_vision.is_none() {
            supports_vision = rule.supports_vision;
        }
        if supports_tools.is_none() {
            supports_tools = rule.supports_tools;
        }
        if supports_reasoning.is_none() {
            supports_reasoning = rule.supports_reasoning;
        }
        if uses_max_completion_tokens.is_none() {
            uses_max_completion_tokens = rule.uses_max_completion_tokens;
        }
        if disallows_temperature_when_thinking.is_none() {
            disallows_temperature_when_thinking = rule.disallows_temperature_when_thinking;
        }
        if let Some(adapter) = &rule.thinking_adapter {
            if has_url_cond && !has_model_cond {
                if url_adapter.is_none() {
                    url_adapter = Some(adapter.clone());
                }
            } else if model_adapter.is_none() {
                model_adapter = Some(adapter.clone());
            }
        }
    }

    let vendor_adapter = if !host_lower.is_empty() {
        catalog.vendors.iter().find_map(|v| {
            let vh = extract_host_lower(&v.base_url);
            (!vh.is_empty() && vh == host_lower)
                .then(|| v.thinking_adapter.clone())
                .flatten()
        })
    } else {
        None
    };

    // 网关 URL 显式适配规则 > 模型级适配规则 > 厂商预设 > 协议默认
    let thinking_adapter = url_adapter
        .or(model_adapter)
        .or(vendor_adapter)
        .unwrap_or_else(|| default_adapter_for_protocol(protocol).to_string());

    let default_group = match protocol {
        ModelProtocol::Anthropic => "Claude",
        ModelProtocol::Gemini => "Gemini",
        ModelProtocol::Ollama => "本地",
        ModelProtocol::OpenAiCompat => "其他",
    };

    ResolvedModelProfile {
        group: group.unwrap_or_else(|| default_group.to_string()),
        supports_vision: supports_vision.unwrap_or(matches!(
            protocol,
            ModelProtocol::Anthropic | ModelProtocol::Gemini
        )),
        supports_tools: supports_tools.unwrap_or(!matches!(protocol, ModelProtocol::Ollama)),
        supports_reasoning: supports_reasoning.unwrap_or(false),
        thinking_adapter,
        uses_max_completion_tokens: uses_max_completion_tokens.unwrap_or(false),
        disallows_temperature_when_thinking: disallows_temperature_when_thinking.unwrap_or(false),
    }
}

/// 按 `id` 增量合并目录：保留已有全部厂商与规则，更新同 `id` 项并追加新项
pub fn merge_catalogs(
    base: &ProviderCatalog,
    incoming: &ProviderCatalog,
) -> (ProviderCatalog, CatalogMergeStats) {
    let mut stats = CatalogMergeStats::default();
    let mut vendors = base.vendors.clone();
    let mut vendor_idx: HashMap<String, usize> = vendors
        .iter()
        .enumerate()
        .map(|(i, v)| (v.id.to_ascii_lowercase(), i))
        .collect();

    for v in &incoming.vendors {
        let key = v.id.trim().to_ascii_lowercase();
        if key.is_empty() || !is_valid_http_or_https_url(&v.base_url) {
            continue;
        }
        if let Some(&idx) = vendor_idx.get(&key) {
            if vendors[idx] != *v {
                vendors[idx] = v.clone();
                stats.updated_vendors += 1;
            }
        } else {
            vendor_idx.insert(key, vendors.len());
            vendors.push(v.clone());
            stats.added_vendors += 1;
        }
    }

    let mut rules = base.capability_rules.clone();
    let mut rule_idx: HashMap<String, usize> = rules
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id.to_ascii_lowercase(), i))
        .collect();

    // 远程新增/更新规则放在已有通用规则之前，确保更精确的线上规则优先命中
    let mut prepended = Vec::new();
    for r in &incoming.capability_rules {
        let key = r.id.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        if r.match_prefixes.is_empty()
            && r.match_substrings.is_empty()
            && r.match_url_substrings.is_empty()
        {
            continue;
        }
        if let Some(&idx) = rule_idx.get(&key) {
            if rules[idx] != *r {
                rules[idx] = r.clone();
                stats.updated_rules += 1;
            }
        } else {
            rule_idx.insert(key, usize::MAX);
            prepended.push(r.clone());
            stats.added_rules += 1;
        }
    }
    if !prepended.is_empty() {
        prepended.extend(rules);
        rules = prepended;
    }

    let merged = ProviderCatalog {
        version: normalize_non_empty(&incoming.version).unwrap_or_else(|| base.version.clone()),
        updated_at: normalize_non_empty(&incoming.updated_at)
            .unwrap_or_else(|| Utc::now().to_rfc3339()),
        vendors,
        capability_rules: rules,
    };
    (merged, stats)
}

#[derive(Debug, Deserialize)]
struct ModelsDevProvider {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    api: Option<String>,
    #[serde(default)]
    npm: Option<String>,
    #[serde(default)]
    models: HashMap<String, ModelsDevModel>,
}

#[derive(Debug, Deserialize)]
struct ModelsDevModalities {
    #[serde(default)]
    input: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ModelsDevModel {
    #[serde(default)]
    attachment: Option<bool>,
    #[serde(default)]
    reasoning: Option<bool>,
    #[serde(default)]
    tool_call: Option<bool>,
    #[serde(default)]
    modalities: Option<ModelsDevModalities>,
}

fn infer_models_dev_protocol(id: &str, npm: Option<&str>, api: &str) -> ModelProtocol {
    let id_l = id.to_ascii_lowercase();
    let npm_l = npm.unwrap_or_default().to_ascii_lowercase();
    let api_l = api.to_ascii_lowercase();
    if id_l == "anthropic" || npm_l.contains("anthropic") || api_l.contains("api.anthropic.com") {
        ModelProtocol::Anthropic
    } else if id_l == "google"
        || id_l == "gemini"
        || npm_l.contains("google")
        || api_l.contains("generativelanguage.googleapis.com")
    {
        ModelProtocol::Gemini
    } else if id_l == "ollama" || npm_l.contains("ollama") {
        ModelProtocol::Ollama
    } else {
        ModelProtocol::OpenAiCompat
    }
}

fn infer_models_dev_region(id: &str, api: &str) -> &'static str {
    let id_l = id.to_ascii_lowercase();
    let api_l = api.to_ascii_lowercase();
    if id_l == "ollama" || id_l == "lmstudio" || api_l.contains("127.0.0.1") || api_l.contains("localhost") {
        "local"
    } else if matches!(
        id_l.as_str(),
        "deepseek" | "siliconflow" | "zhipuai" | "zhipu" | "moonshotai" | "moonshot" | "kimi" | "dashscope" | "alibaba" | "minimax" | "volcengine" | "bytedance"
    ) || api_l.contains(".cn/")
        || api_l.contains(".aliyuncs.com")
        || api_l.contains(".volces.com")
        || api_l.contains(".bigmodel.cn")
        || api_l.contains(".minimaxi.com")
    {
        "cn"
    } else {
        "global"
    }
}

fn parse_models_dev_payload(val: &Value) -> Result<ProviderCatalog, EngineError> {
    let map = val
        .as_object()
        .ok_or_else(|| EngineError::Parse("目录格式无效：既非原生目录也非 models.dev 对象".into()))?;
    let mut vendors = Vec::new();
    let mut rules = Vec::new();

    for (key, entry) in map {
        let Ok(p) = serde_json::from_value::<ModelsDevProvider>(entry.clone()) else {
            continue;
        };
        let vendor_id = normalize_non_empty(p.id.as_deref().unwrap_or(key))
            .unwrap_or_else(|| key.to_string());
        let Some(api_raw) = p.api.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if !is_valid_http_or_https_url(api_raw) {
            continue;
        }
        let protocol = infer_models_dev_protocol(&vendor_id, p.npm.as_deref(), api_raw);
        let region = infer_models_dev_region(&vendor_id, api_raw);
        let default_model = p
            .models
            .keys()
            .next()
            .cloned()
            .unwrap_or_default();
        if !default_model.is_empty() {
            vendors.push(VendorPreset {
                id: vendor_id.clone(),
                name: normalize_non_empty(p.name.as_deref().unwrap_or(&vendor_id))
                    .unwrap_or_else(|| vendor_id.clone()),
                region: region.to_string(),
                protocol,
                base_url: api_raw.trim_end_matches('/').to_string(),
                default_model,
                requires_key: region != "local",
                thinking_adapter: None,
            });
        }

        // 从 models.dev 模型明细提取显式能力规则（按 provider:model_id 唯一命名）
        let mut model_keys: Vec<&String> = p.models.keys().collect();
        model_keys.sort();
        for model_id in model_keys.into_iter().take(64) {
            let m = &p.models[model_id];
            let vision = m.modalities.as_ref().map(|mods| {
                mods.input
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case("image") || x.eq_ignore_ascii_case("video"))
            });
            let supports_vision = vision.or(m.attachment);
            if supports_vision.is_none() && m.tool_call.is_none() && m.reasoning.is_none() {
                continue;
            }
            rules.push(ModelCapabilityRule {
                id: format!("modelsdev:{vendor_id}:{model_id}"),
                match_prefixes: vec![model_id.to_ascii_lowercase()],
                match_substrings: Vec::new(),
                match_url_substrings: Vec::new(),
                group: None,
                supports_vision,
                supports_tools: m.tool_call,
                supports_reasoning: m.reasoning,
                thinking_adapter: None,
                uses_max_completion_tokens: None,
                disallows_temperature_when_thinking: None,
            });
        }
    }

    if vendors.is_empty() && rules.is_empty() {
        return Err(EngineError::Parse(
            "models.dev 目录中未找到任何可用的厂商或模型规则".into(),
        ));
    }

    Ok(ProviderCatalog {
        version: format!("models.dev-{}", Utc::now().format("%Y.%m.%d")),
        updated_at: Utc::now().to_rfc3339(),
        vendors,
        capability_rules: rules,
    })
}

/// 解析远程目录载荷：支持 Tieba Prime 原生 `ProviderCatalog` JSON 与 `models.dev/api.json` 双格式
pub fn parse_catalog_payload(raw_bytes: &[u8]) -> Result<(ProviderCatalog, &'static str), EngineError> {
    if raw_bytes.len() > MAX_CATALOG_BYTES {
        return Err(EngineError::InvalidInput(format!(
            "目录响应体超过大小上限（{} MiB）",
            MAX_CATALOG_BYTES / (1024 * 1024)
        )));
    }

    let val: Value = serde_json::from_slice(raw_bytes)
        .map_err(|e| EngineError::Parse(format!("目录 JSON 解析失败：{e}")))?;

    // 1. 优先识别原生 ProviderCatalog 格式（需包含 version 与 vendors/capability_rules 数组）
    if val.get("version").is_some()
        && (val.get("vendors").and_then(Value::as_array).is_some()
            || val
                .get("capability_rules")
                .and_then(Value::as_array)
                .is_some())
    {
        let mut catalog: ProviderCatalog = serde_json::from_value(val)
            .map_err(|e| EngineError::Parse(format!("原生目录结构校验失败：{e}")))?;
        catalog
            .vendors
            .retain(|v| !v.id.trim().is_empty() && is_valid_http_or_https_url(&v.base_url));
        if catalog.version.trim().is_empty() {
            return Err(EngineError::Parse("原生目录缺少有效的 version 字段".into()));
        }
        if catalog.vendors.is_empty() && catalog.capability_rules.is_empty() {
            return Err(EngineError::Parse("原生目录中不包含任何有效厂商或规则".into()));
        }
        return Ok((catalog, "native"));
    }

    // 2. 兼容开源社区 models.dev/api.json 格式
    let catalog = parse_models_dev_payload(&val)?;
    Ok((catalog, "models_dev"))
}

/// 严格校验远程目录源 URL：仅允许 `https://` 且拒绝本地/私网地址防 SSRF
pub fn validate_catalog_source_url(raw: &str) -> Result<Url, EngineError> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed)
        .map_err(|e| EngineError::InvalidInput(format!("目录源地址格式无效：{e}")))?;
    if parsed.scheme() != "https" {
        return Err(EngineError::InvalidInput(
            "出于安全考虑，远程目录同步仅允许使用 https:// 地址".into(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| EngineError::InvalidInput("目录源地址缺少域名或主机".into()))?;
    let host_lower = host.trim_end_matches('.').to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err(EngineError::InvalidInput(
            "出于安全考虑，不允许从本地或内网地址同步目录".into(),
        ));
    }
    if let Ok(ip) = host_lower
        .trim_matches(|c| c == '[' || c == ']')
        .parse::<IpAddr>()
        && is_private_or_reserved_ip(ip)
    {
        return Err(EngineError::InvalidInput(
            "出于安全考虑，不允许从私网或保留 IP 地址同步目录".into(),
        ));
    }
    Ok(parsed)
}

async fn read_body_limited(resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, EngineError> {
    if let Some(len) = resp.content_length()
        && len as usize > max_bytes
    {
        return Err(EngineError::InvalidInput(format!(
            "目录响应体超过大小上限（{} MiB）",
            max_bytes / (1024 * 1024)
        )));
    }
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::with_capacity(64 * 1024);
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| EngineError::Llm(format!("读取目录响应失败：{e}")))?;
        if buf.len().saturating_add(bytes.len()) > max_bytes {
            return Err(EngineError::InvalidInput(format!(
                "目录响应体超过大小上限（{} MiB）",
                max_bytes / (1024 * 1024)
            )));
        }
        buf.extend_from_slice(&bytes);
    }
    Ok(buf)
}

/// 从远程 `https://` 地址安全拉取并解析目录（DNS 固定防重绑定 + 禁重定向 + 4 MiB 硬限）
pub async fn fetch_remote_catalog(
    source_url: &str,
) -> Result<(ProviderCatalog, &'static str), EngineError> {
    let parsed = validate_catalog_source_url(source_url)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| EngineError::InvalidInput("目录源地址缺少主机名".into()))?
        .to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);

    let addr = if let Ok(ip) = host
        .trim_end_matches('.')
        .trim_matches(|c| c == '[' || c == ']')
        .parse::<IpAddr>()
    {
        if is_private_or_reserved_ip(ip) {
            return Err(EngineError::InvalidInput(
                "出于安全考虑，不允许访问私网或保留 IP 地址".into(),
            ));
        }
        std::net::SocketAddr::new(ip, port)
    } else {
        let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| EngineError::Llm(format!("解析目录源域名失败：{e}")))?
            .collect();
        select_safe_public_addr(addrs)
            .map_err(|e| EngineError::InvalidInput(format!("目录源地址未通过安全校验：{e}")))?
    };

    let client = reqwest::Client::builder()
        .use_rustls_tls()
        .redirect(reqwest::redirect::Policy::none())
        .resolve(&host, addr)
        .timeout(Duration::from_secs(20))
        .user_agent("TiebaPrime/1.0")
        .build()
        .map_err(|e| EngineError::Llm(format!("初始化目录同步客户端失败：{e}")))?;

    let resp = client
        .get(parsed)
        .send()
        .await
        .map_err(|e| EngineError::Llm(format!("拉取远程目录失败：{e}")))?;
    if !resp.status().is_success() {
        return Err(EngineError::Llm(format!(
            "远程目录返回错误状态 HTTP {}",
            resp.status().as_u16()
        )));
    }
    let body = read_body_limited(resp, MAX_CATALOG_BYTES).await?;
    parse_catalog_payload(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalog_loads_with_expected_vendors_and_rules() {
        let cat = builtin_catalog();
        assert!(!cat.version.is_empty());
        assert!(cat.vendors.len() >= 15);
        for required in [
            "openai",
            "anthropic",
            "gemini",
            "openrouter",
            "xai",
            "groq",
            "mistral",
            "deepseek",
            "siliconflow",
            "dashscope",
            "kimi",
            "zhipu",
            "volcengine",
            "minimax",
            "ollama",
            "lmstudio",
        ] {
            assert!(
                cat.vendors.iter().any(|v| v.id == required),
                "missing builtin vendor: {required}"
            );
        }
        assert!(cat.capability_rules.len() >= 20);
    }

    #[test]
    fn parse_native_and_models_dev_and_merge_safely() {
        let base = builtin_catalog();
        let native_json = serde_json::json!({
            "version": "2027.01.01",
            "updated_at": "2027-01-01T00:00:00Z",
            "vendors": [{
                "id": "custom-relay",
                "name": "自定义中转",
                "region": "global",
                "protocol": "open_ai_compat",
                "base_url": "https://relay.example.com/v1",
                "default_model": "gpt-5",
                "requires_key": true,
                "thinking_adapter": "openai_effort"
            }],
            "capability_rules": [{
                "id": "custom-super-model",
                "match_prefixes": ["super-vision-"],
                "group": "其他",
                "supports_vision": true,
                "supports_tools": true,
                "supports_reasoning": true
            }]
        });
        let (parsed, fmt) =
            parse_catalog_payload(serde_json::to_vec(&native_json).unwrap().as_slice()).unwrap();
        assert_eq!(fmt, "native");
        let (merged, stats) = merge_catalogs(&base, &parsed);
        assert_eq!(stats.added_vendors, 1);
        assert_eq!(stats.added_rules, 1);
        assert!(merged.vendors.iter().any(|v| v.id == "openai"));
        assert!(merged.vendors.iter().any(|v| v.id == "custom-relay"));
        let prof = resolve_model_profile(
            &merged,
            ModelProtocol::OpenAiCompat,
            "https://relay.example.com/v1",
            "super-vision-1",
        );
        assert!(prof.supports_vision);
        assert!(prof.supports_reasoning);

        let models_dev_json = serde_json::json!({
            "acme": {
                "id": "acme",
                "name": "Acme AI",
                "api": "https://api.acme.example/v1",
                "models": {
                    "acme-reason-v2": {
                        "attachment": true,
                        "reasoning": true,
                        "tool_call": true,
                        "modalities": { "input": ["text", "image"] }
                    }
                }
            }
        });
        let (md_parsed, md_fmt) =
            parse_catalog_payload(serde_json::to_vec(&models_dev_json).unwrap().as_slice())
                .unwrap();
        assert_eq!(md_fmt, "models_dev");
        assert_eq!(md_parsed.vendors.len(), 1);
        assert_eq!(md_parsed.vendors[0].id, "acme");
        assert_eq!(md_parsed.capability_rules.len(), 1);
        assert_eq!(md_parsed.capability_rules[0].supports_vision, Some(true));
        assert_eq!(md_parsed.capability_rules[0].supports_reasoning, Some(true));
    }

    #[test]
    fn corrupt_or_unsafe_catalog_rejected_without_overwriting() {
        assert!(parse_catalog_payload(b"{not-valid-json").is_err());
        assert!(parse_catalog_payload(br#"{"version":"1.0","vendors":[],"capability_rules":[]}"#).is_err());
        assert!(validate_catalog_source_url("http://models.dev/api.json").is_err());
        assert!(validate_catalog_source_url("https://127.0.0.1/catalog.json").is_err());
        assert!(validate_catalog_source_url("https://localhost/catalog.json").is_err());
        assert!(validate_catalog_source_url("https://localhost./catalog.json").is_err());
        assert!(validate_catalog_source_url("https://sub.localhost/catalog.json").is_err());
        assert!(validate_catalog_source_url("https://foo.internal/catalog.json").is_err());
        assert!(validate_catalog_source_url("https://169.254.169.254/catalog.json").is_err());
        assert!(validate_catalog_source_url("https://[fe80::1]/catalog.json").is_err());
        assert!(validate_catalog_source_url("file:///etc/passwd").is_err());
        assert!(validate_catalog_source_url(DEFAULT_MODELS_DEV_URL).is_ok());
    }

    #[test]
    fn resolve_profile_applies_gateway_and_model_priority() {
        let cat = builtin_catalog();
        let or_qwen = resolve_model_profile(
            &cat,
            ModelProtocol::OpenAiCompat,
            "https://openrouter.ai/api/v1",
            "qwen/qwen3-32b",
        );
        assert_eq!(or_qwen.thinking_adapter, "openrouter");
        assert!(or_qwen.supports_reasoning);
        assert_eq!(or_qwen.group, "通义千问");

        let g3 = resolve_model_profile(
            &cat,
            ModelProtocol::Gemini,
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-3-pro-preview",
        );
        assert_eq!(g3.thinking_adapter, "gemini_level");

        let g25 = resolve_model_profile(
            &cat,
            ModelProtocol::Gemini,
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-2.5-flash",
        );
        assert_eq!(g25.thinking_adapter, "gemini_budget");

        let o3 = resolve_model_profile(
            &cat,
            ModelProtocol::OpenAiCompat,
            "https://api.openai.com/v1",
            "o3-mini",
        );
        assert!(o3.uses_max_completion_tokens);
        assert!(o3.disallows_temperature_when_thinking);
    }

    #[test]
    fn builtin_catalog_includes_opencode_zen_and_go_presets() {
        let catalog = builtin_catalog();
        let zen = catalog
            .vendors
            .iter()
            .find(|v| v.id == "opencode")
            .expect("OpenCode Zen preset missing");
        assert_eq!(zen.name, "OpenCode Zen");
        assert_eq!(zen.base_url, "https://opencode.ai/zen/v1");
        assert_eq!(zen.protocol, ModelProtocol::OpenAiCompat);

        let go = catalog
            .vendors
            .iter()
            .find(|v| v.id == "opencode-go")
            .expect("OpenCode Go preset missing");
        assert_eq!(go.name, "OpenCode Go");
        assert_eq!(go.base_url, "https://opencode.ai/zen/go/v1");
        assert_eq!(go.protocol, ModelProtocol::OpenAiCompat);
    }
}
