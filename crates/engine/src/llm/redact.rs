//! 出站大模型请求敏感凭据脱敏：在请求发往任何外部模型提供商前集中擦除 Cookie/Token/API Key/密码。

use std::sync::LazyLock;

use regex::Regex;

use super::LlmMessage;

static KV_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(bduss|stoken|tieba_prime_token|tieba_prime_master_key|tieba_prime_admin_password|access_token|refresh_token|id_token|api_key|apikey|secret_key|master_key|private_key|password|passwd|session_id|csrftoken|csrf_token|xsrf_token)\s*([:=])\s*("[^"]{6,}"|'[^']{6,}'|[^\s"',;&}]+)"#,
    )
    .expect("KV_SECRET_RE must compile")
});

static HEADER_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(authorization|x-api-key|cookie|set-cookie)\s*:\s*([^\r\n"']+)"#)
        .expect("HEADER_SECRET_RE must compile")
});

static BEARER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{8,}").expect("BEARER_RE must compile")
});

static TOKEN_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{16,}|AIza[A-Za-z0-9_-]{20,}|xox[baprs]-[A-Za-z0-9-]{12,})")
        .expect("TOKEN_PREFIX_RE must compile")
});

/// 擦除文本中可能混入的认证凭据、Cookie、API Key 或密码（不会改动图片 base64 字段）。
pub fn redact_outbound_secrets(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let s = HEADER_SECRET_RE.replace_all(input, "$1: [REDACTED]");
    let s = KV_SECRET_RE.replace_all(&s, "$1$2[REDACTED]");
    let s = BEARER_RE.replace_all(&s, "Bearer [REDACTED]");
    let s = TOKEN_PREFIX_RE.replace_all(&s, "[REDACTED]");
    s.into_owned()
}

fn redact_json_value(val: &mut serde_json::Value) {
    match val {
        serde_json::Value::String(s) => *s = redact_outbound_secrets(s),
        serde_json::Value::Array(arr) => {
            for v in arr {
                redact_json_value(v);
            }
        }
        serde_json::Value::Object(map) => {
            for v in map.values_mut() {
                redact_json_value(v);
            }
        }
        _ => {}
    }
}

/// 在发往外部模型前复制并脱敏所有消息中的文本字段（保留结构、工具调用 ID 与图片附件字节）。
pub fn redact_outbound_messages(messages: &[LlmMessage]) -> Vec<LlmMessage> {
    messages
        .iter()
        .map(|m| {
            let mut cloned = m.clone();
            cloned.content = redact_outbound_secrets(&cloned.content);
            for tc in &mut cloned.tool_calls {
                redact_json_value(&mut tc.arguments);
            }
            cloned
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_common_credentials_without_breaking_prose() {
        let raw = "你好，BDUSS=abc123def456; STOKEN=zzz999yyy888; Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.aaa.bbb; key=sk-1234567890abcdef";
        let out = redact_outbound_secrets(raw);
        assert!(out.contains("你好"), "prose must survive: {out}");
        assert!(!out.contains("abc123def456"), "BDUSS must be redacted: {out}");
        assert!(!out.contains("zzz999yyy888"), "STOKEN must be redacted: {out}");
        assert!(!out.contains("eyJhbGciOiJIUzI1NiJ9"), "Bearer must be redacted: {out}");
        assert!(!out.contains("sk-1234567890abcdef"), "sk- key must be redacted: {out}");
    }
}
