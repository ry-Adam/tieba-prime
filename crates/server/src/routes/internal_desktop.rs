//! 桌面壳主进程专属的单向凭据预注入接口（严禁暴露给渲染进程或跨域网页）

use std::fmt;
use std::net::SocketAddr;

use axum::{
    Json,
    extract::{ConnectInfo, Extension, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use tieba_prime_domain::AccountHealth;

use crate::auth::{constant_time_eq, hash_secret};
use crate::state::AppState;

const BRIDGE_SECRET_HEADER: &str = "x-tieba-desktop-bridge-secret";

#[derive(Deserialize)]
pub struct DesktopAccountCookiesRequest {
    pub account_id: String,
}

#[derive(Serialize)]
struct DesktopAccountCookiesData {
    skipped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bduss: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stoken: Option<String>,
}

// 防御性脱敏：即使意外触发 Debug 输出也绝不泄露 BDUSS/STOKEN
impl fmt::Debug for DesktopAccountCookiesData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DesktopAccountCookiesData")
            .field("skipped", &self.skipped)
            .field("reason", &self.reason)
            .field("account_id", &self.account_id)
            .field("bduss", &self.bduss.as_ref().map(|_| "<redacted>"))
            .field("stoken", &self.stoken.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

fn attach_no_store_headers(resp: &mut Response) {
    let headers = resp.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
}

fn err_response(status: StatusCode, code: &'static str, msg: &'static str) -> Response {
    let mut resp = (
        status,
        Json(json!({
            "ok": false,
            "error": msg,
            "code": code,
        })),
    )
        .into_response();
    attach_no_store_headers(&mut resp);
    resp
}

fn is_desktop_local_mode(mode: &str) -> bool {
    matches!(mode.trim().to_ascii_lowercase().as_str(), "desktop" | "desktop_local")
}

/// 桌面端主进程单向拉取指定账号凭据，供其直接写入独立账号空间。
///
/// 安全门禁（全部 fail-closed）：
/// 1. 未配置 `>= 32` 字符的启动密钥，或非桌面本地模式 -> `404`
/// 2. 携带 `Origin` / `Referer` / `Sec-Fetch-Site` 任一浏览器头 -> `403`
/// 3. 连接对端缺失或非 loopback -> `403`
/// 4. 缺少或错误 `X-Tieba-Desktop-Bridge-Secret`（SHA-256 恒定时间比对）-> `403`
/// 5. 演示回放模式 -> `200 { skipped: true, reason: "fixture_mode" }`
/// 6. 账号不存在 -> `404`；存在 -> `200` + `no-store` 安全响应头
pub async fn desktop_account_cookies(
    State(state): State<AppState>,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    raw_body: axum::body::Bytes,
) -> Response {
    // Gate 1: 启动密钥与运行模式校验
    let Some(expected_hash) = state.desktop_bridge_secret_hash else {
        return err_response(StatusCode::NOT_FOUND, "not_found", "接口未启用");
    };
    if !is_desktop_local_mode(&state.config.mode) {
        return err_response(StatusCode::NOT_FOUND, "not_found", "接口未启用");
    }

    // Gate 2: 拒绝任何带有浏览器来源标记的请求
    if headers.contains_key(header::ORIGIN)
        || headers.contains_key(header::REFERER)
        || headers.contains_key("sec-fetch-site")
    {
        return err_response(StatusCode::FORBIDDEN, "forbidden", "拒绝来自浏览器的请求");
    }

    // Gate 3: 强制校验连接来源为本机回环地址
    let Some(Extension(ConnectInfo(peer))) = connect_info else {
        return err_response(StatusCode::FORBIDDEN, "forbidden", "无法确认本机连接来源");
    };
    if !peer.ip().is_loopback() {
        return err_response(StatusCode::FORBIDDEN, "forbidden", "仅允许本机回环访问");
    }

    // Gate 4: 专用桥接密钥恒定时间校验（不复用前端可见的 local_token，且统一拒绝文案防枚举）
    let provided = headers
        .get(BRIDGE_SECRET_HEADER)
        .and_then(|v| v.to_str().ok());
    let Some(provided) = provided else {
        return err_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "desktop bridge secret invalid",
        );
    };
    let provided_hash = hash_secret(provided);
    if !constant_time_eq(&provided_hash, &expected_hash) {
        return err_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "desktop bridge secret invalid",
        );
    }

    // Gate 5: 演示回放模式跳过注入，避免写入假凭据
    if state.config.fixture_mode {
        let mut resp = (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "data": DesktopAccountCookiesData {
                    skipped: true,
                    reason: Some("fixture_mode"),
                    account_id: None,
                    bduss: None,
                    stoken: None,
                }
            })),
        )
            .into_response();
        attach_no_store_headers(&mut resp);
        return resp;
    }

    // Gate 6: 所有安全闸门通过后再反序列化 JSON，并按 id / user_id / portrait 查找账号
    let req: DesktopAccountCookiesRequest = match serde_json::from_slice(&raw_body) {
        Ok(r) => r,
        Err(_) => {
            return err_response(StatusCode::BAD_REQUEST, "bad_request", "请求体格式无效");
        }
    };
    let target = req.account_id.trim();
    if target.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "bad_request", "账号标识不能为空");
    }
    let accounts = match state.store.list_accounts_with_secrets().await {
        Ok(list) => list,
        Err(_) => {
            return err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "读取账号信息失败",
            );
        }
    };
    let matched = accounts.into_iter().find(|a| {
        a.account.id == target
            || (a.account.user_id > 0 && a.account.user_id.to_string() == target)
            || (!a.account.portrait.is_empty() && a.account.portrait == target)
    });
    let Some(acc) = matched else {
        return err_response(StatusCode::NOT_FOUND, "not_found", "未找到对应账号");
    };

    if acc.account.health == AccountHealth::Expired {
        let mut resp = (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "data": {
                    "skipped": true,
                    "reason": "account_expired"
                }
            })),
        )
            .into_response();
        attach_no_store_headers(&mut resp);
        return resp;
    }

    let mut resp = (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "data": DesktopAccountCookiesData {
                skipped: false,
                reason: None,
                account_id: Some(acc.account.id),
                bduss: Some(acc.bduss),
                stoken: acc.stoken,
            }
        })),
    )
        .into_response();
    attach_no_store_headers(&mut resp);
    resp
}
