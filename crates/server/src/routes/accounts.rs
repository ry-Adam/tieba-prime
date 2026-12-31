use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use tieba_prime_domain::{Account, AccountHealth, AccountRole, QrLoginSession, QrLoginStatus};
use uuid::Uuid;

use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

pub async fn list_accounts(State(state): State<AppState>) -> ApiResult<Vec<Account>> {
    let accounts = state.store.list_accounts().await?;
    ok_json(accounts)
}

#[derive(Deserialize)]
pub struct CreateAccountRequest {
    pub label: Option<String>,
    pub role: Option<AccountRole>,
    pub bduss: String,
    pub stoken: Option<String>,
    pub is_default: Option<bool>,
}

impl std::fmt::Debug for CreateAccountRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateAccountRequest")
            .field("label", &self.label)
            .field("role", &self.role)
            .field("bduss", &"[REDACTED]")
            .field("stoken", &self.stoken.as_ref().map(|_| "[REDACTED]"))
            .field("is_default", &self.is_default)
            .finish()
    }
}

fn sanitize_credential(raw: &str, prefix: &str) -> String {
    let cleaned = raw.trim().replace(['\r', '\n'], "");
    let trimmed = cleaned.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            trimmed
                .strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or(trimmed);
    let prefix_eq = format!("{prefix}=");
    let without_prefix = unquoted
        .get(..prefix_eq.len())
        .filter(|head| head.eq_ignore_ascii_case(&prefix_eq))
        .and_then(|_| unquoted.get(prefix_eq.len()..))
        .unwrap_or(unquoted);
    let final_trimmed = without_prefix.trim();
    if final_trimmed.eq_ignore_ascii_case("deleted") {
        String::new()
    } else {
        final_trimmed.to_string()
    }
}

pub async fn create_account(
    State(state): State<AppState>,
    Json(req): Json<CreateAccountRequest>,
) -> ApiResult<Account> {
    let bduss_clean = sanitize_credential(&req.bduss, "BDUSS");
    let bduss = bduss_clean.as_str();
    if bduss.is_empty() {
        return Err(ApiError::bad_request("请填写有效的登录凭据"));
    }
    let stoken_clean = req
        .stoken
        .as_deref()
        .map(|s| sanitize_credential(s, "STOKEN"))
        .filter(|s| !s.is_empty());
    let stoken = stoken_clean.as_deref();
    let me = state
        .tieba
        .get_self_info(bduss, stoken)
        .await
        .map_err(|e| ApiError::bad_request(format!("账号校验失败：{e}")))?;
    let existing = state.store.list_accounts().await?;
    let now = Utc::now();
    let acc = Account {
        id: Uuid::new_v4().to_string(),
        label: req
            .label
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| me.nick_name.clone()),
        role: req.role.unwrap_or(AccountRole::Moderator),
        portrait: me.portrait,
        user_id: me.user_id,
        tieba_uid: me.tieba_uid,
        user_name: me.user_name,
        nick_name: me.nick_name,
        avatar_url: me.avatar_url,
        is_svip: me.is_svip,
        max_block_days: me.max_block_days,
        has_stoken: stoken.is_some(),
        health: AccountHealth::Active,
        is_default: req.is_default.unwrap_or(existing.is_empty()),
        created_at: now,
        updated_at: now,
    };
    state.store.upsert_account(&acc, bduss, stoken).await?;
    state.invalidate_moderation_reminders_async().await;
    state
        .record_audit("user", "create_account", &acc.nick_name, true, "账号已绑定")
        .await;
    state.sync_account_forums_after_login(&acc.id).await;
    ok_json(acc)
}

#[derive(Debug, Deserialize)]
pub struct PatchAccountRequest {
    pub label: Option<String>,
    pub role: Option<AccountRole>,
    pub is_default: Option<bool>,
}

pub async fn patch_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<PatchAccountRequest>,
) -> ApiResult<Account> {
    let mut found = state
        .store
        .get_account_with_secrets(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该账号"))?;
    if let Some(label) = req.label.filter(|s| !s.trim().is_empty()) {
        found.account.label = label;
    }
    if let Some(role) = req.role {
        found.account.role = role;
    }
    if let Some(is_default) = req.is_default {
        found.account.is_default = is_default;
    }
    found.account.updated_at = Utc::now();
    state
        .store
        .upsert_account(&found.account, &found.bduss, found.stoken.as_deref())
        .await?;
    state.ws.publish(tieba_prime_domain::WsEvent::AccountUpdated {
        account_id: found.account.id.clone(),
        is_svip: found.account.is_svip,
        max_block_days: found.account.max_block_days,
    });
    state.user_card_cache.clear();
    state.invalidate_moderation_reminders_async().await;
    ok_json(found.account)
}

pub async fn delete_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let deleted = state.store.delete_account(&id).await?;
    state.invalidate_moderation_reminders_async().await;
    state.tieba.clear_read_cache();
    state.user_card_cache.clear();
    state.user_dossier_cache.clear();
    state.official_notices_cache.clear();
    state.user_search_cache.clear();
    state.private_contacts_cache.invalidate_account(&id);
    state.locate_pid_cache.clear().await;
    state.batch_plans.invalidate_account(&id);
    crate::routes::ops::invalidate_bawu_stats_account(&id);
    ok_json(json!({ "deleted": deleted }))
}

pub async fn check_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Account> {
    let mut found = state
        .store
        .get_account_with_secrets(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该账号"))?;
    match state
        .tieba
        .get_self_info(&found.bduss, found.stoken.as_deref())
        .await
    {
        Ok(me) => {
            found.account.nick_name = me.nick_name;
            found.account.user_name = me.user_name;
            found.account.avatar_url = me.avatar_url;
            found.account.is_svip = me.is_svip;
            found.account.max_block_days = me.max_block_days;
            found.account.health = AccountHealth::Active;
        }
        Err(err) if err.is_auth_expired() => {
            found.account.health = AccountHealth::Expired;
        }
        // 断网或接口繁忙不代表登录失效，保留原状态
        Err(err) => {
            tracing::warn!(account_id = %id, "检查账号状态失败：{err}");
            return Err(ApiError::bad_gateway("暂时无法检查账号状态，请稍后重试"));
        }
    }
    found.account.updated_at = Utc::now();
    state
        .store
        .upsert_account(&found.account, &found.bduss, found.stoken.as_deref())
        .await?;
    state.ws.publish(tieba_prime_domain::WsEvent::AccountUpdated {
        account_id: found.account.id.clone(),
        is_svip: found.account.is_svip,
        max_block_days: found.account.max_block_days,
    });
    state.user_card_cache.clear();
    state.invalidate_moderation_reminders_async().await;
    ok_json(found.account)
}

#[derive(Debug, Default, Deserialize)]
pub struct SyncForumsQuery {
    #[serde(default)]
    pub wait: bool,
}

/// 重新导入该账号关注的贴吧（默认立即返回 202 并在后台同步、通过 WS 推送进度；传 `?wait=true` 可同步等待报告）
pub async fn sync_forums(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<SyncForumsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    if state.store.get_account_with_secrets(&id).await?.is_none() {
        return Err(ApiError::not_found("未找到该账号"));
    }
    if q.wait {
        let report = state.sync_account_forums(&id).await?;
        state.invalidate_moderation_reminders_async().await;
        return Ok((
            StatusCode::OK,
            Json(crate::routes::ApiEnvelope {
                ok: true,
                data: serde_json::to_value(report).unwrap_or(Value::Null),
            }),
        ));
    }
    state.spawn_sync_account_forums(&id).await;
    let forums = state.store.list_forums().await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(crate::routes::ApiEnvelope {
            ok: true,
            data: serde_json::to_value(forums).unwrap_or(Value::Array(Vec::new())),
        }),
    ))
}

pub async fn qr_start(State(state): State<AppState>) -> ApiResult<QrLoginSession> {
    let res = state
        .tieba
        .qr_login_start()
        .await
        .map_err(|e| ApiError::internal(format!("发起扫码登录失败：{e}")))?;
    ok_json(res)
}

#[derive(Debug, Deserialize)]
pub struct QrPollQuery {
    pub sign: String,
    pub label: Option<String>,
}

pub async fn qr_poll(
    State(state): State<AppState>,
    Query(q): Query<QrPollQuery>,
) -> ApiResult<Value> {
    let res = state
        .tieba
        .qr_login_poll(&q.sign)
        .await
        .map_err(|e| ApiError::internal(format!("查询扫码状态失败：{e}")))?;
    if res.session.status == QrLoginStatus::Confirmed
        && let Some(creds) = res.credentials.as_ref()
    {
        let bduss = sanitize_credential(&creds.bduss, "BDUSS");
        let stoken = creds
            .stoken
            .as_deref()
            .map(|s| sanitize_credential(s, "STOKEN"))
            .filter(|s| !s.is_empty());
        if !bduss.is_empty()
            && let Ok(me) = state.tieba.get_self_info(&bduss, stoken.as_deref()).await
        {
            let existing = state.store.list_accounts().await?;
            let now = Utc::now();
            let acc = Account {
                id: Uuid::new_v4().to_string(),
                label: q.label.unwrap_or_else(|| me.nick_name.clone()),
                role: AccountRole::Moderator,
                portrait: me.portrait,
                user_id: me.user_id,
                tieba_uid: me.tieba_uid,
                user_name: me.user_name,
                nick_name: me.nick_name,
                avatar_url: me.avatar_url,
                is_svip: me.is_svip,
                max_block_days: me.max_block_days,
                has_stoken: stoken.is_some(),
                health: AccountHealth::Active,
                is_default: existing.is_empty(),
                created_at: now,
                updated_at: now,
            };
            state
                .store
                .upsert_account(&acc, &bduss, stoken.as_deref())
                .await?;
            state.invalidate_moderation_reminders_async().await;
            state.sync_account_forums_after_login(&acc.id).await;
            let mut session = res.session;
            session.account = Some(acc);
            return ok_json(json!(session));
        }
    }
    ok_json(json!(res.session))
}

#[derive(Deserialize)]
pub struct FromBrowserRequest {
    pub label: Option<String>,
    pub role: Option<AccountRole>,
    pub bduss: String,
    pub stoken: Option<String>,
}

impl std::fmt::Debug for FromBrowserRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FromBrowserRequest")
            .field("label", &self.label)
            .field("role", &self.role)
            .field("bduss", &"[REDACTED]")
            .field("stoken", &self.stoken.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

pub async fn from_browser(
    State(state): State<AppState>,
    Json(req): Json<FromBrowserRequest>,
) -> ApiResult<Account> {
    create_account(
        State(state),
        Json(CreateAccountRequest {
            label: req.label.or_else(|| Some("内嵌网页同步账号".to_string())),
            // CR-10: 保留前端指定的账号角色，仅在未提供时默认按普通阅读号导入
            role: Some(req.role.unwrap_or(AccountRole::Reader)),
            bduss: req.bduss,
            stoken: req.stoken,
            is_default: None,
        }),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::sanitize_credential;

    #[test]
    fn sanitize_credential_strips_prefix_quotes_and_whitespace() {
        assert_eq!(sanitize_credential("  abc123  \n", "BDUSS"), "abc123");
        assert_eq!(sanitize_credential("\"abc123\"", "BDUSS"), "abc123");
        assert_eq!(sanitize_credential("'abc123'", "STOKEN"), "abc123");
        assert_eq!(sanitize_credential("BDUSS=abc123", "BDUSS"), "abc123");
        assert_eq!(sanitize_credential("bduss=  abc123  ", "BDUSS"), "abc123");
        assert_eq!(
            sanitize_credential("\"STOKEN=xyz789\r\n\"", "STOKEN"),
            "xyz789"
        );
        assert_eq!(sanitize_credential("deleted", "STOKEN"), "");
        assert_eq!(sanitize_credential("   ", "BDUSS"), "");
    }

    #[test]
    fn sanitize_credential_handles_utf8_without_panic() {
        assert_eq!(sanitize_credential("a中文吧", "BDUSS"), "a中文吧");
        assert_eq!(sanitize_credential("\"中\"", "BDUSS"), "中");
        assert_eq!(sanitize_credential("BDUSS=中文凭据", "BDUSS"), "中文凭据");
        assert_eq!(sanitize_credential("STOKEN=测试值", "STOKEN"), "测试值");
        assert_eq!(sanitize_credential("a", "STOKEN"), "a");
    }
}
