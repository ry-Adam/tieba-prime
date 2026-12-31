use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::Deserialize;
use tieba_prime_domain::*;
use tieba_prime_tieba::with_background_read_lane;

use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

use super::{hot_owner, is_fid_placeholder, map_tieba_read_error, map_tieba_write_error};

#[derive(Debug, Deserialize)]
pub struct ThreadsQuery {
    pub fname: Option<String>,
    pub page: Option<u32>,
    pub sort: Option<u32>,
    pub tab: Option<String>,
    pub good_only: Option<bool>,
    pub cid: Option<i32>,
    pub tab_id: Option<i64>,
    pub tab_type: Option<i32>,
    pub tab_name: Option<String>,
    pub is_general_tab: Option<bool>,
    pub gallery_only: Option<bool>,
    pub force_refresh: Option<bool>,
    #[serde(default)]
    pub account_id: Option<String>,
}

/// 吧内帖子流响应（在 `Page<ThreadSummary>` 基础上附带 `next_page`、解析出的吧编号/吧名与原生 `ForumFeedMeta`）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ForumThreadsResponse {
    pub items: Vec<ThreadSummary>,
    pub has_more: bool,
    pub next_page: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fid: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<tieba_prime_domain::ForumFeedMeta>,
}

pub(super) fn normalize_thread_sort(sort: i32) -> i32 {
    // sort=5 是百度全站推荐流（且 /c/f/frs/page 直传 5 会返回空列表），温和归一为本吧按回复排序（0）
    if sort == 5 { 0 } else { sort }
}

const GALLERY_TARGET_COUNT: usize = 12;
const GALLERY_MAX_BACKFILL_PAGES: u32 = 3;

/// 执行吧内帖子拉取；当 `gallery_only=true` 时，自动向后补抓最多 3 页直到凑满带图帖。
#[allow(clippy::too_many_arguments)]
pub(super) async fn fetch_threads_with_backfill(
    tieba: &dyn tieba_prime_tieba::gateway::TiebaGateway,
    fid: i64,
    fname: &str,
    start_page: u32,
    sort: i32,
    query: &tieba_prime_tieba::gateway::ForumThreadsQuery,
    gallery_only: bool,
    bduss: &str,
) -> tieba_prime_tieba::Result<ForumThreadsResponse> {
    if !gallery_only {
        let res = tieba
            .get_threads_with_query(fid, fname, start_page, sort, query, bduss)
            .await?;
        let resolved_fid = (fid > 0)
            .then_some(fid)
            .or_else(|| res.page.items.iter().map(|t| t.fid).find(|&id| id > 0));
        let resolved_fname = res
            .page
            .items
            .iter()
            .map(|t| t.fname.trim())
            .find(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| (!fname.trim().is_empty()).then(|| fname.trim().to_string()));
        return Ok(ForumThreadsResponse {
            items: res.page.items,
            has_more: res.page.has_more,
            next_page: start_page.saturating_add(1),
            fid: resolved_fid,
            fname: resolved_fname,
            meta: res.meta,
        });
    }

    let mut collected = Vec::new();
    let mut seen_tids = std::collections::HashSet::new();
    let mut meta = None;
    let mut current_page = start_page;
    let mut last_has_more;
    let mut fetched_pages = 0u32;

    loop {
        let res = tieba
            .get_threads_with_query(fid, fname, current_page, sort, query, bduss)
            .await?;
        fetched_pages += 1;
        if meta.is_none() {
            meta = res.meta;
        }
        last_has_more = res.page.has_more;
        for t in res.page.items {
            if !t.images.is_empty() && seen_tids.insert(t.tid) {
                collected.push(t);
            }
        }
        if !last_has_more
            || collected.len() >= GALLERY_TARGET_COUNT
            || fetched_pages >= GALLERY_MAX_BACKFILL_PAGES
        {
            break;
        }
        current_page = current_page.saturating_add(1);
    }

    let resolved_fid = (fid > 0)
        .then_some(fid)
        .or_else(|| collected.iter().map(|t| t.fid).find(|&id| id > 0));
    let resolved_fname = collected
        .iter()
        .map(|t| t.fname.trim())
        .find(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| (!fname.trim().is_empty()).then(|| fname.trim().to_string()));
    Ok(ForumThreadsResponse {
        items: collected,
        has_more: last_has_more,
        next_page: current_page.saturating_add(1),
        fid: resolved_fid,
        fname: resolved_fname,
        meta,
    })
}

pub async fn list_threads(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Query(q): Query<ThreadsQuery>,
) -> ApiResult<ForumThreadsResponse> {
    let (_, bduss, stoken) = state.auth_tuple_or_guest(q.account_id.as_deref()).await?;
    let fname = match q
        .fname
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !is_fid_placeholder(s))
    {
        Some(n) => n,
        None if fid > 0 => state
            .resolve_forum_by_fid(fid, &bduss, stoken.as_deref())
            .await
            .fname,
        None => return Err(ApiError::bad_request("缺少贴吧名称或编号")),
    };
    let tab_is_good = matches!(q.tab.as_deref(), Some("good"));
    let sort = normalize_thread_sort(q.sort.unwrap_or(match q.tab.as_deref() {
        Some("latest") => 1,
        _ => 0,
    }) as i32);
    let page_num = q.page.unwrap_or(1).max(1);
    let cid = q.cid.filter(|&c| c > 0);
    let good_only = q.good_only == Some(true) || tab_is_good || cid.is_some();
    let gallery_only = q.gallery_only == Some(true);
    let tab_id = q.tab_id.filter(|&id| id > 0);
    let tab_type = q.tab_type;
    let tab_name = q
        .tab_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let is_general_tab = q.is_general_tab;
    let feed_query = tieba_prime_tieba::gateway::ForumThreadsQuery {
        is_good: good_only,
        cid,
        tab_id,
        tab_type,
        tab_name: tab_name.clone(),
        is_general_tab,
    };
    let stamp = state.hot_read_stamp();
    let hot_key = format!(
        "threads:{}:{fid}:{fname}:{page_num}:{sort}:{good_only}:{}:{}:{}:{}:{gallery_only}",
        hot_owner(&bduss),
        cid.unwrap_or(0),
        tab_id.unwrap_or(0),
        tab_type.unwrap_or(0),
        tab_name.as_deref().unwrap_or(""),
    );
    if q.force_refresh == Some(true) {
        if fid > 0 {
            state.read_cache.refresh_threads(fid);
        }
    } else if let Some(hit) = state.hot_reads.get::<ForumThreadsResponse>(&hot_key, stamp) {
        return ok_json(ForumThreadsResponse::clone(&hit));
    }
    let stripped_fname = fname
        .strip_suffix('吧')
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let first_attempt = fetch_threads_with_backfill(
        state.tieba.as_ref(),
        fid,
        &fname,
        page_num,
        sort,
        &feed_query,
        gallery_only,
        &bduss,
    )
    .await;
    let mut fetched = match first_attempt {
        Ok(res) => {
            // 外部入口可能带尾部「吧」（如「话题讨论吧」），首轮为空时去掉尾部「吧」再试一次
            if res.items.is_empty()
                && let Some(stripped) = stripped_fname
            {
                fetch_threads_with_backfill(
                    state.tieba.as_ref(),
                    fid,
                    stripped,
                    page_num,
                    sort,
                    &feed_query,
                    gallery_only,
                    &bduss,
                )
                .await
                .map_err(|e| map_tieba_read_error("加载帖子列表失败", e))?
            } else {
                res
            }
        }
        Err(err) if fid <= 0 => {
            if let Some(stripped) = stripped_fname {
                fetch_threads_with_backfill(
                    state.tieba.as_ref(),
                    fid,
                    stripped,
                    page_num,
                    sort,
                    &feed_query,
                    gallery_only,
                    &bduss,
                )
                .await
                .map_err(|e| map_tieba_read_error("加载帖子列表失败", e))?
            } else {
                return Err(map_tieba_read_error("加载帖子列表失败", err));
            }
        }
        Err(e) => return Err(map_tieba_read_error("加载帖子列表失败", e)),
    };
    let resolved_fid = if fid > 0 {
        fid
    } else if let Some(id) = fetched.fid.filter(|&id| id > 0) {
        id
    } else {
        state
            .tieba
            .resolve_forum(&fname, &bduss, stoken.as_deref())
            .await
            .ok()
            .map(|f| f.fid)
            .filter(|&id| id > 0)
            .unwrap_or(0)
    };
    if resolved_fid > 0 {
        fetched.fid = Some(resolved_fid);
        if q.force_refresh == Some(true) && fid <= 0 {
            state.read_cache.refresh_threads(resolved_fid);
        }
    }
    let resolved_fname = fetched
        .fname
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fname.clone());
    if !resolved_fname.is_empty() {
        fetched.fname = Some(resolved_fname.clone());
    }
    // 后台补齐已关注贴吧元数据与单吧即时吧务身份核对，绝不阻塞进吧首屏返回
    if resolved_fid > 0 {
        let meta_state = state.clone();
        let meta_fname = resolved_fname.clone();
        let meta_bduss = bduss.clone();
        tokio::spawn(with_background_read_lane(async move {
            meta_state
                .ensure_forum_meta_populated(resolved_fid, &meta_fname, &meta_bduss)
                .await;
            meta_state
                .check_single_forum_mod_if_unknown(resolved_fid)
                .await;
        }));
    }
    let archive_state = state.clone();
    let archive_items = fetched.items.clone();
    let observed_aliases = fetched
        .items
        .iter()
        .map(|t| crate::db::ObservedUserAlias {
            portrait: t.author.portrait.clone(),
            user_id: t.author.user_id,
            tieba_uid: t.author.tieba_uid,
            user_name: t.author.user_name.clone(),
            nick_name: t.author.nick_name.clone(),
        })
        .collect();
    state.spawn_record_author_aliases(observed_aliases);
    tokio::spawn(async move {
        archive_state
            .archive_thread_summaries(&archive_items, "browse")
            .await;
    });
    enrich_forum_feed_meta(&state, resolved_fid, &bduss, &mut fetched.meta).await;
    state.apply_browse_rules_to_threads(&mut fetched.items).await?;
    if !state.config.fixture_mode {
        crate::routes::system::prewarm_avatars(
            fetched
                .items
                .iter()
                .take(12)
                .map(|t| t.author.portrait.clone())
                .collect(),
        );
    }
    state
        .hot_reads
        .put(hot_key, stamp, Arc::new(fetched.clone()));
    ok_json(fetched)
}

fn meta_needs_enrichment(meta: &tieba_prime_domain::ForumFeedMeta) -> bool {
    let avatar_missing = meta
        .avatar_url
        .as_deref()
        .is_none_or(|s| s.trim().is_empty());
    let stats_placeholder =
        tieba_prime_domain::is_placeholder_forum_stats(meta.post_num, meta.thread_num);
    let member_missing = meta.member_num.is_none_or(|n| n <= 0);
    let post_missing = meta.post_num.is_none_or(|n| n <= 0);
    let thread_missing = meta.thread_num.is_none_or(|n| n <= 0);
    avatar_missing || stats_placeholder || member_missing || post_missing || thread_missing
}

fn merge_forum_into_feed_meta(
    meta: &mut tieba_prime_domain::ForumFeedMeta,
    forum: &tieba_prime_domain::Forum,
) {
    let forum_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
        (forum.post_num > 0).then_some(forum.post_num),
        (forum.thread_num > 0).then_some(forum.thread_num),
    );
    if meta
        .avatar_url
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
        && !forum.avatar_url.trim().is_empty()
    {
        meta.avatar_url = Some(forum.avatar_url.clone());
    }
    if meta.slogan.as_deref().is_none_or(|s| s.trim().is_empty())
        && !forum.slogan.trim().is_empty()
    {
        meta.slogan = Some(forum.slogan.clone());
    }
    if meta.member_num.is_none_or(|n| n <= 0) && forum.member_num > 0 {
        meta.member_num = Some(forum.member_num);
    }
    if !forum_placeholder {
        let meta_placeholder =
            tieba_prime_domain::is_placeholder_forum_stats(meta.post_num, meta.thread_num);
        if (meta_placeholder || meta.post_num.is_none_or(|n| n <= 0)) && forum.post_num > 0 {
            meta.post_num = Some(forum.post_num);
        }
        if (meta_placeholder || meta.thread_num.is_none_or(|n| n <= 0)) && forum.thread_num > 0 {
            meta.thread_num = Some(forum.thread_num);
        }
    }
    if meta.nav_tabs.is_empty() && !forum.nav_tabs.is_empty() {
        meta.nav_tabs = forum.nav_tabs.clone();
    }
}

pub(super) async fn enrich_forum_feed_meta(
    state: &AppState,
    fid: i64,
    bduss: &str,
    meta_slot: &mut Option<tieba_prime_domain::ForumFeedMeta>,
) {
    if fid <= 0 {
        return;
    }
    let mut meta = meta_slot.take().unwrap_or_default();
    let had_meta = true;
    if let Ok(Some(local)) = state.store.get_forum(fid).await {
        merge_forum_into_feed_meta(&mut meta, &local);
    }
    if meta_needs_enrichment(&meta)
        && let Ok(Ok(detail)) = tokio::time::timeout(
            std::time::Duration::from_millis(1200),
            state.tieba.get_forum_detail(fid, bduss),
        )
        .await
    {
        merge_forum_into_feed_meta(&mut meta, &detail);
    }
    if tieba_prime_domain::is_placeholder_forum_stats(meta.post_num, meta.thread_num) {
        meta.post_num = None;
        meta.thread_num = None;
    }
    let has_any = meta.avatar_url.is_some()
        || meta.slogan.is_some()
        || meta.member_num.is_some()
        || meta.post_num.is_some()
        || meta.thread_num.is_some()
        || !meta.nav_tabs.is_empty()
        || !meta.good_classifies.is_empty()
        || meta.user_level.is_some();
    if had_meta && has_any {
        *meta_slot = Some(meta);
    }
}

pub async fn create_thread(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<CreateThreadRequest>,
) -> ApiResult<CreateThreadResult> {
    if fid <= 0 {
        return Err(ApiError::bad_request("无效的贴吧编号 fid"));
    }
    let (acc_id, bduss, stoken) = state
        .auth_tuple_or_guest(req.account_id.as_deref())
        .await
        .map_err(|e| ApiError::unauthorized(e.to_string()))?;
    if acc_id.is_none() || bduss.trim().is_empty() {
        return Err(ApiError::unauthorized("请先登录账号后再发帖"));
    }
    let fname = if req.fname.trim().is_empty() {
        let resolved = state
            .resolve_forum_by_fid(fid, &bduss, stoken.as_deref())
            .await
            .fname;
        if resolved == format!("fid_{fid}") {
            String::new()
        } else {
            resolved
        }
    } else {
        req.fname.trim().to_string()
    };
    let result = state
        .tieba
        .create_thread(fid, &fname, &req.title, &req.content, &bduss, stoken.as_deref())
        .await
        .map_err(|e| map_tieba_write_error("发帖失败", e))?;
    state
        .record_audit(
            acc_id.as_deref().unwrap_or("local"),
            "create_thread",
            &format!("{fid}:{}", result.tid),
            true,
            &format!("在「{}」吧发布主题帖：{}", result.fname, result.title),
        )
        .await;
    ok_json(result)
}

