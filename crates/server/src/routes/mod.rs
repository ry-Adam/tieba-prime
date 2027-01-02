//! 统一 REST + WebSocket 路由表与 `{ ok, data } / { ok, error, code }` 响应信封

use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
};
use serde::Serialize;
use serde_json::json;
use tieba_prime_tieba::{ReadLane, with_read_lane};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};

use crate::auth::require_auth;
use crate::embed::static_handler;
use crate::state::AppState;

pub mod accounts;
pub mod assistant;
pub mod assistant_rp;
pub mod forums;
pub mod internal_desktop;
pub mod knowledge;
pub mod links;
pub mod moderation;
pub mod notifications;
pub mod ops;
pub mod automation;
pub mod analysis;
pub mod rules;
pub mod system;
pub mod tieba;
pub mod users;

#[derive(Serialize)]
pub struct ApiEnvelope<T: Serialize> {
    pub ok: bool,
    pub data: T,
}

pub type ApiResult<T> = std::result::Result<Json<ApiEnvelope<T>>, ApiError>;

pub fn ok_json<T: Serialize>(data: T) -> ApiResult<T> {
    Ok(Json(ApiEnvelope { ok: true, data }))
}

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
    /// 需要等待后重试时的秒数，同时写入 `Retry-After` 响应头
    pub retry_after_secs: Option<u64>,
}

impl ApiError {
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "bad_request".to_string(),
            message: msg.into(),
            retry_after_secs: None,
        }
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found".to_string(),
            message: msg.into(),
            retry_after_secs: None,
        }
    }

    pub fn conflict(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code: "conflict".to_string(),
            message: msg.into(),
            retry_after_secs: None,
        }
    }

    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized".to_string(),
            message: msg.into(),
            retry_after_secs: None,
        }
    }

    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "forbidden".to_string(),
            message: msg.into(),
            retry_after_secs: None,
        }
    }

    pub fn with_code(status: StatusCode, code: &str, msg: impl Into<String>) -> Self {
        Self {
            status,
            code: code.to_string(),
            message: msg.into(),
            retry_after_secs: None,
        }
    }

    pub fn payload_too_large(msg: impl Into<String>) -> Self {
        Self::with_code(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large", msg)
    }

    pub fn too_many_requests(msg: impl Into<String>, retry_after_secs: u64) -> Self {
        Self {
            retry_after_secs: Some(retry_after_secs.max(1)),
            ..Self::with_code(StatusCode::TOO_MANY_REQUESTS, "too_many_requests", msg)
        }
    }

    pub fn bad_gateway(msg: impl Into<String>) -> Self {
        Self::with_code(StatusCode::BAD_GATEWAY, "upstream_error", msg)
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error".to_string(),
            message: msg.into(),
            retry_after_secs: None,
        }
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(err: anyhow::Error) -> Self {
        let msg = err.to_string();
        if msg.contains("测试围栏")
            || msg.contains("安全围栏")
            || msg.contains("白名单")
            || msg.contains("禁止")
        {
            Self::forbidden(msg)
        } else if msg.contains("未找到") {
            Self::not_found(msg)
        } else {
            Self::internal(msg)
        }
    }
}

/// 会产生模型费用或读取账号消息的接口：
/// - `auth_required() == true` 时由 `require_auth` 中间件严格校验凭证，这里放行已通过认证的请求
/// - 合法本机回环免密模式（Lite / 桌面单机且非云端模式）或离线演示模式允许放行
/// - 云端或非回环监听却未配置任何访问凭证时一律拒绝（401）
pub(crate) fn ensure_strict_auth(state: &AppState) -> Result<(), ApiError> {
    let is_cloud = crate::cli::is_strict_remote_mode(&state.config.mode);
    let is_loopback_no_auth =
        !state.auth.auth_required() && !is_cloud && crate::cli::is_loopback_host(&state.config.host);
    if state.auth.auth_required() || is_loopback_no_auth || state.config.fixture_mode {
        Ok(())
    } else {
        Err(ApiError::unauthorized("请先设置访问口令或令牌，再使用此功能"))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut body = json!({
            "ok": false,
            "error": self.message,
            "code": self.code,
        });
        if let Some(secs) = self.retry_after_secs {
            body["retry_after_secs"] = json!(secs);
        }
        let mut resp = (self.status, Json(body)).into_response();
        if let Some(secs) = self.retry_after_secs {
            resp.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        resp
    }
}

fn is_valid_port(raw: &str) -> bool {
    !raw.is_empty()
        && !raw.starts_with('0')
        && raw.bytes().all(|b| b.is_ascii_digit())
        && raw.parse::<u16>().is_ok_and(|p| p >= 1)
}

fn is_allowed_local_origin(origin: &HeaderValue) -> bool {
    let Ok(raw) = origin.to_str() else {
        return false;
    };
    let lower = raw.trim().to_ascii_lowercase();
    if lower == "tauri://localhost"
        || lower == "https://tauri.localhost"
        || lower == "http://tauri.localhost"
    {
        return true;
    }
    let Some(rest) = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
    else {
        return false;
    };
    // 禁止路径、userinfo 或查询串混入 origin 校验
    if rest.contains('/') || rest.contains('@') || rest.contains('?') || rest.contains('#') {
        return false;
    }
    if let Some(after) = rest.strip_prefix("[::1]") {
        return after.is_empty() || after.strip_prefix(':').is_some_and(is_valid_port);
    }
    let (host, port) = rest
        .split_once(':')
        .map(|(h, p)| (h, Some(p)))
        .unwrap_or((rest, None));
    if !matches!(host, "127.0.0.1" | "localhost") {
        return false;
    }
    match port {
        None => true,
        Some(p) => is_valid_port(p),
    }
}

/// 所有由界面主动发起的请求统一走交互读通道；其中的后台环节会自行切回后台通道。
async fn interactive_read_lane(
    req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    with_read_lane(ReadLane::Interactive, next.run(req)).await
}

/// 角色卡 / 预设 / 世界书导入请求体上限（8 MiB 文件经 Base64 或 JSON 转义后）
const RP_IMPORT_BODY_LIMIT: usize = 16 * 1024 * 1024;
/// 语音转写请求体上限（15 MiB 音频经 Base64 编码和 JSON 封装后约 20 MiB+）
const TRANSCRIBE_BODY_LIMIT: usize = 24 * 1024 * 1024;

pub fn build_router(state: AppState) -> Router {
    let is_cloud = crate::cli::is_strict_remote_mode(&state.config.mode);
    let cors = if is_cloud {
        let mut allowed_origins = Vec::new();
        if let Ok(raw) = std::env::var("TIEBA_PRIME_ALLOWED_ORIGINS") {
            for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if let Ok(hv) = item.parse::<axum::http::HeaderValue>() {
                    allowed_origins.push(hv);
                }
            }
        }
        let x_has_more = axum::http::header::HeaderName::from_static("x-has-more");
        if allowed_origins.is_empty() {
            CorsLayer::new()
                .allow_methods(Any)
                .allow_headers(Any)
                .expose_headers([x_has_more])
        } else {
            CorsLayer::new()
                .allow_origin(allowed_origins)
                .allow_methods(Any)
                .allow_headers(Any)
                .expose_headers([x_has_more])
        }
    } else {
        CorsLayer::new()
            .allow_origin(AllowOrigin::predicate(|origin, _| {
                is_allowed_local_origin(origin)
            }))
            .allow_methods(Any)
            .allow_headers(Any)
            .allow_private_network(true)
            .expose_headers([axum::http::header::HeaderName::from_static("x-has-more")])
    };

    let api = Router::new()
        // 系统与鉴权
        .route("/api/health", get(system::health))
        .route("/api/system/cache-stats", get(system::cache_stats))
        .route("/api/system/update/check", get(system::check_update))
        .route(
            "/api/system/update/prefs",
            get(system::get_update_prefs).put(system::put_update_prefs),
        )
        .route("/api/auth/login", post(system::login))
        .route("/api/auth/logout", post(system::logout))
        .route("/api/auth/ws-ticket", post(system::ws_ticket))
        .route(
            "/api/patrol/state",
            get(system::get_patrol_state).post(system::set_patrol_state),
        )
        .route(
            "/api/system/patrol-state",
            get(system::get_patrol_state).post(system::set_patrol_state),
        )
        .route("/api/patrol/pause", post(system::pause_patrol))
        .route("/api/patrol/resume", post(system::resume_patrol))
        .route("/api/patrol/status", get(rules::patrol_status))
        .route(
            "/api/patrol/circuit-breaker/{fid}/reset",
            post(rules::reset_patrol_circuit_breaker),
        )
        .route("/api/ws", get(system::ws_upgrade))
        // 账号
        .route(
            "/api/accounts",
            get(accounts::list_accounts).post(accounts::create_account),
        )
        .route(
            "/api/accounts/{id}",
            patch(accounts::patch_account).delete(accounts::delete_account),
        )
        .route("/api/accounts/{id}/check", post(accounts::check_account))
        .route(
            "/api/accounts/{id}/sync-forums",
            post(accounts::sync_forums),
        )
        .route("/api/accounts/qr/start", post(accounts::qr_start))
        .route("/api/accounts/qr/poll", get(accounts::qr_poll))
        .route("/api/accounts/from-browser", post(accounts::from_browser))
        // 贴吧与极简浏览
        .route(
            "/api/forums",
            get(forums::list_forums).post(forums::bind_forum),
        )
        .route("/api/forums/bind", post(forums::bind_forum))
        .route(
            "/api/forums/{fid}",
            patch(forums::patch_forum).delete(forums::delete_forum),
        )
        .route("/api/forums/{fid}/verify-mod", post(forums::verify_forum_mod))
        .route("/api/forums/{fid}/follow", post(forums::set_forum_follow))
        .route(
            "/api/forums/{fid}/threads",
            get(forums::list_threads).post(forums::create_thread),
        )
        .route("/api/threads/{tid}", get(forums::list_posts))
        .route("/api/threads/{tid}/posts", get(forums::list_posts))
        .route("/api/threads/{tid}/agree", post(forums::agree_thread))
        .route("/api/threads/{tid}/reply", post(forums::reply_thread))
        .route(
            "/api/threads/{tid}/posts/{pid}/comments",
            get(forums::list_comments),
        )
        // 消息：回复我的 / @我的 / 原生历史私信
        .route("/api/messages/summary", get(tieba::message_summary))
        .route("/api/messages/replies", get(tieba::message_replies))
        .route("/api/messages/mentions", get(tieba::message_mentions))
        .route(
            "/api/messages/private/contacts",
            get(tieba::private_contacts),
        )
        .route(
            "/api/messages/private/{chat_uid}",
            get(tieba::private_messages),
        )
        .route(
            "/api/messages/private/{chat_uid}/read",
            post(tieba::mark_private_read),
        )
        // 用户搜索、资料卡与多源足迹档案
        .route("/api/users/search", get(forums::search_users))
        .route("/api/users/resolve", get(forums::resolve_user))
        .route("/api/users/{portrait}/card", get(forums::get_user_card))
        .route(
            "/api/users/{portrait}/mod-status",
            get(analysis::get_user_mod_status),
        )
        .route("/api/users/{portrait}/posts", get(analysis::get_user_posts))
        .route(
            "/api/users/{portrait}/dossier",
            get(forums::get_user_dossier),
        )
        .route(
            "/api/users/{portrait}/probe-forums",
            post(forums::probe_user_forums),
        )
        .route("/api/users/{portrait}/note", put(forums::upsert_user_note))
        .route(
            "/api/users/{portrait}/follows",
            get(users::get_user_follows),
        )
        .route("/api/users/{portrait}/fans", get(users::get_user_fans))
        .route("/api/users/{portrait}/follow", post(users::follow_user))
        // 吧务治理
        .route("/api/moderation/block", post(moderation::block))
        .route("/api/moderation/unblock", post(moderation::unblock))
        .route("/api/moderation/delete", post(moderation::delete_content))
        .route("/api/moderation/recover", post(moderation::recover_content))
        .route("/api/forums/{fid}/blocks", get(moderation::list_blocks))
        .route("/api/forums/{fid}/appeals", get(moderation::list_appeals))
        .route(
            "/api/forums/{fid}/appeals/handle",
            post(moderation::handle_appeals),
        )
        .route(
            "/api/forums/{fid}/bawu-logs",
            get(moderation::list_bawu_logs),
        )
        .route(
            "/api/forums/{fid}/keyword-results",
            get(moderation::list_keyword_results),
        )
        .route(
            "/api/forums/{fid}/keyword-config",
            get(moderation::get_keyword_config),
        )
        .route(
            "/api/forums/{fid}/keyword-results/commit",
            post(moderation::commit_keyword_results),
        )
        // 批量封禁与循环封禁
        .route(
            "/api/batch-jobs",
            get(moderation::list_batch_jobs).post(moderation::create_batch_job),
        )
        .route("/api/batch-jobs/parse", post(moderation::parse_batch_targets))
        .route(
            "/api/batch-jobs/{id}/retry-failed",
            post(moderation::retry_batch_failed),
        )
        .route(
            "/api/batch-jobs/{id}/cancel",
            post(moderation::cancel_batch_job),
        )
        .route(
            "/api/system/retention/run",
            post(system::run_retention_now),
        )
        .route(
            "/api/privacy/users/{portrait}",
            delete(system::erase_user_privacy_data),
        )
        .route(
            "/api/loop-bans",
            get(moderation::list_loop_bans).post(moderation::create_loop_ban),
        )
        .route(
            "/api/loop-bans/{id}",
            patch(moderation::patch_loop_ban).delete(moderation::delete_loop_ban),
        )
        .route(
            "/api/loop-bans/{id}/run-now",
            post(moderation::run_loop_ban_now),
        )
        // 策略方案、词库、清洗器、试跑、巡检与待审箱
        .route(
            "/api/rules/presets",
            get(rules::list_presets).post(rules::upsert_preset),
        )
        .route(
            "/api/rules/presets/{id}",
            put(rules::update_preset).delete(rules::delete_preset),
        )
        .route(
            "/api/rules/lore",
            get(rules::list_lore).post(rules::upsert_lore),
        )
        .route(
            "/api/rules/lore/{id}",
            put(rules::update_lore).delete(rules::delete_lore),
        )
        // 分层黑话词库包与一句话教 AI 起草
        .route("/api/knowledge/packs", get(knowledge::list_knowledge_packs))
        .route(
            "/api/knowledge/packs/{pack_id}/toggle",
            put(knowledge::toggle_knowledge_pack),
        )
        .route(
            "/api/knowledge/packs/{pack_id}/reset",
            post(knowledge::reset_knowledge_pack),
        )
        .route("/api/knowledge/teach", post(knowledge::teach_knowledge))
        .route(
            "/api/knowledge/sync/status",
            get(knowledge::get_knowledge_sync_status),
        )
        .route(
            "/api/knowledge/sync/config",
            put(knowledge::put_knowledge_sync_config),
        )
        .route(
            "/api/knowledge/sync/now",
            post(knowledge::post_knowledge_sync_now),
        )
        .route(
            "/api/knowledge/sync/reset",
            post(knowledge::post_knowledge_sync_reset),
        )
        .route(
            "/api/rules/cleaners",
            get(rules::list_cleaners).post(rules::upsert_cleaner),
        )
        .route(
            "/api/rules/cleaners/{id}",
            put(rules::update_cleaner).delete(rules::delete_cleaner),
        )
        .route("/api/rules/export", get(rules::export_rules))
        .route("/api/rules/import", post(rules::import_rules))
        .route("/api/rules/test", post(rules::test_rule))
        .route("/api/rules/templates", get(rules::list_templates))
        .route(
            "/api/rules/inspect-item",
            post(rules::inspect_item).layer(DefaultBodyLimit::max(256 * 1024)),
        )
        .route(
            "/api/rules/replay-forum",
            post(rules::replay_forum).layer(DefaultBodyLimit::max(512 * 1024)),
        )
        .route("/api/patrol/trigger/{fid}", post(rules::trigger_patrol))
        .route("/api/patrol/run/{fid}", post(rules::trigger_patrol))
        .route("/api/reviews", get(rules::list_reviews))
        .route("/api/reviews/{id}/decide", post(rules::decide_review))
        // 模型服务商、路由、全局 AI 助手与审计日志
        .route(
            "/api/models/catalog",
            get(assistant::get_catalog),
        )
        .route(
            "/api/models/catalog/refresh",
            post(assistant::refresh_catalog),
        )
        .route(
            "/api/models/providers",
            get(assistant::list_providers).post(assistant::upsert_provider),
        )
        .route(
            "/api/models/providers/{id}",
            put(assistant::update_provider).delete(assistant::delete_provider),
        )
        .route(
            "/api/models/providers/{id}/test",
            post(assistant::test_provider),
        )
        .route(
            "/api/models/routing",
            get(assistant::get_routing).put(assistant::put_routing),
        )
        .route(
            "/api/assistant/config",
            get(assistant::get_config).put(assistant::put_config),
        )
        .route(
            "/api/assistant/sessions",
            get(assistant::list_sessions),
        )
        .route(
            "/api/assistant/sessions/{session_id}",
            patch(assistant::rename_session).delete(assistant::delete_session),
        )
        .route(
            "/api/assistant/sessions/{session_id}/messages",
            get(assistant::list_session_messages),
        )
        .route(
            "/api/assistant/memories",
            get(assistant::list_memories).post(assistant::create_memory),
        )
        .route(
            "/api/assistant/memories/{id}",
            patch(assistant::update_memory).delete(assistant::delete_memory),
        )
        .route(
            "/api/assistant/profile",
            get(assistant::get_profile).put(assistant::put_profile),
        )
        .route(
            "/api/assistant/profile/rebuild",
            post(assistant::rebuild_profile),
        )
        .route(
            "/api/providers/discover-models",
            post(assistant::discover_models),
        )
        .route("/api/assistant/chat", post(assistant::chat))
        .route("/api/assistant/chat/stream", post(assistant::chat_stream))
        .route(
            "/api/assistant/transcribe",
            post(assistant::transcribe_audio)
                .layer(DefaultBodyLimit::max(TRANSCRIBE_BODY_LIMIT)),
        )
        .route("/api/assistant/draft-reply", post(automation::draft_reply))
        .route(
            "/api/assistant/confirm/{token}",
            post(assistant::confirm_action),
        )
        // Wave 2 RP: 统一 SillyTavern 兼容角色卡 / 用户人设 / 预设 / 世界书包 / 会话 RP / 消息编辑与 Swipe
        .route("/api/assistant/rp/overview", get(assistant_rp::get_overview))
        .route(
            "/api/assistant/rp/characters",
            get(assistant_rp::list_characters).post(assistant_rp::create_character),
        )
        .route(
            "/api/assistant/rp/characters/import",
            post(assistant_rp::import_character).layer(DefaultBodyLimit::max(RP_IMPORT_BODY_LIMIT)),
        )
        .route(
            "/api/assistant/rp/characters/{id}",
            put(assistant_rp::update_character).delete(assistant_rp::delete_character),
        )
        .route(
            "/api/assistant/rp/characters/{id}/export",
            get(assistant_rp::export_character),
        )
        .route(
            "/api/assistant/rp/personas",
            get(assistant_rp::list_personas).post(assistant_rp::create_persona),
        )
        .route(
            "/api/assistant/rp/personas/{id}",
            put(assistant_rp::update_persona).delete(assistant_rp::delete_persona),
        )
        .route(
            "/api/assistant/rp/presets",
            get(assistant_rp::list_presets).post(assistant_rp::create_preset),
        )
        .route(
            "/api/assistant/rp/presets/import",
            post(assistant_rp::import_preset).layer(DefaultBodyLimit::max(RP_IMPORT_BODY_LIMIT)),
        )
        .route(
            "/api/assistant/rp/presets/{id}",
            put(assistant_rp::update_preset).delete(assistant_rp::delete_preset),
        )
        .route(
            "/api/assistant/rp/presets/{id}/export",
            get(assistant_rp::export_preset),
        )
        .route(
            "/api/assistant/rp/lore-packs",
            get(assistant_rp::list_lore_packs).post(assistant_rp::create_lore_pack),
        )
        .route(
            "/api/assistant/rp/lore-packs/import",
            post(assistant_rp::import_lore_pack).layer(DefaultBodyLimit::max(RP_IMPORT_BODY_LIMIT)),
        )
        .route(
            "/api/assistant/rp/lore-packs/{pack_id}",
            put(assistant_rp::update_lore_pack).delete(assistant_rp::delete_lore_pack),
        )
        .route(
            "/api/assistant/rp/lore-packs/{pack_id}/export",
            get(assistant_rp::export_lore_pack),
        )
        .route(
            "/api/assistant/sessions/{session_id}/rp",
            get(assistant_rp::get_session_rp).put(assistant_rp::put_session_rp),
        )
        .route(
            "/api/assistant/sessions/{session_id}/prompt-preview",
            post(assistant_rp::prompt_preview),
        )
        .route(
            "/api/assistant/sessions/{session_id}/greeting",
            post(assistant_rp::insert_greeting),
        )
        .route(
            "/api/assistant/sessions/{session_id}/messages/{message_id}",
            axum::routing::patch(assistant_rp::patch_message)
                .delete(assistant_rp::delete_message),
        )
        .route(
            "/api/assistant/sessions/{session_id}/messages/{message_id}/regenerate",
            post(assistant_rp::regenerate_message),
        )
        .route("/api/audit-logs", get(assistant::list_audit_logs))
        // 多渠道通知
        .route(
            "/api/notifications/channels",
            get(notifications::list_channels).post(notifications::upsert_channel),
        )
        .route(
            "/api/notifications/channels/{id}",
            put(notifications::update_channel).delete(notifications::delete_channel),
        )
        .route(
            "/api/notifications/channels/{id}/test",
            post(notifications::test_channel),
        )
        .route(
            "/api/notifications/routes",
            get(notifications::list_routes).post(notifications::upsert_route),
        )
        .route(
            "/api/notifications/routes/{id}",
            put(notifications::update_route).delete(notifications::delete_route),
        )
        .route(
            "/api/notifications/deliveries",
            get(notifications::list_deliveries),
        )
        // Round 7: 签到引擎
        .route("/api/sign/status", get(ops::get_sign_status))
        .route("/api/sign/forum", post(ops::sign_single_forum))
        .route("/api/sign/all", post(ops::sign_all))
        .route(
            "/api/sign/config/{account_id}",
            get(ops::get_sign_config).put(ops::update_sign_config),
        )
        .route("/api/sign/logs", get(ops::list_sign_logs))
        .route("/api/sign/catch-up", post(ops::sign_catch_up))
        // Round 7: 大吧主与吧务闭环
        .route(
            "/api/forums/{fid}/threads/{tid}/good",
            post(ops::set_thread_good),
        )
        .route(
            "/api/forums/{fid}/threads/{tid}/top",
            post(ops::set_thread_top),
        )
        .route("/api/forums/{fid}/recycle-bin", get(ops::get_recycle_bin))
        .route(
            "/api/forums/{fid}/recycle-bin/recover",
            post(ops::recover_recycle_bin),
        )
        .route(
            "/api/forums/{fid}/purge-user/preview",
            post(ops::preview_purge_user),
        )
        .route(
            "/api/forums/{fid}/purge-user/execute",
            post(ops::execute_purge_user),
        )
        .route(
            "/api/forums/{fid}/blacklist",
            get(ops::get_forum_blacklist)
                .post(ops::add_forum_blacklist)
                .delete(ops::remove_forum_blacklist),
        )
        .route(
            "/api/blacklist/sync/preview",
            post(ops::preview_blacklist_sync),
        )
        .route(
            "/api/blacklist/sync/execute",
            post(ops::execute_blacklist_sync),
        )
        .route("/api/forums/{fid}/bawu-stats", get(ops::get_bawu_stats))
        .route(
            "/api/forums/{fid}/bawu-stats/export",
            get(ops::export_bawu_stats),
        )
        // Round 7: 整帖导出、搜帖、收藏夹、足迹、1 键屏蔽
        .route("/api/threads/{tid}/export", post(ops::export_thread))
        .route("/api/search/threads", get(ops::search_threads))
        .route(
            "/api/bookmarks",
            get(ops::list_bookmarks).post(ops::upsert_bookmark),
        )
        .route(
            "/api/bookmarks/{tid}",
            axum::routing::patch(ops::update_bookmark).delete(ops::delete_bookmark),
        )
        .route(
            "/api/history",
            get(ops::list_history).delete(ops::clear_history),
        )
        .route("/api/browse/quick-mute", post(ops::quick_mute_browse))
        // Round 7: 账号自主清理
        .route(
            "/api/accounts/{id}/unfollow/preview",
            post(ops::preview_unfollow),
        )
        .route(
            "/api/accounts/{id}/unfollow/execute",
            post(ops::execute_unfollow),
        )
        // Round 8: 合规定时维护（6 条）
        .route(
            "/api/thread-bumps",
            get(automation::list_thread_bumps).post(automation::create_thread_bump),
        )
        .route(
            "/api/thread-bumps/{id}",
            patch(automation::patch_thread_bump).delete(automation::delete_thread_bump),
        )
        .route(
            "/api/thread-bumps/{id}/run-now",
            post(automation::run_thread_bump_now),
        )
        .route(
            "/api/thread-bumps/{id}/logs",
            get(automation::list_thread_bump_logs),
        )
        // Round 8: 离线看帖回读 + 增量同步 + FTS5 全文检索 + 整帖图片 ZIP + 清理管理
        .route(
            "/api/archives/threads",
            get(automation::list_archived_threads).delete(automation::clear_archived_threads),
        )
        .route(
            "/api/archives/threads/{tid}",
            get(automation::get_offline_thread).delete(automation::delete_archived_thread),
        )
        .route(
            "/api/archives/threads/{tid}/sync",
            post(automation::sync_thread_archive),
        )
        .route("/api/archives/search", get(automation::search_local_archives))
        .route(
            "/api/threads/{tid}/export-images",
            post(automation::export_thread_images_zip),
        )
        .route(
            "/api/accounts/{id}/self-posts/scan",
            post(ops::scan_self_posts),
        )
        .route(
            "/api/accounts/{id}/self-posts/delete",
            post(ops::delete_self_posts),
        )
        .route(
            "/api/moderation/reminders",
            get(moderation::get_reminders),
        )
        .route(
            "/api/notifications/deliveries/{id}/retry",
            post(notifications::retry_delivery),
        )
        // Round 9：签到全量清单、三层历史智能分析、原生搜帖、点赞提醒、官方收藏、发私信
        .route("/api/sign/forums", get(analysis::get_sign_forums))
        .route(
            "/api/analysis/profiles",
            get(analysis::list_analysis_profiles),
        )
        .route(
            "/api/analysis/profiles/{fid}",
            get(analysis::get_analysis_profile)
                .put(analysis::put_analysis_profile)
                .delete(analysis::delete_analysis_profile),
        )
        .route(
            "/api/analysis/profiles/{fid}/draft",
            post(analysis::draft_analysis_profile),
        )
        .route(
            "/api/analysis/users/{portrait}/quick",
            post(analysis::quick_analyze_user),
        )
        .route(
            "/api/analysis/users/{portrait}/deep",
            post(analysis::deep_analyze_user),
        )
        .route("/api/search/forums", get(forums::search_forums))
        .route("/api/links/resolve", post(links::resolve_link))
        .route("/api/search/posts", get(analysis::search_posts))
        .route("/api/feed/personalized", get(analysis::get_personalized_feed))
        .route("/api/hot-topics", get(analysis::get_hot_topics))
        .route("/api/hot-topics/detail", get(analysis::get_hot_topic_detail))
        .route("/api/me/profile", get(analysis::get_me_profile))
        .route("/api/messages/agrees", get(analysis::get_agree_messages))
        .route("/api/me/bookmarks", get(analysis::get_official_bookmarks))
        .route(
            "/api/messages/private/send",
            post(analysis::send_private_message),
        )
        .route("/api/messages/official", get(analysis::get_official_notices))
        .route(
            "/api/messages/official/read",
            post(analysis::mark_official_notices_read),
        )
        .route("/api/messages/fans", get(analysis::get_fan_messages))
        .layer(middleware::from_fn(interactive_read_lane))
        .layer(middleware::from_fn_with_state(state.clone(), require_auth));

    // 桌面主进程专属内部接口：独立 Router，绝不挂载 CorsLayer，浏览器无法跨域调用
    let internal_desktop = Router::new().route(
        "/api/internal/desktop/account-cookies",
        post(internal_desktop::desktop_account_cookies),
    );

    let public_media = Router::new()
        .route("/api/media/stream", get(system::media_stream))
        .route("/api/media/avatar/{portrait}", get(system::media_avatar))
        .layer(cors.clone());

    Router::new()
        .merge(public_media)
        .merge(internal_desktop)
        .merge(api.layer(cors))
        .fallback(static_handler)
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(origin: &str) -> bool {
        let hv = HeaderValue::from_str(origin).expect("valid header value");
        is_allowed_local_origin(&hv)
    }

    #[test]
    fn allows_tauri_and_valid_loopback_origins() {
        for origin in [
            "tauri://localhost",
            "https://tauri.localhost",
            "http://tauri.localhost",
            "HTTP://TAURI.LOCALHOST",
            "http://127.0.0.1",
            "https://127.0.0.1",
            "http://127.0.0.1:1",
            "http://127.0.0.1:8080",
            "http://127.0.0.1:65535",
            "http://localhost",
            "https://localhost:3000",
            "http://[::1]",
            "http://[::1]:18765",
        ] {
            assert!(allowed(origin), "expected origin to be allowed: {origin}");
        }
    }

    #[test]
    fn rejects_invalid_ports_and_external_origins() {
        for origin in [
            "http://127.0.0.1:0",
            "http://127.0.0.1:00",
            "http://127.0.0.1:08080",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:999999",
            "http://127.0.0.1:",
            "http://127.0.0.1:abc",
            "http://localhost:0",
            "http://localhost:65536",
            "http://[::1]:0",
            "http://[::1]:65536",
            "http://tauri.localhost:8080",
            "http://tauri.localhost/path",
            "https://tauri.localhost.evil.com",
            "https://evil.com",
            "http://127.0.0.1.evil.com:8080",
            "http://user@127.0.0.1:8080",
            "http://127.0.0.1:8080/api",
            "http://127.0.0.1:8080?x=1",
            "http://127.0.0.1:8080#hash",
            "ftp://127.0.0.1:21",
            "null",
            "",
        ] {
            assert!(!allowed(origin), "expected origin to be rejected: {origin}");
        }
    }

    #[tokio::test]
    async fn ensure_strict_auth_allows_loopback_lite_and_rejects_cloud_no_auth() {
        let make = |host: &str, mode: &str, fixture_mode: bool| {
            let host = host.to_string();
            let mode = mode.to_string();
            async move {
                AppState::init(crate::ServerConfig {
                    host,
                    port: 0,
                    mode,
                    fixture_mode,
                    database_url: "sqlite::memory:".to_string(),
                    ..Default::default()
                })
                .await
                .unwrap()
            }
        };
        let lite = make("127.0.0.1", "local", false).await;
        assert!(ensure_strict_auth(&lite).is_ok());

        let cloud_no_auth = make("0.0.0.0", "cloud", false).await;
        assert!(ensure_strict_auth(&cloud_no_auth).is_err());

        let non_loopback_no_auth = make("0.0.0.0", "local", false).await;
        assert!(ensure_strict_auth(&non_loopback_no_auth).is_err());

        let cloud_fixture = make("0.0.0.0", "cloud", true).await;
        assert!(ensure_strict_auth(&cloud_fixture).is_ok());
    }

    #[tokio::test]
    async fn local_cors_allows_tauri_localhost_with_private_network_header() {
        use axum::body::Body;
        use axum::http::{Method, Request, StatusCode};
        use tower::ServiceExt;

        let state = AppState::init(crate::ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            mode: "mobile_local".to_string(),
            local_token: Some("tok-pna-test".to_string()),
            database_url: "sqlite::memory:".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();
        let app = build_router(state);
        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/health")
            .header("origin", "http://tauri.localhost")
            .header("access-control-request-method", "GET")
            .header("access-control-request-headers", "authorization")
            .header("access-control-request-private-network", "true")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("http://tauri.localhost")
        );
        assert_eq!(
            res.headers()
                .get("access-control-allow-private-network")
                .and_then(|v| v.to_str().ok()),
            Some("true")
        );
    }
}
