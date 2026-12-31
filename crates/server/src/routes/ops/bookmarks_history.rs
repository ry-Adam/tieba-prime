use std::collections::{HashMap, HashSet};
use std::time::Duration;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use base64::Engine as _;
use chrono::Utc;
use serde::Deserialize;
use tieba_prime_domain::*;
use tieba_prime_engine::{detect_tieba_image_mime, fetch_safe_tieba_image_bytes};
use tieba_prime_tieba::with_background_read_lane;
use uuid::Uuid;

use crate::ops::render_thread_export;
use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

use super::{MAX_EXPORT_PAGES, MAX_INLINE_IMAGE_BYTES, MAX_INLINE_TOTAL_BASE64_BYTES};

async fn fetch_inline_image_data_url(url_str: &str) -> Result<String, &'static str> {
    use tieba_prime_engine::QrDecodeError;

    let data = fetch_safe_tieba_image_bytes(
        url_str,
        MAX_INLINE_IMAGE_BYTES,
        Duration::from_secs(8),
    )
    .await
    .map_err(|err| match err {
        QrDecodeError::DisallowedHost => "图片地址不在允许范围内",
        QrDecodeError::BlockedAddress => "禁止访问内网或本地地址",
        QrDecodeError::TooLarge => "单张图片超过 8 MiB 上限，已保留原链接",
        QrDecodeError::Timeout => "拉取图片超时，已保留原链接",
        _ => "拉取图片失败",
    })?;
    let mime = detect_tieba_image_mime(&data).ok_or("不支持内联该图片格式，已保留原链接")?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&data);
    Ok(format!("data:{mime};base64,{encoded}"))
}

pub async fn export_thread(
    State(state): State<AppState>,
    Path(tid): Path<i64>,
    Json(req): Json<ThreadExportRequest>,
) -> ApiResult<ThreadExportResult> {
    let (_, bduss, _) = state.auth_tuple_or_guest(None).await?;
    let max_pages = req.max_pages.unwrap_or(5).clamp(1, MAX_EXPORT_PAGES);
    let mut base = with_background_read_lane(state.tieba.get_posts(tid, 1, req.lz_only, &bduss))
        .await
        .map_err(|e| ApiError::bad_gateway(format!("抓取帖子内容失败：{e}")))?;
    let mut pages_fetched = 1u32;
    let total_pages = base.total_pages.min(max_pages);
    for page in 2..=total_pages {
        let Ok(next) =
            with_background_read_lane(state.tieba.get_posts(tid, page, req.lz_only, &bduss)).await
        else {
            break;
        };
        pages_fetched += 1;
        base.posts.extend(next.posts);
    }
    if req.include_comments {
        for post in &mut base.posts {
            if post.sub_comment_num > post.comments.len() as i64
                && let Ok(cmts) = with_background_read_lane(
                    state.tieba.get_comments(tid, post.pid, 1, &bduss),
                )
                .await
            {
                post.comments = cmts.items;
            }
        }
    }
    let mut inlined_map = HashMap::new();
    let mut inlined_images = 0u32;
    let mut degraded_images = 0u32;
    let mut warnings = Vec::new();
    let mut total_b64 = 0usize;
    if req.inline_images {
        for post in &base.posts {
            for m in &post.images {
                if inlined_map.contains_key(&m.origin_url) {
                    continue;
                }
                if total_b64 >= MAX_INLINE_TOTAL_BASE64_BYTES {
                    degraded_images += 1;
                    continue;
                }
                match fetch_inline_image_data_url(&m.origin_url).await {
                    Ok(data_url) if total_b64 + data_url.len() <= MAX_INLINE_TOTAL_BASE64_BYTES => {
                        total_b64 += data_url.len();
                        inlined_map.insert(m.origin_url.clone(), data_url);
                        inlined_images += 1;
                    }
                    Ok(_) | Err(_) => {
                        degraded_images += 1;
                    }
                }
            }
        }
        if degraded_images > 0 {
            warnings.push(format!(
                "有 {degraded_images} 张图片因体积上限或来源限制保留为原链接"
            ));
        }
    }
    ok_json(render_thread_export(
        &base,
        req.format,
        &inlined_map,
        pages_fetched,
        inlined_images,
        degraded_images,
        warnings,
    ))
}

#[derive(Debug, Deserialize)]
pub struct SearchThreadsQuery {
    pub q: String,
    pub fid: Option<i64>,
    pub sort: Option<String>,
    pub page: Option<u32>,
    pub only_thread: Option<bool>,
    pub include_local: Option<bool>,
}

pub async fn search_threads(
    State(state): State<AppState>,
    Query(q): Query<SearchThreadsQuery>,
) -> ApiResult<ThreadSearchResponse> {
    let query = q.q.trim();
    if query.is_empty() {
        return ok_json(ThreadSearchResponse {
            query: String::new(),
            fid: q.fid,
            page: 1,
            has_more: false,
            items: Vec::new(),
            local_hits: 0,
        });
    }
    let sort = match q.sort.as_deref() {
        Some("time_desc") => ThreadSearchSort::TimeDesc,
        Some("reply_desc") => ThreadSearchSort::ReplyDesc,
        _ => ThreadSearchSort::Relevance,
    };
    let page = q.page.unwrap_or(1).max(1);
    let fname = if let Some(fid) = q.fid.filter(|id| *id > 0) {
        state.store.get_forum(fid).await?.map(|f| f.fname)
    } else {
        None
    };
    let (_, bduss, _) = state.auth_tuple_or_guest(None).await?;
    let online = state
        .tieba
        .search_threads(
            query,
            q.fid,
            fname.as_deref(),
            sort,
            page,
            q.only_thread.unwrap_or(true),
            &bduss,
        )
        .await
        .map_err(|e| crate::routes::forums::map_tieba_read_error("在线搜索帖子失败", e))?;
    let mut items = online.items;
    let mut seen: HashSet<i64> = items.iter().map(|i| i.tid).collect();
    let mut local_hits = 0u32;
    if q.include_local.unwrap_or(true) && page == 1 {
        let local = state
            .store
            .search_local_archived_threads(query, q.fid, 20)
            .await
            .unwrap_or_default();
        for hit in local {
            if seen.insert(hit.tid) {
                local_hits += 1;
                items.push(hit);
            }
        }
    }
    ok_json(ThreadSearchResponse {
        query: query.to_string(),
        fid: q.fid,
        page,
        has_more: online.has_more,
        items,
        local_hits,
    })
}

async fn active_scope_account_id(state: &AppState) -> String {
    state
        .auth_tuple_or_guest(None)
        .await
        .ok()
        .and_then(|(id, _, _)| id)
        .unwrap_or_default()
}

pub async fn list_bookmarks(State(state): State<AppState>) -> ApiResult<Vec<BookmarkItem>> {
    let account_id = active_scope_account_id(&state).await;
    ok_json(state.store.list_bookmarks_for_account(&account_id).await?)
}

pub async fn upsert_bookmark(
    State(state): State<AppState>,
    Json(req): Json<UpsertBookmarkRequest>,
) -> ApiResult<BookmarkItem> {
    if req.tid <= 0 {
        return Err(ApiError::bad_request("帖子编号无效"));
    }
    let account_id = active_scope_account_id(&state).await;
    let now = Utc::now();
    let existing = state.store.get_bookmark_for_account(&account_id, req.tid).await?;
    let item = BookmarkItem {
        tid: req.tid,
        fid: req.fid,
        fname: req.fname,
        title: req.title,
        author_name: req.author_name,
        author_portrait: req.author_portrait,
        last_floor: req.last_floor.max(1),
        last_page: req.last_page.unwrap_or(1).max(1),
        note: req.note,
        created_at: existing.map(|e| e.created_at).unwrap_or(now),
        updated_at: now,
    };
    state
        .store
        .upsert_bookmark_for_account(&account_id, &item)
        .await?;
    ok_json(item)
}

pub async fn update_bookmark(
    State(state): State<AppState>,
    Path(tid): Path<i64>,
    Json(req): Json<UpdateBookmarkRequest>,
) -> ApiResult<BookmarkItem> {
    let account_id = active_scope_account_id(&state).await;
    let mut item = state
        .store
        .get_bookmark_for_account(&account_id, tid)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该收藏"))?;
    if let Some(floor) = req.last_floor {
        item.last_floor = floor.max(1);
    }
    if let Some(page) = req.last_page {
        item.last_page = page.max(1);
    }
    if let Some(note) = req.note {
        item.note = note;
    }
    item.updated_at = Utc::now();
    state
        .store
        .upsert_bookmark_for_account(&account_id, &item)
        .await?;
    ok_json(item)
}

pub async fn delete_bookmark(
    State(state): State<AppState>,
    Path(tid): Path<i64>,
) -> ApiResult<serde_json::Value> {
    let account_id = active_scope_account_id(&state).await;
    let deleted = state
        .store
        .delete_bookmark_for_account(&account_id, tid)
        .await?;
    ok_json(serde_json::json!({ "deleted": deleted, "tid": tid }))
}

#[derive(Debug, Default, Deserialize)]
pub struct HistoryQuery {
    pub limit: Option<i64>,
}

pub async fn list_history(
    State(state): State<AppState>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<Vec<ReadHistoryItem>> {
    let account_id = active_scope_account_id(&state).await;
    ok_json(
        state
            .store
            .list_read_history_for_account(&account_id, q.limit.unwrap_or(100))
            .await?,
    )
}

pub async fn clear_history(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let account_id = active_scope_account_id(&state).await;
    state
        .store
        .clear_read_history_for_account(&account_id)
        .await?;
    ok_json(serde_json::json!({ "ok": true }))
}

pub async fn quick_mute_browse(
    State(state): State<AppState>,
    Json(req): Json<QuickMuteRequest>,
) -> ApiResult<QuickMuteResult> {
    let value = req.value.trim().to_string();
    if value.is_empty() {
        return Err(ApiError::bad_request("屏蔽内容不能为空"));
    }
    let presets = state.store.list_rule_presets().await?;
    let mut preset = presets
        .into_iter()
        .find(|p| p.scope == RuleScope::BrowseControl && p.name == "快捷屏蔽")
        .unwrap_or_else(|| RulePreset {
            id: Uuid::new_v4().to_string(),
            name: "快捷屏蔽".to_string(),
            description: "阅读时一键添加的屏蔽用户与关键词".to_string(),
            scope: RuleScope::BrowseControl,
            enabled: true,
            dry_run: false,
            forum_fids: Vec::new(),
            quick_condition: QuickCondition::default(),
            use_ai_review: false,
            model_role: "fast".to_string(),
            auto_execute_confidence: 0.9,
            review_confidence: 0.6,
            max_actions_per_10min: 20,
            steps: Vec::new(),
            action: RuleActionConfig {
                display_mode: Some("hidden".to_string()),
                badge_label: None,
                badge_tone: None,
                moderation_action: "none".to_string(),
                block_days: None,
                cascade_thread_if_op: false,
                reason_template: String::new(),
                notify_event: None,
            },
            updated_at: Utc::now(),
        });
    let added = match req.kind {
        QuickMuteKind::User => {
            if preset.quick_condition.user_tags.contains(&value) {
                false
            } else {
                preset.quick_condition.user_tags.push(value.clone());
                true
            }
        }
        QuickMuteKind::Keyword => {
            if preset.quick_condition.keywords.contains(&value) {
                false
            } else {
                preset.quick_condition.keywords.push(value.clone());
                true
            }
        }
    };
    if let Some(fid) = req.fid
        && fid > 0
        && !preset.forum_fids.is_empty()
        && !preset.forum_fids.contains(&fid)
    {
        preset.forum_fids.push(fid);
    }
    preset.updated_at = Utc::now();
    state.store.upsert_rule_preset(&preset).await?;
    let entry_key = format!(
        "{}:{value}",
        match req.kind {
            QuickMuteKind::User => "user",
            QuickMuteKind::Keyword => "keyword",
        }
    );
    ok_json(QuickMuteResult {
        rule_preset_id: preset.id,
        kind: req.kind,
        value,
        added,
        entry_key,
    })
}
