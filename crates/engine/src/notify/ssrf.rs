//! 通知目标 SSRF 防护、URL/主机名静态校验与 DNS 解析固定

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use serde_json::Value;
use tieba_prime_domain::NotificationChannelType;

use crate::EngineError;
use crate::qr::is_private_or_reserved_ip;

pub(super) fn strip_ip_brackets(host: &str) -> &str {
    host.trim_end_matches('.')
        .trim_start_matches('[')
        .trim_end_matches(']')
}

pub(super) fn is_blocked_notify_ip(ip: IpAddr) -> bool {
    if is_private_or_reserved_ip(ip) {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            // 198.18.0.0/15 benchmarking, 240.0.0.0/4 reserved
            (oct[0] == 198 && (oct[1] == 18 || oct[1] == 19)) || oct[0] >= 240
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            if seg[..6] == [0; 6] && (seg[6] != 0 || seg[7] != 0) {
                let v4 = Ipv4Addr::new(
                    (seg[6] >> 8) as u8,
                    seg[6] as u8,
                    (seg[7] >> 8) as u8,
                    seg[7] as u8,
                );
                return is_blocked_notify_ip(IpAddr::V4(v4));
            }
            // 2001:db8::/32 doc, 64:ff9b::/96 & 64:ff9b:1::/48 NAT64, 2002::/16 6to4 embedded IPv4
            (seg[0] == 0x2001 && seg[1] == 0x0db8)
                || (seg[0] == 0x0064 && seg[1] == 0xff9b && (seg[2] == 0x0000 || seg[2] == 0x0001))
                || (seg[0] == 0x2002 && {
                    let embedded = Ipv4Addr::new(
                        (seg[1] >> 8) as u8,
                        seg[1] as u8,
                        (seg[2] >> 8) as u8,
                        seg[2] as u8,
                    );
                    is_blocked_notify_ip(IpAddr::V4(embedded))
                })
        }
    }
}

pub(super) fn is_blocked_hostname(host_lower: &str) -> bool {
    let h = host_lower.trim_end_matches('.');
    h.is_empty()
        || h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h == "metadata.google.internal"
        || h == "metadata"
}

pub(super) fn validate_notify_host_literal(host: &str) -> Result<(), String> {
    let unbracketed = strip_ip_brackets(host);
    if unbracketed.is_empty() {
        return Err("通知目标主机名不能为空".into());
    }
    if unbracketed.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '/' | '\\' | '?' | '#' | '@')
    }) {
        return Err("通知目标主机名包含非法字符".into());
    }
    let lower = unbracketed.to_ascii_lowercase();
    if is_blocked_hostname(&lower) {
        return Err("不允许使用本地或内网保留主机名".into());
    }
    if let Ok(ip) = lower.parse::<IpAddr>()
        && is_blocked_notify_ip(ip)
    {
        return Err("不允许访问内网、回环、链路本地或保留 IP 地址".into());
    }
    Ok(())
}

pub(super) fn validate_url_path_segment(label: &str, raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label}不能为空"));
    }
    if trimmed != raw {
        return Err(format!("{label}不能包含首尾空白字符"));
    }
    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('%')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("{label}包含非法路径或控制字符"));
    }
    Ok(())
}

pub(super) fn validate_notify_url(label: &str, raw: &str) -> Result<url::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label}不能为空"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(format!("{label}包含非法控制字符"));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| format!("{label}格式无效，请填写完整的 http:// 或 https:// 地址"))?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!("{label}仅支持 http:// 或 https:// 协议"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!("{label}不允许包含账号或密码信息"));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| format!("{label}缺少有效主机名"))?;
    validate_notify_host_literal(host)?;
    if parsed.port_or_known_default().is_none() {
        return Err(format!("{label}缺少有效端口"));
    }
    Ok(parsed)
}

pub(super) fn validate_smtp_host(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("SMTP 主机不能为空".into());
    }
    if trimmed != raw {
        return Err("SMTP 主机不能包含首尾空白字符".into());
    }
    if trimmed.contains("://")
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '?' | '#' | '@'))
    {
        return Err("SMTP 主机格式无效".into());
    }
    // 借用 WHATWG URL 解析器规范化 127.1 / 0x7f000001 / 2130706433 / [::ffff:127.0.0.1] 等变形字面量
    let probe_input = if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("https://[{trimmed}]/")
    } else {
        format!("https://{trimmed}/")
    };
    let parsed = url::Url::parse(&probe_input).map_err(|_| "SMTP 主机格式无效".to_string())?;
    if parsed.port().is_some() {
        return Err("SMTP 主机字段不应包含端口，请单独配置 smtp_port".into());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "SMTP 主机缺少有效主机名".to_string())?;
    validate_notify_host_literal(host)?;
    Ok(strip_ip_brackets(host).to_string())
}

/// 静态校验通知渠道配置（拦截非 HTTP/HTTPS 协议、内网/保留/回环/元数据主机与 IP、路径注入及非法 SMTP 主机）。
pub fn validate_notification_channel_config(
    kind: &NotificationChannelType,
    config: &Value,
) -> Result<(), String> {
    let get_opt = |k: &str| config.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let get_url_field = || get_opt("webhook_url").or_else(|| get_opt("server"));

    match kind {
        NotificationChannelType::DesktopNative => Ok(()),
        NotificationChannelType::Feishu
        | NotificationChannelType::Dingtalk
        | NotificationChannelType::Wecom
        | NotificationChannelType::CustomWebhook => {
            if let Some(url) = get_url_field() {
                validate_notify_url("Webhook 地址", url)?;
            } else if config.get("webhook_url").is_some() || config.get("server").is_some() {
                return Err("Webhook 地址不能为空".into());
            }
            Ok(())
        }
        NotificationChannelType::OneBot => {
            if let Some(url) = get_url_field() {
                let parsed = validate_notify_url("OneBot 服务地址", url)?;
                if parsed.query().is_some() || parsed.fragment().is_some() {
                    return Err("OneBot 服务地址不允许包含查询参数或片段".into());
                }
            } else if config.get("webhook_url").is_some() || config.get("server").is_some() {
                return Err("OneBot 服务地址不能为空".into());
            }
            Ok(())
        }
        NotificationChannelType::Telegram => {
            if let Some(url) = get_url_field() {
                validate_notify_url("Telegram 接口地址", url)?;
            }
            if let Some(tok) = get_opt("bot_token").or_else(|| get_opt("token")) {
                validate_url_path_segment("Telegram 机器人令牌", tok)?;
            }
            Ok(())
        }
        NotificationChannelType::ServerChan => {
            if let Some(key) = get_opt("send_key").or_else(|| get_opt("secret")) {
                validate_url_path_segment("Server 酱 SendKey", key)?;
            }
            Ok(())
        }
        NotificationChannelType::PushPlus => {
            if let Some(tok) = get_opt("bot_token")
                .or_else(|| get_opt("token"))
                .or_else(|| get_opt("send_key"))
                .or_else(|| get_opt("secret"))
                && tok.chars().any(char::is_control)
            {
                return Err("PushPlus 令牌包含非法控制字符".into());
            }
            Ok(())
        }
        NotificationChannelType::Bark => {
            if let Some(url) = get_url_field() {
                let parsed = validate_notify_url("Bark 服务地址", url)?;
                if parsed.query().is_some() || parsed.fragment().is_some() {
                    return Err("Bark 服务地址不允许包含查询参数或片段".into());
                }
            }
            if let Some(key) = get_opt("send_key")
                .or_else(|| get_opt("target_id"))
                .or_else(|| get_opt("device_key"))
                .or_else(|| get_opt("secret"))
            {
                validate_url_path_segment("Bark 设备密钥", key)?;
            }
            Ok(())
        }
        NotificationChannelType::SmtpEmail => {
            if let Some(host) = get_opt("smtp_host") {
                validate_smtp_host(host)?;
            } else if config.get("smtp_host").is_some() {
                return Err("SMTP 主机不能为空".into());
            }
            if let Some(port_val) = config.get("smtp_port").filter(|v| !v.is_null()) {
                let port = port_val
                    .as_u64()
                    .filter(|&p| (1..=65535).contains(&p))
                    .ok_or_else(|| "SMTP 端口无效".to_string())?;
                let _ = port;
            }
            Ok(())
        }
    }
}

pub(super) async fn resolve_and_validate_addrs(
    host: &str,
    port: u16,
    allow_loopback_for_test: bool,
) -> Result<Vec<SocketAddr>, EngineError> {
    let unbracketed = strip_ip_brackets(host);
    if unbracketed.is_empty() {
        return Err(EngineError::Notification("目标主机名无效".into()));
    }
    if let Ok(ip) = unbracketed.parse::<IpAddr>() {
        if is_blocked_notify_ip(ip) && !(allow_loopback_for_test && ip.is_loopback()) {
            return Err(EngineError::Notification(
                "出于安全考虑，不允许向内网、回环或保留地址发送通知".into(),
            ));
        }
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let lower = unbracketed.to_ascii_lowercase();
    if is_blocked_hostname(&lower) && !(allow_loopback_for_test && lower == "localhost") {
        return Err(EngineError::Notification(
            "出于安全考虑，不允许向本地或内网保留主机名发送通知".into(),
        ));
    }
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((unbracketed, port))
        .await
        .map_err(|_| EngineError::Notification("解析通知目标域名失败".into()))?
        .collect();
    if addrs.is_empty() {
        return Err(EngineError::Notification("通知目标域名未解析出有效地址".into()));
    }
    for addr in &addrs {
        if is_blocked_notify_ip(addr.ip())
            && !(allow_loopback_for_test && addr.ip().is_loopback())
        {
            return Err(EngineError::Notification(
                "出于安全考虑，目标域名解析包含内网、回环或保留地址，已拒绝发送".into(),
            ));
        }
    }
    Ok(addrs)
}

pub(super) fn build_pinned_http_client(
    host: &str,
    addrs: &[SocketAddr],
) -> Result<reqwest::Client, EngineError> {
    reqwest::Client::builder()
        .use_rustls_tls()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(std::time::Duration::from_secs(15))
        .resolve_to_addrs(host, addrs)
        .build()
        .map_err(|_| EngineError::Notification("初始化通知 HTTP 客户端失败".into()))
}
