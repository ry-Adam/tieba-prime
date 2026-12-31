//! 账号消息：未读汇总、「回复我的」与「@我的」（只读，且不向 AI 助手开放）

use axum::{
    extract::{Query, State},
    http::StatusCode,
};
use chrono::Utc;
use serde::Deserialize;
use tieba_prime_domain::{
    AccountHealth, MessageUnreadSummary, PrivateMessageContactsResponse,
    PrivateMessageHistoryResponse, TiebaMessagePage,
};
use tieba_prime_tieba::TiebaError;

use crate::db::AccountWithSecrets;
use crate::routes::{ApiError, ApiResult, ensure_strict_auth, ok_json};
use crate::state::AppState;

const MAX_MESSAGE_PAGE: u32 = 100;

#[derive(Debug, Default, Deserialize)]
pub struct MessagesQuery {
    pub account_id: Option<String>,
    pub page: Option<u32>,
    pub force_refresh: Option<bool>,
    #[serde(default)]
    pub refresh: Option<String>,
    #[serde(default)]
    pub force: Option<String>,
}

impl MessagesQuery {
    fn page(&self) -> Result<u32, ApiError> {
        match self.page.unwrap_or(1) {
            p @ 1..=MAX_MESSAGE_PAGE => Ok(p),
            _ => Err(ApiError::bad_request(format!(
                "页码需在 1 至 {MAX_MESSAGE_PAGE} 之间"
            ))),
        }
    }

    fn bypass_cache(&self) -> bool {
        self.force_refresh == Some(true)
            || is_truthy_flag(self.refresh.as_deref())
            || is_truthy_flag(self.force.as_deref())
    }
}

fn is_truthy_flag(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "true" | "yes")
    )
}

/// 严格按指定账号读取，绝不改用其他账号；未指定时用默认账号，一个账号都没有则返回 `None`
async fn message_account(
    state: &AppState,
    account_id: Option<&str>,
) -> Result<Option<AccountWithSecrets>, ApiError> {
    match account_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => {
            ensure_strict_auth(state)?;
            state
                .store
                .get_account_with_secrets(id)
                .await?
                .map(Some)
                .ok_or_else(|| {
                    ApiError::with_code(
                        StatusCode::NOT_FOUND,
                        "account_not_found",
                        "未找到该账号，请重新选择",
                    )
                })
        }
        None => {
            let account = state.resolve_account(None, false).await?;
            if account.is_some() {
                ensure_strict_auth(state)?;
            }
            Ok(account)
        }
    }
}

/// 贴吧侧错误转成可区分的响应。登录失效不用 401，避免被界面当成「需要重新登录本应用」。
async fn message_error(state: &AppState, account: &AccountWithSecrets, err: TiebaError) -> ApiError {
    if let TiebaError::CoolingDown { retry_after_secs } = &err {
        return ApiError {
            retry_after_secs: Some((*retry_after_secs).max(1)),
            ..ApiError::with_code(
                StatusCode::TOO_MANY_REQUESTS,
                "cooling_down",
                "贴吧暂时限制了消息读取，请稍后再试",
            )
        };
    }
    if err.is_auth_expired() {
        let mut latest = account.account.clone();
        latest.health = AccountHealth::Expired;
        latest.updated_at = Utc::now();
        if let Err(e) = state
            .store
            .upsert_account(&latest, &account.bduss, account.stoken.as_deref())
            .await
        {
            tracing::warn!("标记账号登录失效失败：{e}");
        }
        return ApiError::with_code(
            StatusCode::CONFLICT,
            "auth_expired",
            "该账号的登录已失效，请重新登录后查看消息",
        );
    }
    state.record_read_error(&account.account.id, &err);
    if err.is_rate_limited_or_risk() {
        return ApiError::with_code(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "贴吧要求稍后再试或完成安全验证，已暂停自动读取消息",
        );
    }
    tracing::warn!(account_id = %account.account.id, "读取消息失败：{err}");
    ApiError::bad_gateway("暂时读取不到消息，请稍后重试")
}

pub async fn message_summary(
    State(state): State<AppState>,
    Query(q): Query<MessagesQuery>,
) -> ApiResult<MessageUnreadSummary> {
    let Some(acc) = message_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(MessageUnreadSummary::from_counts(0, 0, 0, 0, None));
    };
    match state
        .tieba
        .get_message_unread(&acc.bduss, q.force_refresh.unwrap_or(false))
        .await
    {
        Ok(summary) => ok_json(summary),
        Err(err) => Err(message_error(&state, &acc, err).await),
    }
}

pub async fn message_replies(
    State(state): State<AppState>,
    Query(q): Query<MessagesQuery>,
) -> ApiResult<TiebaMessagePage> {
    message_page(state, q, true).await
}

pub async fn message_mentions(
    State(state): State<AppState>,
    Query(q): Query<MessagesQuery>,
) -> ApiResult<TiebaMessagePage> {
    message_page(state, q, false).await
}

async fn message_page(
    state: AppState,
    q: MessagesQuery,
    replies: bool,
) -> ApiResult<TiebaMessagePage> {
    let page = q.page()?;
    let Some(acc) = message_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(TiebaMessagePage {
            fetched_at: Utc::now().timestamp(),
            ..TiebaMessagePage::empty(page)
        });
    };
    let refresh = q.bypass_cache();
    let result = if replies {
        state.tieba.get_reply_me(&acc.bduss, page, refresh).await
    } else {
        state.tieba.get_at_me(&acc.bduss, page, refresh).await
    };
    match result {
        Ok(upstream) => {
            let kind = if replies { "replyme" } else { "atme" };
            let merged = match state
                .store
                .preserve_message_page(&acc.account.id, kind, page, upstream.clone())
                .await
            {
                Ok(page) => page,
                Err(err) => {
                    tracing::warn!("消息防删留存合并失败（{kind}）：{err}");
                    upstream
                }
            };
            ok_json(merged)
        }
        Err(err) => Err(message_error(&state, &acc, err).await),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct PrivateContactsQuery {
    pub account_id: Option<String>,
    pub offset: Option<u32>,
    #[serde(default)]
    pub refresh: Option<String>,
    #[serde(default)]
    pub force: Option<String>,
}

impl PrivateContactsQuery {
    fn bypass_cache(&self) -> bool {
        is_truthy_flag(self.refresh.as_deref()) || is_truthy_flag(self.force.as_deref())
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct PrivateMessagesQuery {
    pub account_id: Option<String>,
    pub cursor: Option<i64>,
    pub last_msg_id: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PrivateReadBody {
    pub account_id: Option<String>,
}

pub async fn private_contacts(
    State(state): State<AppState>,
    Query(q): Query<PrivateContactsQuery>,
) -> ApiResult<PrivateMessageContactsResponse> {
    let Some(acc) = message_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(PrivateMessageContactsResponse::default());
    };
    let offset = q.offset.unwrap_or(0);
    let cache_key = format!("{}:{offset}", acc.account.id);
    if !q.bypass_cache()
        && let Some(cached) = state.private_contacts_cache.get(&cache_key)
    {
        return ok_json(cached);
    }
    match state
        .tieba
        .get_private_contacts(&acc.bduss, acc.stoken.as_deref(), offset)
        .await
    {
        Ok(res) => {
            state.private_contacts_cache.put(cache_key, res.clone());
            ok_json(res)
        }
        Err(err) => Err(message_error(&state, &acc, err).await),
    }
}

pub async fn private_messages(
    State(state): State<AppState>,
    axum::extract::Path(chat_uid): axum::extract::Path<i64>,
    Query(q): Query<PrivateMessagesQuery>,
) -> ApiResult<PrivateMessageHistoryResponse> {
    let Some(acc) = message_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(PrivateMessageHistoryResponse {
            chat_uid,
            ..Default::default()
        });
    };
    let cursor = match q.cursor {
        Some(c) if c > 0 => c,
        _ => q.last_msg_id.filter(|&v| v > 0).map(|v| v + 1).unwrap_or(0),
    };
    let self_uid = acc.account.user_id;
    match state
        .tieba
        .get_private_messages(&acc.bduss, acc.stoken.as_deref(), self_uid, chat_uid, cursor)
        .await
    {
        Ok(res) => ok_json(res),
        Err(err) => Err(message_error(&state, &acc, err).await),
    }
}

pub async fn mark_private_read(
    State(state): State<AppState>,
    axum::extract::Path(chat_uid): axum::extract::Path<i64>,
    body: Option<axum::Json<PrivateReadBody>>,
) -> ApiResult<serde_json::Value> {
    let account_id = body.and_then(|b| b.0.account_id);
    let Some(acc) = message_account(&state, account_id.as_deref()).await? else {
        return ok_json(serde_json::json!({ "ok": true }));
    };
    let self_uid = acc.account.user_id;
    let _ = state
        .tieba
        .mark_private_read(&acc.bduss, acc.stoken.as_deref(), self_uid, chat_uid)
        .await;
    state.private_contacts_cache.invalidate_account(&acc.account.id);
    ok_json(serde_json::json!({ "ok": true }))
}
