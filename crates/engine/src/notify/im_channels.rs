//! IM 与 Webhook 渠道签名算法及 9 种 HTTP 通知请求构造

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use tieba_prime_domain::{NotificationChannelType, NotificationEventType};

use crate::EngineError;

use super::ssrf::{validate_notify_url, validate_url_path_segment};
use super::{NotificationPayload, OutboundRequest, ResolvedNotificationChannel};

type HmacSha256 = Hmac<Sha256>;

/// 飞书自定义机器人签名：以 `"{timestamp}\n{secret}"` 为密钥对空消息做 HMAC-SHA256 并 Base64 编码
pub fn sign_feishu(timestamp_secs: i64, secret: &str) -> String {
    let key = format!("{timestamp_secs}\n{secret}");
    let mut mac = HmacSha256::new_from_slice(key.as_bytes()).expect("HMAC accepts any key size");
    mac.update(b"");
    BASE64.encode(mac.finalize().into_bytes())
}

/// 钉钉自定义机器人签名：以 `secret` 为密钥对 `"{timestamp_ms}\n{secret}"` 做 HMAC-SHA256，Base64 后 URL 编码
pub fn sign_dingtalk(timestamp_ms: i64, secret: &str) -> String {
    let string_to_sign = format!("{timestamp_ms}\n{secret}");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key size");
    mac.update(string_to_sign.as_bytes());
    let b64 = BASE64.encode(mac.finalize().into_bytes());
    percent_encode(&b64)
}

fn sign_webhook_hmac(secret: &str, body_bytes: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key size");
    mac.update(body_bytes);
    hex::encode(mac.finalize().into_bytes())
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(hex_upper(b >> 4));
                out.push(hex_upper(b & 0x0F));
            }
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => unreachable!(),
    }
}

/// 为 9 个 HTTP 类通知渠道构造完整请求（URL、签名、请求头、JSON 负载）
pub fn build_channel_request(
    ch: &ResolvedNotificationChannel,
    payload: &NotificationPayload,
    now_ts_secs: i64,
) -> Result<OutboundRequest, EngineError> {
    match ch.channel.channel_type {
        NotificationChannelType::Feishu => {
            let url = ch
                .webhook_url
                .clone()
                .filter(|u| !u.is_empty())
                .ok_or_else(|| EngineError::Notification("飞书渠道缺少 Webhook 地址".into()))?;
            validate_notify_url("飞书 Webhook 地址", &url).map_err(EngineError::Notification)?;
            let mut body = json!({
                "msg_type": "text",
                "content": {
                    "text": format!("{}\n{}", payload.title, payload.body),
                }
            });
            if let Some(secret) = ch.secret.as_deref().filter(|s| !s.is_empty()) {
                body["timestamp"] = Value::String(now_ts_secs.to_string());
                body["sign"] = Value::String(sign_feishu(now_ts_secs, secret));
            }
            Ok(OutboundRequest {
                url,
                headers: ch.extra_headers.clone(),
                json_body: body,
            })
        }
        NotificationChannelType::Dingtalk => {
            let mut url = ch
                .webhook_url
                .clone()
                .filter(|u| !u.is_empty())
                .ok_or_else(|| EngineError::Notification("钉钉渠道缺少 Webhook 地址".into()))?;
            validate_notify_url("钉钉 Webhook 地址", &url).map_err(EngineError::Notification)?;
            if let Some(secret) = ch.secret.as_deref().filter(|s| !s.is_empty()) {
                let ts_ms = now_ts_secs * 1000;
                let sign = sign_dingtalk(ts_ms, secret);
                let sep = if url.contains('?') { '&' } else { '?' };
                url = format!("{url}{sep}timestamp={ts_ms}&sign={sign}");
            }
            let body = json!({
                "msgtype": "markdown",
                "markdown": {
                    "title": payload.title,
                    "text": format!("### {}\n\n{}", payload.title, payload.body),
                }
            });
            Ok(OutboundRequest {
                url,
                headers: ch.extra_headers.clone(),
                json_body: body,
            })
        }
        NotificationChannelType::Wecom => {
            let url = ch
                .webhook_url
                .clone()
                .filter(|u| !u.is_empty())
                .ok_or_else(|| EngineError::Notification("企业微信渠道缺少 Webhook 地址".into()))?;
            validate_notify_url("企业微信 Webhook 地址", &url)
                .map_err(EngineError::Notification)?;
            let body = json!({
                "msgtype": "markdown",
                "markdown": {
                    "content": format!("**{}**\n{}", payload.title, payload.body),
                }
            });
            Ok(OutboundRequest {
                url,
                headers: ch.extra_headers.clone(),
                json_body: body,
            })
        }
        NotificationChannelType::Telegram => {
            let token = ch
                .bot_token
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| EngineError::Notification("Telegram 渠道缺少机器人令牌".into()))?;
            validate_url_path_segment("Telegram 机器人令牌", token)
                .map_err(EngineError::Notification)?;
            let chat_id = ch
                .target_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| EngineError::Notification("Telegram 渠道缺少目标会话 ID".into()))?;
            let url = match ch.webhook_url.clone().filter(|u| !u.is_empty()) {
                Some(custom) => {
                    validate_notify_url("Telegram 接口地址", &custom)
                        .map_err(EngineError::Notification)?;
                    custom
                }
                None => format!("https://api.telegram.org/bot{token}/sendMessage"),
            };
            let mut body = json!({
                "chat_id": chat_id,
                "text": format!("{}\n\n{}", payload.title, payload.body),
            });
            if payload.event_type == NotificationEventType::ReviewPending
                && let Some(item_id) = payload.review_item_id.as_deref()
            {
                body["reply_markup"] = json!({
                    "inline_keyboard": [[
                        { "text": "批准执行", "callback_data": format!("approve:{item_id}") },
                        { "text": "忽略", "callback_data": format!("dismiss:{item_id}") }
                    ]]
                });
            }
            Ok(OutboundRequest {
                url,
                headers: ch.extra_headers.clone(),
                json_body: body,
            })
        }
        NotificationChannelType::OneBot => {
            let base = ch
                .webhook_url
                .as_deref()
                .filter(|u| !u.is_empty())
                .ok_or_else(|| EngineError::Notification("OneBot 渠道缺少服务地址".into()))?;
            let parsed = validate_notify_url("OneBot 服务地址", base)
                .map_err(EngineError::Notification)?;
            if parsed.query().is_some() || parsed.fragment().is_some() {
                return Err(EngineError::Notification(
                    "OneBot 服务地址不允许包含查询参数或片段".into(),
                ));
            }
            let base = base.trim().trim_end_matches('/');
            let raw_target = ch
                .target_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| EngineError::Notification("OneBot 渠道缺少目标 QQ 或群号".into()))?;
            let is_group = ch
                .channel
                .config
                .get("is_group")
                .and_then(Value::as_bool)
                .unwrap_or_else(|| raw_target.starts_with("group:"));
            let id_str = raw_target
                .strip_prefix("group:")
                .or_else(|| raw_target.strip_prefix("private:"))
                .unwrap_or(raw_target);
            let id_val: Value = id_str
                .parse::<i64>()
                .map(Value::from)
                .unwrap_or_else(|_| Value::String(id_str.to_string()));
            let message_text = format!("{}\n{}", payload.title, payload.body);

            let (url, body) = if is_group {
                (
                    format!("{base}/send_group_msg"),
                    json!({ "group_id": id_val, "message": message_text }),
                )
            } else {
                (
                    format!("{base}/send_private_msg"),
                    json!({ "user_id": id_val, "message": message_text }),
                )
            };

            let mut headers = ch.extra_headers.clone();
            if let Some(secret) = ch.secret.as_deref().filter(|s| !s.is_empty()) {
                headers.push(("Authorization".to_string(), format!("Bearer {secret}")));
            }
            Ok(OutboundRequest {
                url,
                headers,
                json_body: body,
            })
        }
        NotificationChannelType::ServerChan => {
            let key = ch
                .send_key
                .as_deref()
                .or(ch.secret.as_deref())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| EngineError::Notification("Server 酱渠道缺少 SendKey".into()))?;
            validate_url_path_segment("Server 酱 SendKey", key)
                .map_err(EngineError::Notification)?;
            let url = format!("https://sctapi.ftqq.com/{key}.send");
            Ok(OutboundRequest {
                url,
                headers: ch.extra_headers.clone(),
                json_body: json!({
                    "title": payload.title,
                    "desp": payload.body,
                }),
            })
        }
        NotificationChannelType::PushPlus => {
            let token = ch
                .bot_token
                .as_deref()
                .or(ch.send_key.as_deref())
                .or(ch.secret.as_deref())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| EngineError::Notification("PushPlus 渠道缺少令牌".into()))?;
            Ok(OutboundRequest {
                url: "https://www.pushplus.plus/send".to_string(),
                headers: ch.extra_headers.clone(),
                json_body: json!({
                    "token": token,
                    "title": payload.title,
                    "content": payload.body,
                    "template": "markdown",
                }),
            })
        }
        NotificationChannelType::Bark => {
            let server = ch
                .webhook_url
                .as_deref()
                .filter(|u| !u.is_empty())
                .unwrap_or("https://api.day.app");
            let parsed = validate_notify_url("Bark 服务地址", server)
                .map_err(EngineError::Notification)?;
            if parsed.query().is_some() || parsed.fragment().is_some() {
                return Err(EngineError::Notification(
                    "Bark 服务地址不允许包含查询参数或片段".into(),
                ));
            }
            let server = server.trim().trim_end_matches('/');
            let device_key = ch
                .send_key
                .as_deref()
                .or(ch.target_id.as_deref())
                .or(ch.secret.as_deref())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| EngineError::Notification("Bark 渠道缺少设备密钥".into()))?;
            validate_url_path_segment("Bark 设备密钥", device_key)
                .map_err(EngineError::Notification)?;
            Ok(OutboundRequest {
                url: format!("{server}/{device_key}"),
                headers: ch.extra_headers.clone(),
                json_body: json!({
                    "title": payload.title,
                    "body": payload.body,
                    "group": payload.fname,
                }),
            })
        }
        NotificationChannelType::CustomWebhook => {
            let url = ch
                .webhook_url
                .clone()
                .filter(|u| !u.is_empty())
                .ok_or_else(|| EngineError::Notification("自定义 Webhook 缺少地址".into()))?;
            validate_notify_url("自定义 Webhook 地址", &url)
                .map_err(EngineError::Notification)?;
            let json_body = serde_json::to_value(payload)?;
            let mut headers = ch.extra_headers.clone();
            if let Some(secret) = ch.secret.as_deref().filter(|s| !s.is_empty()) {
                let raw = serde_json::to_vec(&json_body)?;
                headers.push((
                    "X-Tieba-Prime-Signature".to_string(),
                    sign_webhook_hmac(secret, &raw),
                ));
            }
            Ok(OutboundRequest {
                url,
                headers,
                json_body,
            })
        }
        NotificationChannelType::DesktopNative | NotificationChannelType::SmtpEmail => Err(
            EngineError::Notification("该渠道不通过 HTTP 请求发送".into()),
        ),
    }
}
