use axum::{
    Json,
    body::Body,
    extract::{
        Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use serde_json::{Value, json};
use tieba_prime_domain::{
    CacheStatsView, LoopBanStatus, UpdateCheckResult, UpdatePreferences, WsEvent,
};
use tokio::sync::{Semaphore, watch};

use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::{APP_NAME, APP_VERSION, AppState};

fn db_unavailable_response(state: &AppState, uptime_secs: i64) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "ok": false,
            "error": "database unavailable",
            "code": "db_unavailable",
            "status": "error",
            "db_kind": state.store.db_kind(),
            "uptime_secs": uptime_secs,
        })),
    )
        .into_response()
}

pub async fn health(State(state): State<AppState>) -> Response {
    let uptime_secs = (chrono::Utc::now() - state.started_at).num_seconds().max(0);
    let active_patrol_forums = match state.store.list_forums().await {
        Ok(v) => v.into_iter().filter(|f| f.patrol_enabled).count(),
        Err(err) => {
            tracing::error!(error = %err, "健康检查查询监控贴吧失败，数据库不可用");
            return db_unavailable_response(&state, uptime_secs);
        }
    };
    let active_loop_bans = match state.store.list_loop_bans(None).await {
        Ok(v) => v
            .into_iter()
            .filter(|t| t.status == LoopBanStatus::Active)
            .count(),
        Err(err) => {
            tracing::error!(error = %err, "健康检查查询循环封禁失败，数据库不可用");
            return db_unavailable_response(&state, uptime_secs);
        }
    };
    let pending_reviews = match state.store.list_reviews(Some("pending"), None).await {
        Ok(v) => v.len(),
        Err(err) => {
            tracing::error!(error = %err, "健康检查查询待审核队列失败，数据库不可用");
            return db_unavailable_response(&state, uptime_secs);
        }
    };

    // CR-37: 统一健康响应，同时兼容原有字段与桌面/状态栏监控字段
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "data": {
                "status": "ok",
                "name": APP_NAME,
                "app_name": APP_NAME,
                "version": APP_VERSION,
                "mode": state.config.mode,
                "fixture_mode": state.config.fixture_mode,
                "db_kind": state.store.db_kind(),
                "test_guard_active": state.test_guard_active,
                "auth_required": state.auth.auth_required(),
                "patrol_paused": state.is_patrol_paused(),
                "active_patrol_forums": active_patrol_forums,
                "active_loop_bans": active_loop_bans,
                "pending_reviews": pending_reviews,
                "uptime_secs": uptime_secs,
            }
        })),
    )
        .into_response()
}

pub async fn cache_stats(
    State(state): State<AppState>,
) -> ApiResult<CacheStatsView> {
    ok_json(state.cache_stats().await?)
}

pub async fn run_retention_now(State(state): State<AppState>) -> ApiResult<Value> {
    let report = state.store.run_retention_maintenance(chrono::Utc::now()).await?;
    ok_json(serde_json::to_value(report).map_err(|e| ApiError::internal(e.to_string()))?)
}

pub async fn erase_user_privacy_data(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
) -> ApiResult<Value> {
    let trimmed = portrait.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("portrait 不能为空"));
    }
    let deleted = state.store.erase_user_data(trimmed).await?;
    ok_json(deleted)
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateCheckQuery {
    pub force: Option<String>,
    pub platform: Option<String>,
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
}

async fn load_update_prefs(state: &AppState) -> UpdatePreferences {
    state
        .store
        .get_system_setting(crate::update::UPDATE_PREFS_SETTING_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value::<UpdatePreferences>(v).ok())
        .unwrap_or_default()
}

pub async fn check_update(
    State(state): State<AppState>,
    Query(q): Query<UpdateCheckQuery>,
) -> ApiResult<UpdateCheckResult> {
    let force = matches!(
        q.force.as_deref().map(str::trim),
        Some("1" | "true" | "TRUE" | "yes")
    );
    let prefs = load_update_prefs(&state).await;
    let platform_hint = q.platform.as_deref().or(q.os.as_deref());
    let res = crate::update::check_for_updates_with_arch(
        APP_VERSION,
        platform_hint,
        q.arch.as_deref(),
        force,
        &prefs,
    )
    .await;
    ok_json(res)
}

pub async fn get_update_prefs(State(state): State<AppState>) -> ApiResult<UpdatePreferences> {
    ok_json(load_update_prefs(&state).await)
}

pub async fn put_update_prefs(
    State(state): State<AppState>,
    Json(req): Json<UpdatePreferences>,
) -> ApiResult<UpdatePreferences> {
    let mirror_prefix = crate::update::validate_mirror_prefix(req.mirror_prefix.as_deref())
        .map_err(ApiError::bad_request)?;
    if let Some(ref prefix) = mirror_prefix {
        crate::update::validate_mirror_prefix_host_public(prefix)
            .await
            .map_err(ApiError::bad_request)?;
    }
    let skipped_version = req
        .skipped_version
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let cleaned = UpdatePreferences {
        auto_check: req.auto_check,
        skipped_version,
        mirror_prefix,
    };
    let val = serde_json::to_value(&cleaned)
        .map_err(|e| ApiError::internal(format!("序列化更新偏好失败：{e}")))?;
    state
        .store
        .set_system_setting(crate::update::UPDATE_PREFS_SETTING_KEY, &val)
        .await?;
    crate::update::invalidate_update_cache();
    ok_json(cleaned)
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub password: String,
}

impl std::fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginRequest")
            .field("password", &"[REDACTED]")
            .finish()
    }
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> ApiResult<Value> {
    if !state.auth.auth_required() {
        return ok_json(json!({ "token": "", "auth_required": false }));
    }
    let trust_proxy = std::env::var("TIEBA_PRIME_TRUST_PROXY")
        .is_ok_and(|v| v.trim() == "1");
    let source = if trust_proxy {
        headers
            .get("x-real-ip")
            .or_else(|| headers.get("x-forwarded-for"))
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("default")
    } else {
        "default"
    };
    match state.auth.login_with_password_from(&req.password, source) {
        Ok(token) => ok_json(json!({ "token": token, "auth_required": true })),
        Err(Some(retry_secs)) => {
            let mut err = ApiError::with_code(
                StatusCode::TOO_MANY_REQUESTS,
                "login_rate_limited",
                format!("登录失败次数过多，请在 {retry_secs} 秒后重试"),
            );
            err.retry_after_secs = Some(retry_secs.max(1) as u64);
            Err(err)
        }
        Err(None) => Err(ApiError::unauthorized("管理口令不正确")),
    }
}

/// CR-08: 登出并立即撤销当前会话令牌（同步吊销该会话名下全部 ws-ticket）
pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Value> {
    let revoked = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .is_some_and(|t| state.auth.revoke_token(t));
    ok_json(json!({ "ok": true, "revoked": revoked }))
}

/// CR-08: 签发短期单次 WebSocket 票据，并与当前会话令牌绑定以便登出/撤销时联动吊销
pub async fn ws_ticket(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Value> {
    let session_id = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    let ticket = state.auth.issue_ws_ticket_for_session(session_id);
    ok_json(json!({ "ticket": ticket, "ttl_secs": 60 }))
}

/// CR-31 / GAP-10: 全局巡检暂停状态查询与切换
pub async fn get_patrol_state(State(state): State<AppState>) -> ApiResult<Value> {
    ok_json(json!({ "paused": state.is_patrol_paused() }))
}

#[derive(Debug, Deserialize)]
pub struct SetPatrolStateRequest {
    pub paused: bool,
}

pub async fn set_patrol_state(
    State(state): State<AppState>,
    Json(req): Json<SetPatrolStateRequest>,
) -> ApiResult<Value> {
    state.set_patrol_paused(req.paused).await?;
    if !req.paused {
        state.patrol_notify.notify_one();
    }
    ok_json(json!({ "paused": state.is_patrol_paused() }))
}

#[derive(Debug, Deserialize)]
pub struct PausePatrolRequest {
    pub paused: Option<bool>,
}

pub async fn pause_patrol(
    State(state): State<AppState>,
    body: axum::body::Bytes,
) -> ApiResult<Value> {
    let paused = if body.iter().all(|b| b.is_ascii_whitespace()) {
        true
    } else {
        let req: PausePatrolRequest = serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad_request(format!("无效的暂停参数：{e}")))?;
        req.paused.unwrap_or(true)
    };
    state.set_patrol_paused(paused).await?;
    if !paused {
        state.patrol_notify.notify_one();
    }
    ok_json(json!({ "paused": state.is_patrol_paused() }))
}

pub async fn resume_patrol(State(state): State<AppState>) -> ApiResult<Value> {
    state.set_patrol_paused(false).await?;
    state.patrol_notify.notify_one();
    ok_json(json!({ "paused": false }))
}

const MAX_WS_CONNECTIONS: usize = 128;
const WS_PING_INTERVAL: Duration = Duration::from_secs(30);
const WS_READ_IDLE_TIMEOUT: Duration = Duration::from_secs(90);
const WS_SEND_TIMEOUT: Duration = Duration::from_secs(10);

fn ws_connection_semaphore() -> &'static Arc<Semaphore> {
    static SEM: std::sync::OnceLock<Arc<Semaphore>> = std::sync::OnceLock::new();
    SEM.get_or_init(|| Arc::new(Semaphore::new(MAX_WS_CONNECTIONS)))
}

fn is_cloud_env() -> bool {
    std::env::var("TIEBA_PRIME_MODE")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "cloud" | "server"))
}

#[cfg(test)]
pub(crate) fn is_allowed_ws_origin(origin: &str) -> bool {
    is_allowed_ws_origin_for_mode(origin, is_cloud_env())
}

pub(crate) fn is_allowed_ws_origin_for_mode(origin: &str, cloud_mode: bool) -> bool {
    let o = origin.trim();
    if o.is_empty() {
        return true;
    }
    let lower = o.to_ascii_lowercase();
    // P1-20: 明确拒绝 Origin: null 与 file://，防止本地 HTML / sandboxed iframe 跨站劫持 WS
    if lower == "null" || lower.starts_with("file://") {
        return false;
    }
    if lower.starts_with("app://") || lower.starts_with("tauri://") {
        return true;
    }
    if !cloud_mode
        && (lower == "http://tauri.localhost" || lower == "https://tauri.localhost")
    {
        return true;
    }
    if !cloud_mode
        && let Ok(url) = reqwest::Url::parse(o)
    {
        let scheme = url.scheme();
        if (scheme == "http" || scheme == "https")
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        {
            return true;
        }
    }
    if let Ok(allowed) = std::env::var("TIEBA_PRIME_ALLOWED_ORIGINS") {
        for item in allowed.split(',') {
            let clean = item.trim().to_ascii_lowercase();
            if !clean.is_empty() && lower == clean {
                return true;
            }
        }
    }
    false
}

fn ws_uses_cloud_origin_policy(state: &AppState) -> bool {
    let mode_lower = state.config.mode.trim().to_ascii_lowercase();
    is_cloud_env()
        || matches!(mode_lower.as_str(), "cloud" | "cloud_server")
        || state.auth.admin_password_enabled()
}

pub async fn ws_upgrade(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    // CR-01 / P1-20: 校验 WebSocket 升级来源（云端模式下不放行任意 localhost 端口）
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let host_matches = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|host| {
            let o = origin.trim().to_ascii_lowercase();
            let h = host.trim().to_ascii_lowercase();
            o == format!("http://{h}") || o == format!("https://{h}")
        });
    // 移动端 / 桌面端本机模式也会启用 local_token（auth_required == true），
    // 不能因此误判为云端模式而拒绝 tauri.localhost 的合法 WebSocket 升级。
    let cloud_mode = ws_uses_cloud_origin_policy(&state);
    if !origin.is_empty() && !host_matches && !is_allowed_ws_origin_for_mode(origin, cloud_mode) {
        return (StatusCode::FORBIDDEN, "禁止跨站 WebSocket 连接").into_response();
    }
    let Ok(permit) = ws_connection_semaphore().clone().try_acquire_owned() else {
        tracing::warn!("WebSocket 并发连接已达上限 ({MAX_WS_CONNECTIONS})，拒绝新连接");
        return (StatusCode::SERVICE_UNAVAILABLE, "WebSocket 连接数已达上限").into_response();
    };
    ws.on_upgrade(move |socket| handle_socket(socket, state, permit))
}

async fn ws_send_with_timeout(socket: &mut WebSocket, msg: Message) -> bool {
    matches!(
        tokio::time::timeout(WS_SEND_TIMEOUT, socket.send(msg)).await,
        Ok(Ok(()))
    )
}

async fn handle_socket(
    mut socket: WebSocket,
    state: AppState,
    _permit: tokio::sync::OwnedSemaphorePermit,
) {
    let mut rx = state.ws.subscribe();
    if let Ok(text) = serde_json::to_string(&WsEvent::Ping)
        && !ws_send_with_timeout(&mut socket, Message::Text(text.into())).await
    {
        return;
    }
    let mut ping_ticker = tokio::time::interval(WS_PING_INTERVAL);
    ping_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    ping_ticker.tick().await;
    let mut last_recv = Instant::now();
    loop {
        tokio::select! {
            _ = ping_ticker.tick() => {
                if last_recv.elapsed() >= WS_READ_IDLE_TIMEOUT {
                    tracing::debug!("WebSocket 读空闲超时，主动断开连接");
                    break;
                }
                if !ws_send_with_timeout(&mut socket, Message::Ping(Vec::new().into())).await {
                    break;
                }
            }
            evt = rx.recv() => {
                match evt {
                    Ok(event) => {
                        if let Ok(text) = serde_json::to_string(&event)
                            && !ws_send_with_timeout(&mut socket, Message::Text(text.into())).await
                        {
                            break;
                        }
                    }
                    // R5-P1-13: 广播滞后不再静默丢弃，下发 ResyncRequired 提醒前端重拉快照
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                        tracing::warn!(dropped, "WebSocket 广播滞后，通知客户端 resync_required");
                        if let Ok(text) = serde_json::to_string(&WsEvent::ResyncRequired { dropped })
                            && !ws_send_with_timeout(&mut socket, Message::Text(text.into())).await
                        {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(t))) if t.trim().eq_ignore_ascii_case("ping") => {
                        last_recv = Instant::now();
                        if let Ok(text) = serde_json::to_string(&WsEvent::Ping)
                            && !ws_send_with_timeout(&mut socket, Message::Text(text.into())).await
                        {
                            break;
                        }
                    }
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Ping(_))) | Some(Ok(Message::Text(_))) | Some(Ok(Message::Binary(_))) => {
                        last_recv = Instant::now();
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                }
            }
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct MediaStreamQuery {
    pub url: String,
}

const ALLOWED_MEDIA_HOST_SUFFIXES: &[&str] = &[
    "baidu.com",
    "bdstatic.com",
    "bdimg.com",
    "bcebos.com",
    "tiebaimg.com",
    "hiphotos.baidu.com",
];

fn validate_media_url(raw: &str) -> Result<reqwest::Url, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("媒体地址无效");
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "媒体地址格式无效")?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return Err("仅支持 http 或 https 媒体地址"),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("媒体地址不允许包含认证信息");
    }
    let host = parsed
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
        .ok_or("媒体地址缺少主机名")?;
    if host.parse::<IpAddr>().is_ok() {
        return Err("不允许直接访问 IP 地址");
    }
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return Err("不允许访问内网地址");
    }
    let allowed = ALLOWED_MEDIA_HOST_SUFFIXES.iter().any(|suffix| {
        host == *suffix
            || (host.len() > suffix.len()
                && host.ends_with(suffix)
                && host.as_bytes()[host.len() - suffix.len() - 1] == b'.')
    });
    if !allowed {
        return Err("该媒体域名不在允许列表中");
    }
    Ok(parsed)
}

/// 判断 IP 是否属于禁止出站访问的私网/回环/链路本地/元数据/保留地址。
pub(crate) fn is_forbidden_outbound_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
                || (v4.octets()[0] == 198 && matches!(v4.octets()[1], 18 | 19))
                || v4.octets()[0] == 0
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_outbound_ip(IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg0 & 0xfe00) == 0xfc00
                || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

/// 异步解析主机名并拒绝任何私网/回环/链路本地/元数据 IP，返回可固定绑定的公网 SocketAddr 列表。
pub(crate) async fn resolve_and_validate_public_addrs(
    host: &str,
    port: u16,
) -> Result<Vec<std::net::SocketAddr>, String> {
    let trimmed = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if trimmed.is_empty() {
        return Err("主机名为空".to_string());
    }
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        if is_forbidden_outbound_ip(ip) {
            return Err("拒绝访问内网或保留 IP 地址".to_string());
        }
        return Ok(vec![std::net::SocketAddr::new(ip, port)]);
    }
    let resolved: Vec<std::net::SocketAddr> = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((trimmed, port)),
    )
    .await
    .map_err(|_| "DNS 解析超时".to_string())?
    .map_err(|e| format!("DNS 解析失败：{e}"))?
    .collect();
    if resolved.is_empty() {
        return Err("DNS 未返回任何地址".to_string());
    }
    for addr in &resolved {
        if is_forbidden_outbound_ip(addr.ip()) {
            return Err(format!("域名解析指向受限地址：{}", addr.ip()));
        }
    }
    Ok(resolved)
}

/// 严格媒体 Content-Type 白名单（绝对禁止 `text/html`、`image/svg+xml`、`application/xhtml+xml`、`text/javascript` 等）。
pub(crate) fn is_allowed_media_mime(mime: &str) -> bool {
    matches!(
        mime,
        "image/jpeg"
            | "image/jpg"
            | "image/png"
            | "image/gif"
            | "image/webp"
            | "image/bmp"
            | "image/avif"
            | "image/heic"
            | "image/heif"
            | "image/tiff"
            | "image/x-icon"
            | "video/mp4"
            | "video/webm"
            | "video/ogg"
            | "video/quicktime"
            | "video/x-flv"
            | "video/mpeg"
            | "video/3gpp"
            | "audio/mpeg"
            | "audio/mp4"
            | "audio/ogg"
            | "audio/webm"
            | "audio/wav"
            | "audio/x-wav"
            | "audio/aac"
            | "audio/flac"
    )
}

/// 根据文件魔数识别安全的图片/音视频 MIME。
pub(crate) fn sniff_safe_media_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 3 && bytes[0..3] == [0xFF, 0xD8, 0xFF] {
        return Some("image/jpeg");
    }
    if bytes.len() >= 8 && bytes[0..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some("image/png");
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return Some("audio/wav");
    }
    if bytes.len() >= 2 && &bytes[0..2] == b"BM" {
        return Some("image/bmp");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if brand == b"avif" || brand == b"avis" {
            return Some("image/avif");
        }
        if brand == b"heic" || brand == b"heix" || brand == b"hevc" || brand == b"mif1" {
            return Some("image/heic");
        }
        if brand == b"qt  " {
            return Some("video/quicktime");
        }
        return Some("video/mp4");
    }
    if bytes.len() >= 4 && bytes[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return Some("video/webm");
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"OggS" {
        return Some("video/ogg");
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"fLaC" {
        return Some("audio/flac");
    }
    if bytes.len() >= 3 && &bytes[0..3] == b"ID3" {
        return Some("audio/mpeg");
    }
    if bytes.len() >= 3 && &bytes[0..3] == b"FLV" {
        return Some("video/x-flv");
    }
    None
}

/// 校验并返回安全的响应 `Content-Type`（严格禁止危险 MIME；对 `application/octet-stream` 按魔数识别，否则拒绝）。
pub(crate) fn validate_safe_media_content_type(
    raw_header: Option<&str>,
    head_bytes: &[u8],
) -> Option<&'static str> {
    let base = raw_header
        .and_then(|s| s.split(';').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if base.is_empty() || base == "application/octet-stream" || base == "binary/octet-stream" {
        return sniff_safe_media_mime(head_bytes);
    }
    if !is_allowed_media_mime(&base) {
        return None;
    }
    match base.as_str() {
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/png" => Some("image/png"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        "image/bmp" => Some("image/bmp"),
        "image/avif" => Some("image/avif"),
        "image/heic" => Some("image/heic"),
        "image/heif" => Some("image/heif"),
        "image/tiff" => Some("image/tiff"),
        "image/x-icon" => Some("image/x-icon"),
        "video/mp4" => Some("video/mp4"),
        "video/webm" => Some("video/webm"),
        "video/ogg" => Some("video/ogg"),
        "video/quicktime" => Some("video/quicktime"),
        "video/x-flv" => Some("video/x-flv"),
        "video/mpeg" => Some("video/mpeg"),
        "video/3gpp" => Some("video/3gpp"),
        "audio/mpeg" => Some("audio/mpeg"),
        "audio/mp4" => Some("audio/mp4"),
        "audio/ogg" => Some("audio/ogg"),
        "audio/webm" => Some("audio/webm"),
        "audio/wav" | "audio/x-wav" => Some("audio/wav"),
        "audio/aac" => Some("audio/aac"),
        "audio/flac" => Some("audio/flac"),
        _ => None,
    }
}

pub(crate) fn should_omit_media_referer(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == "bcebos.com" || h.ends_with(".bcebos.com")
}

fn build_media_get(
    client: &reqwest::Client,
    url: &reqwest::Url,
    range_header: Option<&str>,
    send_referer: bool,
) -> reqwest::RequestBuilder {
    let mut req = client.get(url.clone()).header(
        header::USER_AGENT,
        "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36",
    );
    if send_referer {
        req = req.header(header::REFERER, "https://tieba.baidu.com/");
    }
    if let Some(range_str) = range_header {
        req = req.header(header::RANGE, range_str);
    }
    req
}

pub(crate) fn media_request_timeout(range_header: Option<&str>) -> Duration {
    if range_header.is_some() {
        Duration::from_secs(60)
    } else {
        Duration::from_secs(12)
    }
}

async fn send_pinned_media_get(
    initial_url: reqwest::Url,
    range_header: Option<&str>,
) -> Result<reqwest::Response, (StatusCode, String)> {
    const MAX_REDIRECTS: usize = 5;
    let mut current = initial_url;
    for hop in 0..=MAX_REDIRECTS {
        let host = current
            .host_str()
            .ok_or_else(|| (StatusCode::BAD_REQUEST, "媒体 URL 缺少主机名".to_string()))?
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let port = current
            .port_or_known_default()
            .unwrap_or(if current.scheme() == "https" { 443 } else { 80 });
        let addrs = resolve_and_validate_public_addrs(&host, port)
            .await
            .map_err(|msg| (StatusCode::FORBIDDEN, msg))?;
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .timeout(media_request_timeout(range_header))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .use_rustls_tls()
            .resolve_to_addrs(&host, &addrs)
            .build()
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("构建请求客户端失败：{e}")))?;

        let omit_referer = should_omit_media_referer(&host);
        let first_resp = build_media_get(&client, &current, range_header, !omit_referer)
            .send()
            .await;
        let resp = match first_resp {
            Ok(r) if !omit_referer && r.status() == StatusCode::FORBIDDEN => {
                tracing::debug!(host = %host, "媒体代理带 Referer 返回 403，改用无 Referer 重试");
                build_media_get(&client, &current, range_header, false)
                    .send()
                    .await
                    .map_err(|e| (StatusCode::BAD_GATEWAY, format!("媒体上游请求失败：{e}")))?
            }
            Err(e) if !omit_referer && e.is_timeout() => {
                tracing::debug!(host = %host, error = %e, "媒体代理带 Referer 超时，改用无 Referer 重试");
                build_media_get(&client, &current, range_header, false)
                    .send()
                    .await
                    .map_err(|e| (StatusCode::BAD_GATEWAY, format!("媒体上游请求失败：{e}")))?
            }
            Ok(r) => r,
            Err(e) => {
                return Err((StatusCode::BAD_GATEWAY, format!("媒体上游请求失败：{e}")));
            }
        };

        if resp.status().is_redirection() {
            if hop == MAX_REDIRECTS {
                return Err((StatusCode::BAD_GATEWAY, "媒体重定向次数过多".to_string()));
            }
            let loc = resp
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| (StatusCode::BAD_GATEWAY, "重定向缺少 Location 头".to_string()))?;
            let next_url = current
                .join(loc)
                .map_err(|_| (StatusCode::BAD_GATEWAY, "重定向 URL 无效".to_string()))?;
            current = validate_media_url(next_url.as_str())
                .map_err(|msg| (StatusCode::FORBIDDEN, msg.to_string()))?;
            continue;
        }
        return Ok(resp);
    }
    Err((StatusCode::BAD_GATEWAY, "媒体重定向异常".to_string()))
}

/// 流式媒体代理（图片原图下载 + 视频 `Range` 分片拖动播放）。
/// 严格校验域名白名单、DNS 公网 IP 固定绑定、禁用重定向与系统代理，并对响应 `Content-Type` 执行白名单+魔数校验与安全头加固。
pub async fn media_stream(Query(q): Query<MediaStreamQuery>, headers: HeaderMap) -> Response {
    let target = match validate_media_url(&q.url) {
        Ok(u) => u,
        Err(msg) => {
            tracing::warn!(url = %q.url, reason = %msg, "媒体代理拒绝不安全 URL");
            return (StatusCode::BAD_REQUEST, msg).into_response();
        }
    };
    let range_str = headers
        .get(header::RANGE)
        .and_then(|r| r.to_str().ok())
        .filter(|s| s.starts_with("bytes="));
    let upstream = match send_pinned_media_get(target, range_str).await {
        Ok(r) => r,
        Err((status, msg)) => {
            tracing::warn!(url = %q.url, status = %status, reason = %msg, "媒体代理请求失败");
            return (status, msg).into_response();
        }
    };
    let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let resp_headers = upstream.headers().clone();
    let raw_ct = resp_headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let base_ct = raw_ct
        .as_deref()
        .and_then(|s| s.split(';').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let needs_sniff =
        base_ct.is_empty() || base_ct == "application/octet-stream" || base_ct == "binary/octet-stream";

    let (safe_ct, body) = if needs_sniff {
        use futures_util::StreamExt;
        let mut stream = upstream.bytes_stream();
        let first_chunk = match stream.next().await {
            Some(Ok(chunk)) => chunk,
            Some(Err(e)) => {
                tracing::warn!(url = %q.url, error = %e, "媒体流首包读取失败");
                return (StatusCode::BAD_GATEWAY, "媒体流读取失败").into_response();
            }
            None => axum::body::Bytes::new(),
        };
        let Some(sniffed) = validate_safe_media_content_type(raw_ct.as_deref(), &first_chunk) else {
            tracing::warn!(url = %q.url, raw_ct = ?raw_ct, "媒体代理拒绝无法识别为安全媒体的 octet-stream");
            return (StatusCode::UNSUPPORTED_MEDIA_TYPE, "不支持的媒体类型").into_response();
        };
        let chained =
            futures_util::stream::once(async move { Ok::<_, reqwest::Error>(first_chunk) })
                .chain(stream);
        (sniffed, Body::from_stream(chained))
    } else {
        let Some(allowed) = validate_safe_media_content_type(raw_ct.as_deref(), &[]) else {
            tracing::warn!(url = %q.url, raw_ct = ?raw_ct, "媒体代理拒绝危险或非白名单 Content-Type");
            return (StatusCode::UNSUPPORTED_MEDIA_TYPE, "不支持的媒体类型").into_response();
        };
        (allowed, Body::from_stream(upstream.bytes_stream()))
    };

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, safe_ct)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        );
    if let Some(cl) = resp_headers.get(header::CONTENT_LENGTH) {
        builder = builder.header(header::CONTENT_LENGTH, cl);
    }
    if let Some(cr) = resp_headers.get(header::CONTENT_RANGE) {
        builder = builder.header(header::CONTENT_RANGE, cr);
    }
    if let Some(ar) = resp_headers.get(header::ACCEPT_RANGES) {
        builder = builder.header(header::ACCEPT_RANGES, ar);
    } else if status == StatusCode::OK {
        builder = builder.header(header::ACCEPT_RANGES, "bytes");
    }
    if let Some(cc) = resp_headers.get(header::CACHE_CONTROL) {
        builder = builder.header(header::CACHE_CONTROL, cc);
    } else if status == StatusCode::OK || status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(header::CACHE_CONTROL, "public, max-age=3600");
    }
    builder
        .body(body)
        .unwrap_or_else(|_| (StatusCode::INTERNAL_SERVER_ERROR, "响应构建失败").into_response())
}

const AVATAR_CACHE_MAX_ENTRIES: usize = 1024;
const AVATAR_CACHE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const AVATAR_MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Default, Deserialize)]
pub struct AvatarQuery {
    pub size: Option<String>,
}

#[derive(Clone)]
struct CachedAvatar {
    bytes: axum::body::Bytes,
    content_type: String,
    expires_at: Instant,
    last_access: Instant,
}

type AvatarInFlightTx = watch::Sender<Option<Result<CachedAvatar, StatusCode>>>;

struct AvatarCache {
    entries: Mutex<HashMap<String, CachedAvatar>>,
    in_flight: Mutex<HashMap<String, AvatarInFlightTx>>,
    prewarm_sem: Arc<Semaphore>,
}

impl AvatarCache {
    fn global() -> &'static Self {
        static CACHE: OnceLock<AvatarCache> = OnceLock::new();
        CACHE.get_or_init(|| AvatarCache {
            entries: Mutex::new(HashMap::new()),
            in_flight: Mutex::new(HashMap::new()),
            prewarm_sem: Arc::new(Semaphore::new(8)),
        })
    }

    fn get_fresh(&self, key: &str) -> Option<CachedAvatar> {
        let now = Instant::now();
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get_mut(key) {
            if entry.expires_at > now {
                entry.last_access = now;
                return Some(entry.clone());
            }
            map.remove(key);
        }
        None
    }

    fn put(&self, key: String, item: CachedAvatar) {
        let now = Instant::now();
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(&key) && map.len() >= AVATAR_CACHE_MAX_ENTRIES {
            map.retain(|_, v| v.expires_at > now);
            while map.len() >= AVATAR_CACHE_MAX_ENTRIES {
                let oldest = map
                    .iter()
                    .min_by_key(|(_, v)| v.last_access)
                    .map(|(k, _)| k.clone());
                match oldest {
                    Some(k) => {
                        map.remove(&k);
                    }
                    None => break,
                }
            }
        }
        map.insert(key, item);
    }
}

fn validate_portrait_id(raw: &str) -> Option<&str> {
    let p = raw.trim();
    if !(4..=128).contains(&p.len()) || p.contains("..") {
        return None;
    }
    if !p
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return None;
    }
    Some(p)
}

async fn fetch_avatar_upstream(url: &str) -> Result<(axum::body::Bytes, String), StatusCode> {
    let parsed = validate_media_url(url).map_err(|msg| {
        tracing::warn!(url = %url, reason = %msg, "头像代理拒绝不安全 URL");
        StatusCode::FORBIDDEN
    })?;
    let resp = send_pinned_media_get(parsed, None).await.map_err(|(st, msg)| {
        tracing::warn!(url = %url, status = %st, reason = %msg, "头像代理上游请求失败");
        StatusCode::BAD_GATEWAY
    })?;
    if !resp.status().is_success() {
        return Err(
            StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY),
        );
    }
    let raw_ct = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let bytes = resp.bytes().await.map_err(|e| {
        tracing::warn!(url = %url, error = %e, "头像代理读取响应体失败");
        StatusCode::BAD_GATEWAY
    })?;
    if bytes.is_empty() || bytes.len() > AVATAR_MAX_BYTES {
        return Err(StatusCode::BAD_GATEWAY);
    }
    let safe_ct = validate_safe_media_content_type(raw_ct.as_deref(), &bytes).ok_or_else(|| {
        tracing::warn!(
            url = %url,
            raw_ct = ?raw_ct,
            "头像代理拒绝不安全的 Content-Type"
        );
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    })?;
    Ok((bytes, safe_ct.to_string()))
}

async fn fetch_avatar_cached(portrait: &str, large: bool) -> Result<CachedAvatar, StatusCode> {
    let cache = AvatarCache::global();
    let key = format!("{}:{portrait}", if large { "lg" } else { "sm" });
    if let Some(hit) = cache.get_fresh(&key) {
        return Ok(hit);
    }

    let waiter = {
        let mut inflight = cache.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = inflight.get(&key) {
            Some(tx.subscribe())
        } else {
            let (tx, _) = watch::channel(None);
            inflight.insert(key.clone(), tx);
            None
        }
    };

    if let Some(mut rx) = waiter {
        loop {
            if let Some(res) = rx.borrow().clone() {
                return res;
            }
            if rx.changed().await.is_err() {
                return Err(StatusCode::BAD_GATEWAY);
            }
        }
    }

    let result = async {
        let fetched = if large {
            fetch_avatar_upstream(&format!(
                "https://himg.bdimg.com/sys/portrait/item/{portrait}"
            ))
            .await
        } else {
            match fetch_avatar_upstream(&format!(
                "https://himg.bdimg.com/sys/portraitn/item/{portrait}"
            ))
            .await
            {
                Ok(ok) => Ok(ok),
                Err(_) => {
                    fetch_avatar_upstream(&format!(
                        "https://himg.bdimg.com/sys/portrait/item/{portrait}"
                    ))
                    .await
                }
            }
        };
        fetched.map(|(bytes, content_type)| {
            let now = Instant::now();
            CachedAvatar {
                bytes,
                content_type,
                expires_at: now + AVATAR_CACHE_TTL,
                last_access: now,
            }
        })
    }
    .await;

    if let Ok(ref avatar) = result {
        cache.put(key.clone(), avatar.clone());
    }
    let tx_opt = {
        let mut inflight = cache.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        inflight.remove(&key)
    };
    if let Some(tx) = tx_opt {
        let _ = tx.send(Some(result.clone()));
    }
    result
}

/// 头像本地缓存代理接口：`GET /api/media/avatar/{portrait}?size=sm|lg`。
/// 内置 LRU+TTL 缓存（1024 条 / 24h）与并发去重，零 SSRF/路径穿越风险。
pub async fn media_avatar(
    Path(portrait): Path<String>,
    Query(q): Query<AvatarQuery>,
) -> Response {
    let Some(clean_id) = validate_portrait_id(&portrait) else {
        return (StatusCode::BAD_REQUEST, "无效的头像标识").into_response();
    };
    let large = q
        .size
        .as_deref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("lg"));
    match fetch_avatar_cached(clean_id, large).await {
        Ok(avatar) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, avatar.content_type)
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox",
            )
            .header(
                header::CACHE_CONTROL,
                "public, max-age=604800, immutable",
            )
            .body(Body::from(avatar.bytes))
            .unwrap_or_else(|_| {
                (StatusCode::INTERNAL_SERVER_ERROR, "响应构建失败").into_response()
            }),
        Err(status) => (status, "头像加载失败").into_response(),
    }
}

/// 后台异步预热最多前 12 个未缓存头像（并发上限 8，零阻塞返回）。
pub(crate) fn prewarm_avatars(portraits: Vec<String>) {
    let cache = AvatarCache::global();
    let targets = collect_uncached_portraits(cache, portraits, 12);
    if targets.is_empty() {
        return;
    }
    let sem = Arc::clone(&cache.prewarm_sem);
    tokio::spawn(async move {
        for portrait in targets {
            let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                break;
            };
            tokio::spawn(async move {
                let _permit = permit;
                let _ = fetch_avatar_cached(&portrait, false).await;
            });
        }
    });
}

/// 并发预热最多前 `max_count` 个未缓存头像（`sm` / `portraitn` 尺寸），
/// 给予最多 `max_wait` 尽力等待，超时后未完成的任务继续在后台完成（不取消）。
pub(crate) async fn prewarm_avatars_bounded(
    portraits: Vec<String>,
    max_count: usize,
    max_wait: Duration,
) {
    let cache = AvatarCache::global();
    let targets = collect_uncached_portraits(cache, portraits, max_count);
    if targets.is_empty() {
        return;
    }
    let sem = Arc::clone(&cache.prewarm_sem);
    let handles: Vec<_> = targets
        .into_iter()
        .map(|portrait| {
            let sem = Arc::clone(&sem);
            tokio::spawn(async move {
                let Ok(_permit) = sem.acquire_owned().await else {
                    return;
                };
                let _ = fetch_avatar_cached(&portrait, false).await;
            })
        })
        .collect();
    // 所有预热任务已并发 spawn；用共享 deadline 等待它们全部完成，
    // 超时后仅退出并丢弃剩余 JoinHandle（Tokio 不会取消已 spawn 的后台任务，未完成头像继续在后台入缓存）。
    let deadline = tokio::time::Instant::now() + max_wait;
    for handle in handles {
        if tokio::time::timeout_at(deadline, handle).await.is_err() {
            break;
        }
    }
}

fn collect_uncached_portraits(
    cache: &AvatarCache,
    portraits: Vec<String>,
    limit: usize,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut targets = Vec::new();
    for raw in portraits {
        let cleaned = tieba_prime_tieba::clean_portrait(&raw);
        let Some(valid) = validate_portrait_id(&cleaned) else {
            continue;
        };
        if !seen.insert(valid.to_string()) {
            continue;
        }
        let key = format!("sm:{valid}");
        if cache.get_fresh(&key).is_some() {
            continue;
        }
        targets.push(valid.to_string());
        if targets.len() >= limit {
            break;
        }
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::{
        is_allowed_ws_origin, is_allowed_ws_origin_for_mode, is_forbidden_outbound_ip,
        validate_media_url, validate_safe_media_content_type,
    };

    #[test]
    fn media_url_allowlist_accepts_tieba_cdns_and_blocks_ssrf() {
        for ok_url in [
            "https://tb-video.bdstatic.com/tieba-smallvideo-transcode-crf/demo.mp4",
            "http://imgsrc.baidu.com/forum/pic/item/abc.jpg",
            "https://tiebapic.baidu.com/forum/w%3D580/sign=abc/123.jpg",
            "https://gss0.bdimg.com/sys/portrait/item/tb.1.abc",
            "https://tieba-cdn.bcebos.com/video/1.mp4",
            "https://img.tiebaimg.com/pic/1.png",
            "https://c.hiphotos.baidu.com/image/pic/item/1.jpg",
        ] {
            assert!(
                validate_media_url(ok_url).is_ok(),
                "expected allowed: {ok_url}"
            );
        }
        for bad_url in [
            "",
            "file:///etc/passwd",
            "ftp://tieba.baidu.com/a.mp4",
            "http://127.0.0.1/secret",
            "http://169.254.169.254/latest/meta-data/",
            "http://localhost:8080/api/health",
            "https://evilbaidu.com/a.mp4",
            "https://baidu.com.evil.com/a.mp4",
            "https://user:pass@tb-video.bdstatic.com/a.mp4",
            "https://example.com/video.mp4",
        ] {
            assert!(
                validate_media_url(bad_url).is_err(),
                "expected rejected: {bad_url}"
            );
        }
    }

    #[test]
    fn r2_07_ws_origin_rejects_prefix_spoofing_and_allows_exact_loopback() {
        assert!(is_allowed_ws_origin("http://localhost:5173"));
        assert!(is_allowed_ws_origin("https://127.0.0.1:8080"));
        assert!(is_allowed_ws_origin("http://[::1]:5173"));
        assert!(is_allowed_ws_origin("app://tieba-prime"));
        assert!(is_allowed_ws_origin(""));

        assert!(!is_allowed_ws_origin("http://localhost.evil.com"));
        assert!(!is_allowed_ws_origin("https://localhost.evil.com:5173"));
        assert!(!is_allowed_ws_origin("http://127.0.0.1.evil.com"));
        assert!(!is_allowed_ws_origin("http://evil.com"));
        // P1-20: 严格拒绝 Origin: null 与 file://
        assert!(!is_allowed_ws_origin_for_mode("null", false));
        assert!(!is_allowed_ws_origin_for_mode("null", true));
        assert!(!is_allowed_ws_origin_for_mode("file:///tmp/x.html", false));
        assert!(!is_allowed_ws_origin_for_mode("file:///tmp/x.html", true));
        // 云端模式拒绝放行任意 localhost 端口，桌面/移动端本地模式允许
        assert!(is_allowed_ws_origin_for_mode("http://localhost:5173", false));
        assert!(!is_allowed_ws_origin_for_mode("http://localhost:5173", true));
        assert!(!is_allowed_ws_origin_for_mode("http://127.0.0.1:8080", true));
        // Tauri 2 Android/Windows WebView 使用 http(s)://tauri.localhost 源
        assert!(is_allowed_ws_origin_for_mode("http://tauri.localhost", false));
        assert!(is_allowed_ws_origin_for_mode("https://tauri.localhost", false));
        assert!(!is_allowed_ws_origin_for_mode("http://tauri.localhost", true));
        assert!(!is_allowed_ws_origin_for_mode("https://tauri.localhost", true));
        assert!(!is_allowed_ws_origin_for_mode("http://tauri.localhost:8080", false));
        assert!(!is_allowed_ws_origin_for_mode("https://tauri.localhost.evil.com", false));
    }

    #[tokio::test]
    async fn ws_origin_policy_allows_tauri_localhost_in_mobile_local_token_mode() {
        let mobile_local = crate::AppState::init(crate::ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            mode: "mobile_local".to_string(),
            local_token: Some("android-local-secret".to_string()),
            database_url: "sqlite::memory:".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();
        assert!(mobile_local.auth.auth_required());
        assert!(!mobile_local.auth.admin_password_enabled());
        assert!(!super::ws_uses_cloud_origin_policy(&mobile_local));
        assert!(is_allowed_ws_origin_for_mode(
            "http://tauri.localhost",
            super::ws_uses_cloud_origin_policy(&mobile_local)
        ));
        assert!(is_allowed_ws_origin_for_mode(
            "https://tauri.localhost",
            super::ws_uses_cloud_origin_policy(&mobile_local)
        ));

        let cloud_admin = crate::AppState::init(crate::ServerConfig {
            host: "0.0.0.0".to_string(),
            port: 0,
            mode: "cloud".to_string(),
            admin_password: Some("strong-cloud-pass".to_string()),
            database_url: "sqlite::memory:".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();
        assert!(super::ws_uses_cloud_origin_policy(&cloud_admin));
        assert!(!is_allowed_ws_origin_for_mode(
            "http://tauri.localhost",
            super::ws_uses_cloud_origin_policy(&cloud_admin)
        ));
    }

    #[test]
    fn media_mime_allowlist_and_outbound_ip_guard() {
        // 严格拒绝危险 HTML/SVG/JS MIME
        assert_eq!(validate_safe_media_content_type(Some("text/html; charset=utf-8"), b"<h1>hi</h1>"), None);
        assert_eq!(validate_safe_media_content_type(Some("image/svg+xml"), b"<svg/>"), None);
        assert_eq!(validate_safe_media_content_type(Some("application/xhtml+xml"), b"<html/>"), None);
        assert_eq!(validate_safe_media_content_type(Some("text/javascript"), b"alert(1)"), None);
        // application/octet-stream 仅在魔数识别为安全媒体时放行
        assert_eq!(validate_safe_media_content_type(Some("application/octet-stream"), b"<script>x</script>"), None);
        assert_eq!(
            validate_safe_media_content_type(
                Some("application/octet-stream"),
                &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
            ),
            Some("image/png")
        );
        assert_eq!(
            validate_safe_media_content_type(Some("image/jpeg; charset=binary"), &[]),
            Some("image/jpeg")
        );
        // SSRF IP 黑名单
        assert!(is_forbidden_outbound_ip("127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("10.0.0.5".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("172.16.0.1".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("192.168.1.1".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("169.254.169.254".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("100.64.0.1".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("::1".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("fc00::1".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("fe80::1".parse().unwrap()));
        assert!(is_forbidden_outbound_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_forbidden_outbound_ip("93.184.216.34".parse().unwrap()));
    }

    #[test]
    fn media_referer_policy_omits_bcebos_and_sets_image_timeout() {
        assert!(super::should_omit_media_referer("tieba-ares.cdn.bcebos.com"));
        assert!(super::should_omit_media_referer("BCEBOS.COM."));
        assert!(!super::should_omit_media_referer("imgsrc.baidu.com"));
        assert!(!super::should_omit_media_referer("fakebcebos.com"));
        assert_eq!(
            super::media_request_timeout(None),
            std::time::Duration::from_secs(12)
        );
        assert_eq!(
            super::media_request_timeout(Some("bytes=0-1023")),
            std::time::Duration::from_secs(60)
        );
    }

    #[tokio::test]
    async fn health_returns_200_when_db_ok_and_503_when_db_closed() {
        use axum::http::StatusCode;
        use axum::response::IntoResponse;

        let state = crate::AppState::init(crate::ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            mode: "desktop_local".to_string(),
            database_url: "sqlite::memory:".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();

        let ok_resp = super::health(axum::extract::State(state.clone()))
            .await
            .into_response();
        assert_eq!(ok_resp.status(), StatusCode::OK);
        let ok_bytes = axum::body::to_bytes(ok_resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let ok_json: serde_json::Value = serde_json::from_slice(&ok_bytes).unwrap();
        assert_eq!(ok_json["ok"], true);
        assert_eq!(ok_json["data"]["status"], "ok");
        assert_eq!(ok_json["data"]["db_kind"], "sqlite");

        // Closing the DB pool must cause /api/health to report 503 instead of silently returning 200.
        state.store.close().await;
        let err_resp = super::health(axum::extract::State(state))
            .await
            .into_response();
        assert_eq!(err_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let err_bytes = axum::body::to_bytes(err_resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let err_json: serde_json::Value = serde_json::from_slice(&err_bytes).unwrap();
        assert_eq!(err_json["ok"], false);
        assert_eq!(err_json["error"], "database unavailable");
        assert_eq!(err_json["code"], "db_unavailable");
    }
}
