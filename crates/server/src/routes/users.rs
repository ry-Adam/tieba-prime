//! 用户关系原生路由：
//! - 关注列表：`GET /api/users/{portrait}/follows?page=1&account_id=...`
//! - 粉丝列表：`GET /api/users/{portrait}/fans?page=1&account_id=...`
//! - 关注/取关用户：`POST /api/users/{portrait}/follow`

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use tieba_prime_domain::UserSearchItem;
use tieba_prime_tieba::Page;

use super::forums::{map_tieba_read_error, map_tieba_write_error};
use super::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct UserRelationQuery {
    pub page: Option<u32>,
    pub account_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct FollowUserRequest {
    pub follow: bool,
    #[serde(default)]
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FollowUserResponse {
    pub followed: bool,
}

async fn resolve_user_id(state: &AppState, query: &str, bduss: &str) -> Result<i64, ApiError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("用户标识不能为空"));
    }
    if let Ok(uid) = trimmed.parse::<i64>()
        && uid > 0
    {
        return Ok(uid);
    }
    let card = state
        .tieba
        .resolve_user(trimmed, bduss)
        .await
        .map_err(|e| map_tieba_read_error("查找用户失败", e))?;
    if card.user_id <= 0 {
        return Err(ApiError::not_found("未找到该用户"));
    }
    Ok(card.user_id)
}

fn clean_portrait(raw: &str) -> String {
    raw.trim()
        .split('?')
        .next()
        .unwrap_or_default()
        .trim()
        .to_string()
}

async fn resolve_user_portrait(
    state: &AppState,
    query: &str,
    bduss: &str,
) -> Result<(String, Option<i64>), ApiError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("用户标识不能为空"));
    }
    let cleaned = clean_portrait(trimmed);
    if cleaned.starts_with("tb.1.") || cleaned.starts_with("tb.") {
        return Ok((cleaned, None));
    }
    let card = state
        .tieba
        .resolve_user(trimmed, bduss)
        .await
        .map_err(|e| map_tieba_read_error("查找用户失败", e))?;
    let portrait = clean_portrait(&card.portrait);
    if portrait.is_empty() {
        return Err(ApiError::not_found("未找到该用户的头像标识"));
    }
    Ok((portrait, (card.user_id > 0).then_some(card.user_id)))
}

/// 结合当前登录账号的关注列表，补充用户关系项上的 `is_followed` 标记。
pub(crate) async fn enrich_followed_status(
    state: &AppState,
    account: Option<&crate::db::AccountWithSecrets>,
    items: &mut [UserSearchItem],
) {
    if items.is_empty() {
        return;
    }
    let Some(acc) = account else {
        return;
    };
    if acc.bduss.trim().is_empty() {
        return;
    }
    let self_uid = if acc.account.user_id > 0 {
        acc.account.user_id
    } else if !acc.account.portrait.is_empty() {
        state
            .tieba
            .resolve_user(&acc.account.portrait, &acc.bduss)
            .await
            .map(|c| c.user_id)
            .unwrap_or(0)
    } else {
        0
    };
    if self_uid <= 0 {
        return;
    }
    if let Ok(my_follows) = state
        .tieba
        .get_user_follows(self_uid, 1, Some(&acc.bduss))
        .await
    {
        let followed_portraits: std::collections::HashSet<&str> = my_follows
            .items
            .iter()
            .map(|u| u.portrait.as_str())
            .filter(|p| !p.is_empty())
            .collect();
        let followed_uids: std::collections::HashSet<i64> = my_follows
            .items
            .iter()
            .map(|u| u.user_id)
            .filter(|id| *id > 0)
            .collect();
        for item in items.iter_mut() {
            if !item.is_followed
                && ((!item.portrait.is_empty()
                    && followed_portraits.contains(item.portrait.as_str()))
                    || (item.user_id > 0 && followed_uids.contains(&item.user_id)))
            {
                item.is_followed = true;
            }
        }
    }
}

/// `GET /api/users/{portrait}/follows?page=1&account_id=...`
pub async fn get_user_follows(
    State(state): State<AppState>,
    Path(query): Path<String>,
    Query(q): Query<UserRelationQuery>,
) -> ApiResult<Page<UserSearchItem>> {
    let (acc_id, bduss, _) = state
        .auth_tuple_or_guest(q.account_id.as_deref())
        .await?;
    let bduss_opt = (!bduss.trim().is_empty()).then_some(bduss.as_str());
    let user_id = resolve_user_id(&state, &query, &bduss).await?;
    let page = q.page.unwrap_or(1).max(1);
    let mut res = state
        .tieba
        .get_user_follows(user_id, page, bduss_opt)
        .await
        .map_err(|e| map_tieba_read_error("加载关注列表失败", e))?;
    let acc = if let Some(ref id) = acc_id {
        state
            .store
            .get_account_with_secrets(id)
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    if acc.as_ref().is_some_and(|a| a.account.user_id == user_id) {
        for item in &mut res.items {
            item.is_followed = true;
        }
    } else {
        enrich_followed_status(&state, acc.as_ref(), &mut res.items).await;
    }
    ok_json(res)
}

/// `GET /api/users/{portrait}/fans?page=1&account_id=...`
pub async fn get_user_fans(
    State(state): State<AppState>,
    Path(query): Path<String>,
    Query(q): Query<UserRelationQuery>,
) -> ApiResult<Page<UserSearchItem>> {
    let (acc_id, bduss, _) = state
        .auth_tuple_or_guest(q.account_id.as_deref())
        .await?;
    let bduss_opt = (!bduss.trim().is_empty()).then_some(bduss.as_str());
    let user_id = resolve_user_id(&state, &query, &bduss).await?;
    let page = q.page.unwrap_or(1).max(1);
    let mut res = state
        .tieba
        .get_user_fans(user_id, page, bduss_opt)
        .await
        .map_err(|e| map_tieba_read_error("加载粉丝列表失败", e))?;
    let acc = if let Some(ref id) = acc_id {
        state
            .store
            .get_account_with_secrets(id)
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    enrich_followed_status(&state, acc.as_ref(), &mut res.items).await;
    ok_json(res)
}

/// `POST /api/users/{portrait}/follow`
pub async fn follow_user(
    State(state): State<AppState>,
    Path(query): Path<String>,
    Json(req): Json<FollowUserRequest>,
) -> ApiResult<FollowUserResponse> {
    let (_, bduss, _) = state
        .auth_tuple_or_guest(req.account_id.as_deref())
        .await?;
    if bduss.trim().is_empty() {
        return Err(ApiError::with_code(
            StatusCode::BAD_REQUEST,
            "not_logged_in",
            "请先登录账号后再执行关注操作",
        ));
    }
    let (portrait, uid) = resolve_user_portrait(&state, &query, &bduss).await?;
    state
        .tieba
        .follow_user(&bduss, &portrait, req.follow)
        .await
        .map_err(|e| {
            let action = if req.follow { "关注用户失败" } else { "取消关注失败" };
            map_tieba_write_error(action, e)
        })?;
    state.user_card_cache.invalidate_user(&portrait, uid);
    state.user_dossier_cache.invalidate_user(&portrait);
    state.user_search_cache.clear();
    let action = if req.follow {
        "follow_user"
    } else {
        "unfollow_user"
    };
    let detail = if req.follow {
        "已关注用户"
    } else {
        "已取消关注用户"
    };
    state
        .record_audit("local", action, &portrait, true, detail)
        .await;
    ok_json(FollowUserResponse {
        followed: req.follow,
    })
}
