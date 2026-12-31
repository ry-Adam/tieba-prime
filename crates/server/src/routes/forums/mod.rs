use axum::http::StatusCode;
use tieba_prime_tieba::TiebaError;

use crate::routes::ApiError;

mod forum_crud;
mod posts_reply;
mod threads;
mod users;

pub use forum_crud::{
    BindForumRequest, PatchForumRequest, SearchForumsQuery, bind_forum, delete_forum, list_forums,
    patch_forum, search_forums, set_forum_follow, verify_forum_mod,
};
pub use posts_reply::{
    CommentsQuery, PostsQuery, agree_thread, list_comments, list_posts, reply_thread,
};
#[cfg(test)]
pub(crate) use posts_reply::reverse_target_page;
pub use threads::{ForumThreadsResponse, ThreadsQuery, create_thread, list_threads};
pub use users::{
    ResolveUserQuery, UpsertNoteRequest, UserCardQuery, UserSearchQuery, get_user_card,
    get_user_dossier, probe_user_forums, resolve_user, search_users, upsert_user_note,
};

pub(super) fn map_tieba_read_error(prefix: &str, err: TiebaError) -> ApiError {
    let msg = format_tieba_error_message(prefix, &err);
    if err.is_not_found() {
        ApiError::not_found(msg)
    } else if err.is_auth_expired() {
        ApiError::with_code(StatusCode::CONFLICT, "auth_expired", msg)
    } else if err.is_muted_or_forbidden() {
        ApiError::forbidden(msg)
    } else if err.is_rate_limited_or_risk() || matches!(err, TiebaError::CoolingDown { .. }) {
        ApiError::with_code(StatusCode::TOO_MANY_REQUESTS, "rate_limited", msg)
    } else {
        ApiError::internal(msg)
    }
}

fn format_tieba_error_message(prefix: &str, err: &TiebaError) -> String {
    let raw = err.to_string();
    let trimmed_prefix = prefix.trim();
    if trimmed_prefix.is_empty() || raw.starts_with(trimmed_prefix) {
        raw
    } else {
        format!("{trimmed_prefix}：{raw}")
    }
}

fn is_fid_placeholder(fname: &str) -> bool {
    let trimmed = fname.trim();
    trimmed
        .strip_prefix("fid_")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

pub(super) fn hot_owner(bduss: &str) -> String {
    if bduss.is_empty() {
        return "guest".to_string();
    }
    hex::encode(&crate::auth::hash_secret(bduss)[..8])
}

pub(super) fn map_tieba_write_error(prefix: &str, err: TiebaError) -> ApiError {
    let msg = format_tieba_error_message(prefix, &err);
    if matches!(err, TiebaError::Guard(_)) {
        ApiError::forbidden(err.to_string())
    } else if err.is_auth_expired() {
        ApiError::with_code(StatusCode::CONFLICT, "auth_expired", msg)
    } else if matches!(err, TiebaError::Invalid(_)) {
        ApiError::bad_request(err.to_string())
    } else if err.is_muted_or_forbidden() {
        ApiError::forbidden(msg)
    } else if err.is_rate_limited_or_risk() || matches!(err, TiebaError::CoolingDown { .. }) {
        ApiError::with_code(StatusCode::TOO_MANY_REQUESTS, "rate_limited", msg)
    } else {
        ApiError::bad_gateway(msg)
    }
}

#[cfg(test)]
mod tests;
