//! AES-256-GCM 凭据加密（密钥由 `ServerConfig.master_key` 经 SHA-256 派生）

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use rand::RngCore;
use sha2::{Digest, Sha256};

const NONCE_LEN: usize = 12;

/// 常见弱密钥或模板示例密钥，云端部署时严禁使用
pub fn is_weak_or_default_master_key(key: &str) -> bool {
    let trimmed = key.trim();
    trimmed.len() < 12
        || matches!(
            trimmed,
            "dev-insecure-master-key-change-me"
                | "change-this-to-a-random-long-secret-string"
                | "change-me"
                | "secret"
                | "password"
        )
}

/// 判断 HTTP 请求头名是否包含敏感凭据
pub fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization"
            | "proxy-authorization"
            | "www-authenticate"
            | "x-api-key"
            | "api-key"
            | "x-auth-token"
            | "x-access-token"
            | "x-goog-api-key"
            | "anthropic-api-key"
            | "x-openai-api-key"
            | "x-dashscope-api-key"
            | "x-client-secret"
            | "x-secret"
            | "x-secret-key"
            | "x-token"
            | "x-auth"
            | "x-signature"
            | "x-hub-signature"
            | "x-hub-signature-256"
            | "x-webhook-secret"
            | "x-csrf-token"
            | "x-xsrf-token"
            | "x-session-token"
            | "x-session-id"
            | "x-forwarded-auth"
            | "cookie"
            | "set-cookie"
            | "private-key"
            | "client-secret"
    ) || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("api-key")
        || lower.contains("apikey")
        || lower.contains("api_key")
        || lower.contains("password")
        || lower.contains("passwd")
        || lower.contains("credential")
        || lower.contains("authorization")
        || lower.contains("cookie")
        || lower.contains("bearer")
        || lower.contains("signature")
        || lower.contains("private_key")
        || lower.contains("private-key")
        || lower.contains("oauth")
        || lower.contains("csrf")
        || lower.contains("xsrf")
}

/// 严格判定字符串是否为已知脱敏占位符，避免仅凭 `contains("***")` 误伤正常业务值。
pub fn is_redacted_placeholder(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    matches!(
        s,
        "***" | "******" | "****" | "********" | "[REDACTED]" | "[redacted]" | "<redacted>"
    ) || (s.len() <= 32
        && s.chars().all(|c| c == '*' || c == '•')
        && s.chars().count() >= 3)
        || (s.starts_with("***") && s.ends_with("***") && s.len() <= 64)
}

pub type HeaderPair = (String, String);

/// 拆分敏感与普通请求头：公开列表仅保留脱敏占位，敏感头值单独加密存储
pub fn split_sensitive_headers(headers: &[HeaderPair]) -> (Vec<HeaderPair>, Vec<HeaderPair>) {
    let mut public_headers = Vec::with_capacity(headers.len());
    let mut secret_headers = Vec::new();
    for (k, v) in headers {
        if is_sensitive_header_name(k) {
            if v != "********" && !v.is_empty() {
                secret_headers.push((k.clone(), v.clone()));
            }
            public_headers.push((k.clone(), "********".to_string()));
        } else {
            public_headers.push((k.clone(), v.clone()));
        }
    }
    (public_headers, secret_headers)
}

/// 合并已解密的敏感头与新传入的公开头，确保编辑时不会丢失未改动的凭据头
pub fn merge_sensitive_headers(
    public_headers: &[(String, String)],
    secret_headers: &[(String, String)],
) -> Vec<(String, String)> {
    let mut merged = Vec::with_capacity(public_headers.len());
    for (k, v) in public_headers {
        if is_sensitive_header_name(k)
            && (v.is_empty() || v == "********")
            && let Some((_, secret_v)) = secret_headers
                .iter()
                .find(|(sk, _)| sk.eq_ignore_ascii_case(k))
        {
            merged.push((k.clone(), secret_v.clone()));
            continue;
        }
        merged.push((k.clone(), v.clone()));
    }
    for (sk, sv) in secret_headers {
        if !merged.iter().any(|(k, _)| k.eq_ignore_ascii_case(sk)) {
            merged.push((sk.clone(), sv.clone()));
        }
    }
    merged
}

#[derive(Clone)]
pub struct SecretCipher {
    key: [u8; 32],
}

impl SecretCipher {
    pub fn from_master_key(master_key: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(master_key.as_bytes());
        let digest = hasher.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        Self { key }
    }

    pub fn encrypt(&self, plaintext: &str) -> Result<String> {
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|e| anyhow!("初始化加密组件失败：{e}"))?;
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext.as_bytes())
            .map_err(|e| anyhow!("凭据加密失败：{e}"))?;
        let mut combined = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        combined.extend_from_slice(&nonce_bytes);
        combined.extend_from_slice(&ciphertext);
        Ok(BASE64.encode(combined))
    }

    pub fn decrypt(&self, encoded: &str) -> Result<String> {
        let combined = BASE64
            .decode(encoded.trim())
            .context("凭据编码格式无效")?;
        if combined.len() < NONCE_LEN + 16 {
            return Err(anyhow!("密文长度异常"));
        }
        let (nonce_bytes, ciphertext) = combined.split_at(NONCE_LEN);
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|e| anyhow!("初始化解密组件失败：{e}"))?;
        let nonce = Nonce::from_slice(nonce_bytes);
        let plaintext = cipher
            .decrypt(nonce, ciphertext)
            .map_err(|_| anyhow!("凭据解密失败，请核对主密钥配置"))?;
        String::from_utf8(plaintext).context("解密结果不是有效的 UTF-8 文本")
    }

    pub fn reencrypt(&self, old_cipher: &SecretCipher, encoded: &str) -> Result<String> {
        let plaintext = old_cipher.decrypt(encoded)?;
        self.encrypt(&plaintext)
    }

    pub fn encrypt_opt(&self, plaintext: Option<&str>) -> Result<Option<String>> {
        match plaintext.filter(|s| !s.is_empty()) {
            Some(s) => Ok(Some(self.encrypt(s)?)),
            None => Ok(None),
        }
    }

    pub fn decrypt_opt(&self, encoded: Option<&str>) -> Result<Option<String>> {
        match encoded.filter(|s| !s.is_empty()) {
            Some(s) => Ok(Some(self.decrypt(s)?)),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_wrong_key_rejected() {
        let c1 = SecretCipher::from_master_key("key-one-strong-enough");
        let c2 = SecretCipher::from_master_key("key-two-strong-enough");
        let enc = c1.encrypt("super-secret-value").unwrap();
        assert_ne!(enc, "super-secret-value");
        assert_eq!(c1.decrypt(&enc).unwrap(), "super-secret-value");
        assert!(c2.decrypt(&enc).is_err());

        let reenc = c2.reencrypt(&c1, &enc).unwrap();
        assert_eq!(c2.decrypt(&reenc).unwrap(), "super-secret-value");
        assert!(c1.decrypt(&reenc).is_err());
    }

    #[test]
    fn weak_master_key_detection() {
        assert!(is_weak_or_default_master_key(""));
        assert!(is_weak_or_default_master_key("short"));
        assert!(is_weak_or_default_master_key(
            "dev-insecure-master-key-change-me"
        ));
        assert!(is_weak_or_default_master_key(
            "change-this-to-a-random-long-secret-string"
        ));
        assert!(!is_weak_or_default_master_key(
            "my-unique-production-master-key-2026"
        ));
    }

    #[test]
    fn header_splitting_and_merging_redacts_secrets() {
        let headers = vec![
            ("Authorization".to_string(), "Bearer s3cr3t".to_string()),
            ("X-API-Key".to_string(), "k-123".to_string()),
            ("X-Custom".to_string(), "plain-val".to_string()),
        ];
        let (public, secret) = split_sensitive_headers(&headers);
        assert_eq!(public[0].1, "********");
        assert_eq!(public[1].1, "********");
        assert_eq!(public[2].1, "plain-val");
        assert_eq!(secret.len(), 2);

        let merged = merge_sensitive_headers(&public, &secret);
        assert_eq!(merged[0].1, "Bearer s3cr3t");
        assert_eq!(merged[1].1, "k-123");
        assert_eq!(merged[2].1, "plain-val");
    }

    #[test]
    fn sensitive_header_and_placeholder_matching_are_precise() {
        assert!(is_sensitive_header_name("X-Signature"));
        assert!(is_sensitive_header_name("X-Custom-Token"));
        assert!(is_sensitive_header_name("X-Client-Secret"));
        assert!(is_sensitive_header_name("X-OAuth-State"));
        assert!(!is_sensitive_header_name("X-Custom-Header"));

        assert!(is_redacted_placeholder("***"));
        assert!(is_redacted_placeholder("********"));
        assert!(is_redacted_placeholder("[REDACTED]"));
        assert!(!is_redacted_placeholder("hello***world"));
        assert!(!is_redacted_placeholder("normal-value"));
        assert!(!is_redacted_placeholder(""));
    }
}
