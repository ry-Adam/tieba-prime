//! Bearer Token 鉴权中间件（支持桌面本地 Token、云端密码登录会话与有效期/撤销、以及单次 WS 票据）

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::{
    Json,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::state::AppState;

const SESSION_TTL_HOURS: i64 = 24 * 7;
const WS_TICKET_TTL_SECS: i64 = 60;
const PBKDF2_ITERATIONS: u32 = 100_000;
const PBKDF2_PREFIX: &str = "pbkdf2$";
const LOGIN_MAX_FAILURES: u32 = 5;
const LOGIN_WINDOW_SECS: i64 = 60;
const LOGIN_LOCKOUT_SECS: i64 = 60;
const LOGIN_MAX_TRACKED_SOURCES: usize = 1024;

#[derive(Clone, Debug)]
struct WsTicketEntry {
    expires_at: DateTime<Utc>,
    session_id: Option<String>,
}

#[derive(Clone, Debug)]
struct LoginFailureState {
    count: u32,
    window_start: DateTime<Utc>,
    locked_until: Option<DateTime<Utc>>,
}

/// 仅限服务端进程内 `invoke_app_api` 通过 `tower::ServiceExt::oneshot` 注入的内部派发标记。
/// 外部 HTTP 请求无法构造该 Rust 类型扩展，从而在保持完整路由与权限护栏的同时避免重复鉴权拦截。
#[derive(Debug, Clone, Copy)]
pub(crate) struct InternalAssistantDispatch;

#[derive(Clone, Default)]
pub struct AuthManager {
    local_token: Option<String>,
    /// 带版本前缀的口令摘要（新签发为 `pbkdf2$<iters>$<salt_hex>$<hash_hex>`，兼容旧单轮 SHA-256 摘要）
    admin_password_hash: Option<String>,
    sessions: Arc<Mutex<HashMap<String, DateTime<Utc>>>>,
    ws_tickets: Arc<Mutex<HashMap<String, WsTicketEntry>>>,
    login_failures: Arc<Mutex<HashMap<String, LoginFailureState>>>,
}

impl AuthManager {
    pub fn new(local_token: Option<String>, admin_password: Option<String>) -> Self {
        let local_token = local_token.filter(|s| !s.trim().is_empty());
        let admin_password_hash = admin_password.filter(|s| !s.is_empty()).map(|pw| {
            if pw.starts_with(PBKDF2_PREFIX) {
                pw
            } else {
                hash_password_pbkdf2(&pw, PBKDF2_ITERATIONS)
            }
        });
        Self {
            local_token,
            admin_password_hash,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            ws_tickets: Arc::new(Mutex::new(HashMap::new())),
            login_failures: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn auth_required(&self) -> bool {
        self.local_token.is_some() || self.admin_password_hash.is_some()
    }

    pub fn admin_password_enabled(&self) -> bool {
        self.admin_password_hash.is_some()
    }

    /// 检查来源是否处于登录爆破冷却期；返回剩余锁定秒数。
    pub fn login_retry_after_secs(&self, source: &str) -> Option<i64> {
        let now = Utc::now();
        let mut map = self.login_failures.lock().ok()?;
        map.retain(|_, st| {
            st.locked_until.is_some_and(|u| u > now)
                || (now - st.window_start).num_seconds() < LOGIN_WINDOW_SECS
        });
        let st = map.get(source)?;
        st.locked_until
            .filter(|u| *u > now)
            .map(|u| (u - now).num_seconds().max(1))
    }

    fn record_login_failure(&self, source: &str) {
        let now = Utc::now();
        if let Ok(mut map) = self.login_failures.lock() {
            if map.len() >= LOGIN_MAX_TRACKED_SOURCES && !map.contains_key(source) {
                map.retain(|_, st| {
                    st.locked_until.is_some_and(|u| u > now)
                        || (now - st.window_start).num_seconds() < LOGIN_WINDOW_SECS
                });
                if map.len() >= LOGIN_MAX_TRACKED_SOURCES
                    && let Some(oldest_key) = map
                        .iter()
                        .min_by_key(|(_, st)| st.window_start)
                        .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest_key);
                }
            }
            let entry = map.entry(source.to_string()).or_insert(LoginFailureState {
                count: 0,
                window_start: now,
                locked_until: None,
            });
            if (now - entry.window_start).num_seconds() >= LOGIN_WINDOW_SECS {
                entry.count = 0;
                entry.window_start = now;
                entry.locked_until = None;
            }
            entry.count = entry.count.saturating_add(1);
            if entry.count >= LOGIN_MAX_FAILURES {
                entry.locked_until = Some(now + Duration::seconds(LOGIN_LOCKOUT_SECS));
            }
        }
    }

    fn clear_login_failures(&self, source: &str) {
        if let Ok(mut map) = self.login_failures.lock() {
            map.remove(source);
        }
    }

    pub fn login_with_password(&self, password: &str) -> Option<String> {
        self.login_with_password_from(password, "default").ok()
    }

    /// 带来源失败限频的口令登录；触发限频时返回 `Err(retry_after_secs)`。
    pub fn login_with_password_from(
        &self,
        password: &str,
        source: &str,
    ) -> Result<String, Option<i64>> {
        let Some(expected) = self.admin_password_hash.as_deref() else {
            return Err(None);
        };
        if let Some(wait_secs) = self.login_retry_after_secs(source) {
            return Err(Some(wait_secs));
        }
        if !verify_password_hash(password, expected) {
            self.record_login_failure(source);
            return Err(None);
        }
        self.clear_login_failures(source);
        let token = format!("tp_{}", uuid::Uuid::new_v4().simple());
        let expires_at = Utc::now() + Duration::hours(SESSION_TTL_HOURS);
        if let Ok(mut set) = self.sessions.lock() {
            let now = Utc::now();
            set.retain(|_, exp| *exp > now);
            const MAX_SESSIONS: usize = 256;
            while set.len() >= MAX_SESSIONS {
                if let Some(oldest_k) = set
                    .iter()
                    .min_by_key(|(_, exp)| **exp)
                    .map(|(k, _)| k.clone())
                {
                    set.remove(&oldest_k);
                } else {
                    break;
                }
            }
            set.insert(token.clone(), expires_at);
        }
        Ok(token)
    }

    /// 撤销指定登录会话令牌（登出即时失效），并同步吊销该会话名下全部未消费 `ws-ticket`。
    pub fn revoke_token(&self, token: &str) -> bool {
        let removed = if let Ok(mut set) = self.sessions.lock() {
            set.remove(token).is_some()
        } else {
            false
        };
        if let Ok(mut tickets) = self.ws_tickets.lock() {
            tickets.retain(|_, entry| entry.session_id.as_deref() != Some(token));
        }
        removed
    }

    /// 签发短期单次 WebSocket 票据（绑定对应 `session_id` 以便登出/撤销时联动吊销）
    pub fn issue_ws_ticket(&self) -> String {
        self.issue_ws_ticket_for_session(None)
    }

    pub fn issue_ws_ticket_for_session(&self, session_id: Option<&str>) -> String {
        let ticket = format!("wst_{}", uuid::Uuid::new_v4().simple());
        let expires_at = Utc::now() + Duration::seconds(WS_TICKET_TTL_SECS);
        let bound_session = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Ok(mut tickets) = self.ws_tickets.lock() {
            let now = Utc::now();
            tickets.retain(|_, entry| entry.expires_at > now);
            const MAX_WS_TICKETS: usize = 1024;
            while tickets.len() >= MAX_WS_TICKETS {
                if let Some(oldest_k) = tickets
                    .iter()
                    .min_by_key(|(_, entry)| entry.expires_at)
                    .map(|(k, _)| k.clone())
                {
                    tickets.remove(&oldest_k);
                } else {
                    break;
                }
            }
            tickets.insert(
                ticket.clone(),
                WsTicketEntry {
                    expires_at,
                    session_id: bound_session,
                },
            );
        }
        ticket
    }

    /// 消费短期单次 WebSocket 票据（若绑定了会话，会再次核验会话仍有效）
    pub fn consume_ws_ticket(&self, ticket: &str) -> bool {
        let now = Utc::now();
        let entry = if let Ok(mut tickets) = self.ws_tickets.lock() {
            tickets.retain(|_, e| e.expires_at > now);
            tickets.remove(ticket)
        } else {
            return false;
        };
        let Some(entry) = entry else {
            return false;
        };
        if entry.expires_at <= now {
            return false;
        }
        if let Some(ref sid) = entry.session_id {
            return self.verify_token(sid);
        }
        true
    }

    pub fn verify_token(&self, token: &str) -> bool {
        if token.is_empty() {
            return false;
        }
        if let Some(expected) = &self.local_token
            && constant_time_eq(expected.as_bytes(), token.as_bytes())
        {
            return true;
        }
        let now = Utc::now();
        if let Ok(mut set) = self.sessions.lock() {
            set.retain(|_, exp| *exp > now);
            if set.get(token).is_some_and(|exp| *exp > now) {
                return true;
            }
        }
        false
    }
}

pub(crate) fn hash_secret(s: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    let out = h.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let mut h = Sha256::new();
        h.update(key);
        key_block[..32].copy_from_slice(&h.finalize());
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

/// 纯 Rust PBKDF2-HMAC-SHA256（RFC 2898 / 6070，单块 32 字节输出），零新增依赖。
pub(crate) fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &salt_block);
    let mut t = u;
    for _ in 1..iterations.max(1) {
        u = hmac_sha256(password, &u);
        for (dst, src) in t.iter_mut().zip(u.iter()) {
            *dst ^= *src;
        }
    }
    t
}

/// 生成带版本前缀与随机 16 字节盐值的 PBKDF2 口令哈希。
pub(crate) fn hash_password_pbkdf2(password: &str, iterations: u32) -> String {
    use rand::RngCore;
    let mut salt = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    let dk = pbkdf2_hmac_sha256(password.as_bytes(), &salt, iterations);
    format!(
        "{PBKDF2_PREFIX}{iterations}${}${}",
        hex::encode(salt),
        hex::encode(dk)
    )
}

/// 核验口令：支持 `pbkdf2$<iters>$<salt_hex>$<hash_hex>`，向下兼容旧版 64 位单轮 SHA-256 hex。
pub(crate) fn verify_password_hash(password: &str, stored: &str) -> bool {
    if let Some(rest) = stored.strip_prefix(PBKDF2_PREFIX) {
        let mut parts = rest.split('$');
        let (Some(iter_s), Some(salt_hex), Some(hash_hex), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        let Ok(iters) = iter_s.parse::<u32>() else {
            return false;
        };
        if !(1..=1_000_000).contains(&iters) {
            return false;
        }
        let (Ok(salt), Ok(expected)) = (hex::decode(salt_hex), hex::decode(hash_hex)) else {
            return false;
        };
        if expected.len() != 32 {
            return false;
        }
        let actual = pbkdf2_hmac_sha256(password.as_bytes(), &salt, iters);
        return constant_time_eq(&expected, &actual);
    }
    if stored.len() == 64
        && let Ok(expected) = hex::decode(stored)
    {
        let actual = hash_secret(password);
        return constant_time_eq(&expected, &actual);
    }
    false
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 解析查询参数值并执行标准 URL 百分号解码（兼容 `+` 与 `%2B` / `%3D` 等保留字符）
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((h << 4) | l);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn extract_bearer_token(req: &Request) -> Option<String> {
    req.headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn extract_ws_query_param(req: &Request, key: &str) -> Option<String> {
    if req.uri().path() != "/api/ws" {
        return None;
    }
    let query = req.uri().query()?;
    let prefix = format!("{key}=");
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix(&prefix) {
            return Some(percent_decode(val));
        }
    }
    None
}

fn is_loopback_host_header(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let host = if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((ipv6, after)) = rest.split_once(']') else {
            return false;
        };
        if !after.is_empty() {
            let Some(port) = after.strip_prefix(':') else {
                return false;
            };
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
        }
        ipv6
    } else if let Some((name, port)) = trimmed.rsplit_once(':') {
        if !name.contains(':') && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            name
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    let lower = host.to_ascii_lowercase();
    lower == "localhost" || lower == "127.0.0.1" || lower == "::1"
}

pub async fn require_auth(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if req.extensions().get::<InternalAssistantDispatch>().is_some() {
        return next.run(req).await;
    }
    let path = req.uri().path();
    if path == "/api/health" || path == "/api/auth/login" || !path.starts_with("/api/") {
        return next.run(req).await;
    }
    if !state.auth.auth_required() {
        // 远端/自托管模式未配置任何鉴权凭据时一律拒绝访问，避免经反代 Host: localhost 绕过鉴权
        if crate::cli::is_strict_remote_mode(&state.config.mode) && !state.config.fixture_mode {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "ok": false,
                    "error": "远端或自托管模式未配置访问凭据，已拒绝未认证请求",
                    "code": "missing_auth_config"
                })),
            )
                .into_response();
        }
        // D1-03: 本地免登录模式下拒绝非回环 Host 头，防御 DNS rebinding
        if let Some(host_val) = req.headers().get(header::HOST) {
            let Ok(host_str) = host_val.to_str() else {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "ok": false,
                        "error": "非法 Host 请求头，已拒绝本地免登录访问",
                        "code": "invalid_host"
                    })),
                )
                    .into_response();
            };
            if !is_loopback_host_header(host_str) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "ok": false,
                        "error": "非回环 Host 请求头，已拒绝本地免登录访问",
                        "code": "invalid_host"
                    })),
                )
                    .into_response();
            }
        }
        return next.run(req).await;
    }
    if let Some(token) = extract_bearer_token(&req)
        && state.auth.verify_token(&token)
    {
        return next.run(req).await;
    }
    if path == "/api/ws"
        && let Some(ticket) = extract_ws_query_param(&req, "ticket")
        && state.auth.consume_ws_ticket(&ticket)
    {
        return next.run(req).await;
    }
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "ok": false,
            "error": "请先完成身份验证",
            "code": "unauthorized"
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_revoke_and_ws_ticket_single_use() {
        let auth = AuthManager::new(Some("tok+with/special=".to_string()), Some("pw123".to_string()));
        assert!(auth.verify_token("tok+with/special="));
        let session = auth.login_with_password("pw123").unwrap();
        assert!(auth.verify_token(&session));

        let linked_ticket = auth.issue_ws_ticket_for_session(Some(&session));
        assert!(auth.revoke_token(&session));
        assert!(!auth.verify_token(&session));
        // 登出后同会话名下尚未消费的 ws-ticket 必须同步失效
        assert!(!auth.consume_ws_ticket(&linked_ticket));

        let ticket = auth.issue_ws_ticket();
        assert!(auth.consume_ws_ticket(&ticket));
        assert!(!auth.consume_ws_ticket(&ticket));
    }

    #[test]
    fn pbkdf2_hash_and_legacy_compat_and_rate_limit() {
        let h = hash_password_pbkdf2("secret-pass", 1_000);
        assert!(h.starts_with("pbkdf2$1000$"));
        assert!(verify_password_hash("secret-pass", &h));
        assert!(!verify_password_hash("wrong-pass", &h));

        let legacy_hex = hex::encode(hash_secret("old-pass"));
        assert!(verify_password_hash("old-pass", &legacy_hex));
        assert!(!verify_password_hash("bad", &legacy_hex));

        let auth = AuthManager::new(None, Some("pw123".to_string()));
        for _ in 0..LOGIN_MAX_FAILURES {
            assert!(auth.login_with_password_from("wrong", "1.2.3.4").is_err());
        }
        // 第 6 次即便是正确口令，仍应被限频拦截并返回 Retry-After 秒数
        let err = auth.login_with_password_from("pw123", "1.2.3.4").unwrap_err();
        assert!(err.is_some_and(|s| s > 0));
        // 其他来源不受影响
        assert!(auth.login_with_password_from("pw123", "5.6.7.8").is_ok());
    }

    #[test]
    fn percent_decode_handles_reserved_chars() {
        assert_eq!(percent_decode("abc%2Bdef%3D%2F"), "abc+def=/");
    }
}
