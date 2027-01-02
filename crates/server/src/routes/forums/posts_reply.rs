use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::Utc;
use serde::Deserialize;
use tieba_prime_domain::*;
use tieba_prime_tieba::{Page, PostSort};

use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

use super::{hot_owner, map_tieba_read_error, map_tieba_write_error};

pub(crate) fn reverse_target_page(total_pages: u32, requested_page: u32) -> (u32, bool) {
    let total = total_pages.max(1);
    let req = requested_page.max(1);
    let target = total.saturating_sub(req.saturating_sub(1)).max(1);
    let has_more = target > 1;
    (target, has_more)
}

#[derive(Debug, Deserialize)]
pub struct PostsQuery {
    pub page: Option<u32>,
    pub lz_only: Option<bool>,
    pub see_lz: Option<bool>,
    pub reverse: Option<bool>,
    pub sort: Option<String>,
    pub account_id: Option<String>,
    pub locate_pid: Option<i64>,
    pub force_refresh: Option<bool>,
    /// 只读探查（正文链接解析标题）：不写浏览历史与本地留档
    pub peek: Option<bool>,
}

pub async fn list_posts(
    State(state): State<AppState>,
    Path(tid): Path<i64>,
    Query(q): Query<PostsQuery>,
) -> ApiResult<ThreadDetail> {
    let (acc_id_opt, bduss, _) = state.auth_tuple_or_guest(q.account_id.as_deref()).await?;
    let acc_scope = acc_id_opt.unwrap_or_default();
    let lz_only = q.lz_only.or(q.see_lz).unwrap_or(false);
    let requested_page = q.page.unwrap_or(1);
    let sort = PostSort::from_query(q.sort.as_deref(), q.reverse);
    let stamp = state.hot_read_stamp();
    let hot_key = format!(
        "thread:{}:{tid}:{requested_page}:{lz_only}:{}:{}",
        hot_owner(&bduss),
        sort.as_str(),
        q.locate_pid.unwrap_or(0)
    );
    if q.force_refresh == Some(true) {
        state.read_cache.refresh_thread(tid);
    } else if let Some(hit) = state.hot_reads.get::<ThreadDetail>(&hot_key, stamp) {
        if q.peek != Some(true) {
            spawn_browse_records(&state, &acc_scope, hit.clone(), requested_page, false);
        }
        return ok_json(ThreadDetail::clone(&hit));
    }
    let mut detail = if sort == PostSort::Desc {
        // 实测 Baidu `/c/f/pb/page` 在 `r=1` 下仅反转第 1 页且误报 `has_more=false`，
        // 因此倒序继续走跨页真倒序（复用正序缓存、保留真实楼层号与完整分页）。
        let first_page = state
            .tieba
            .get_posts_sorted(tid, 1, lz_only, PostSort::Asc, &bduss)
            .await
            .map_err(|e| map_tieba_read_error("加载帖子详情失败", e))?;
        let total_pages = first_page.total_pages.max(1);
        let (target_page, has_more) = reverse_target_page(total_pages, requested_page);
        let mut fetched = if target_page == 1 {
            first_page
        } else {
            state
                .tieba
                .get_posts_sorted(tid, target_page, lz_only, PostSort::Asc, &bduss)
                .await
                .map_err(|e| map_tieba_read_error("加载帖子详情失败", e))?
        };
        fetched.page = requested_page.max(1);
        fetched.total_pages = total_pages;
        fetched.has_more = has_more;
        fetched
    } else {
        state
            .tieba
            .get_posts_sorted(tid, requested_page, lz_only, sort, &bduss)
            .await
            .map_err(|e| map_tieba_read_error("加载帖子详情失败", e))?
    };
    if let Some(target_pid) = q.locate_pid.filter(|p| *p > 0)
        && !detail.posts.iter().any(|p| p.pid == target_pid)
    {
        if let Some(cached_page) = state
            .locate_pid_cache
            .get_for_account(&acc_scope, tid, lz_only, target_pid)
            .await
        {
            if let Some(found_page) = cached_page
                && found_page != requested_page
                && let Ok(page_detail) = state
                    .tieba
                    .get_posts(tid, found_page, lz_only, &bduss)
                    .await
                && page_detail.posts.iter().any(|p| p.pid == target_pid)
            {
                detail = page_detail;
            }
        } else if let Ok(_permit) = state.locate_pid_cache.acquire_scan_permit().await {
            let max_page = detail.total_pages.min(10);
            let mut found_page = None;
            let mut scan_aborted = false;
            for candidate_page in 1..=max_page {
                if candidate_page == requested_page {
                    continue;
                }
                match state
                    .tieba
                    .get_posts(tid, candidate_page, lz_only, &bduss)
                    .await
                {
                    Ok(page_detail) => {
                        if page_detail.posts.iter().any(|p| p.pid == target_pid) {
                            found_page = Some(candidate_page);
                            detail = page_detail;
                            break;
                        }
                    }
                    Err(_) => {
                        // 临时网络/风控冷却错误严禁写入未命中负缓存
                        scan_aborted = true;
                        break;
                    }
                }
            }
            if found_page.is_some() || !scan_aborted {
                state
                    .locate_pid_cache
                    .put_for_account(&acc_scope, tid, lz_only, target_pid, found_page)
                    .await;
            }
        }
    }
    if sort == PostSort::Desc {
        detail.posts.sort_by_key(|p| std::cmp::Reverse(p.floor));
    }
    state.apply_browse_rules_to_detail(&mut detail).await?;
    if sort == PostSort::Hot && detail.posts.iter().any(|p| p.floor == 0) {
        backfill_hot_post_floors(&state, tid, lz_only, &bduss, &mut detail).await;
    }

    let detail = Arc::new(detail);
    state.hot_reads.put(hot_key, stamp, detail.clone());
    if q.peek != Some(true) {
        spawn_browse_records(&state, &acc_scope, detail.clone(), requested_page, true);
    }
    ok_json(ThreadDetail::clone(&detail))
}

/// 后台写入浏览历史与本地留档，不让看帖等待写库；失败只记录日志。
fn spawn_browse_records(
    state: &AppState,
    account_id: &str,
    detail: Arc<ThreadDetail>,
    requested_page: u32,
    archive: bool,
) {
    let mut observed_aliases = Vec::with_capacity(1 + detail.posts.len() * 2);
    observed_aliases.push(crate::db::ObservedUserAlias {
        portrait: detail.thread.author.portrait.clone(),
        user_id: detail.thread.author.user_id,
        tieba_uid: detail.thread.author.tieba_uid,
        user_name: detail.thread.author.user_name.clone(),
        nick_name: detail.thread.author.nick_name.clone(),
    });
    for post in &detail.posts {
        observed_aliases.push(crate::db::ObservedUserAlias {
            portrait: post.author.portrait.clone(),
            user_id: post.author.user_id,
            tieba_uid: post.author.tieba_uid,
            user_name: post.author.user_name.clone(),
            nick_name: post.author.nick_name.clone(),
        });
        for comment in &post.comments {
            observed_aliases.push(crate::db::ObservedUserAlias {
                portrait: comment.author.portrait.clone(),
                user_id: comment.author.user_id,
                tieba_uid: comment.author.tieba_uid,
                user_name: comment.author.user_name.clone(),
                nick_name: comment.author.nick_name.clone(),
            });
        }
    }
    state.spawn_record_author_aliases(observed_aliases);
    let state = state.clone();
    let account_id = account_id.to_string();
    let viewed_at = Utc::now();
    tokio::spawn(async move {
        if archive {
            state.archive_thread_detail(&detail, "browse").await;
        }
        let thread = &detail.thread;
        if thread.tid <= 0 {
            return;
        }
        let author_name = if !thread.author.nick_name.trim().is_empty() {
            thread.author.nick_name.trim().to_string()
        } else {
            thread.author.user_name.trim().to_string()
        };
        let history_item = ReadHistoryItem {
            tid: thread.tid,
            fid: thread.fid,
            fname: thread.fname.clone(),
            title: thread.title.clone(),
            author_name,
            last_page: if detail.page > 0 {
                detail.page
            } else {
                requested_page.max(1)
            },
            last_floor: detail
                .posts
                .iter()
                .map(|p| p.floor)
                .max()
                .unwrap_or(1)
                .max(1),
            viewed_at,
        };
        if let Err(err) = state
            .store
            .record_read_history_for_account(&account_id, &history_item)
            .await
        {
            tracing::warn!(tid = thread.tid, "写入浏览历史失败: {err}");
        }
    });
}

#[derive(Debug, Deserialize)]
pub struct CommentsQuery {
    pub page: Option<u32>,
    pub force_refresh: Option<bool>,
}

pub async fn list_comments(
    State(state): State<AppState>,
    Path((tid, pid)): Path<(i64, i64)>,
    Query(q): Query<CommentsQuery>,
) -> ApiResult<Page<CommentItem>> {
    let (_, bduss, _) = state.auth_tuple_or_guest(None).await?;
    let page_num = q.page.unwrap_or(1);
    let stamp = state.hot_read_stamp();
    let hot_key = format!("comments:{}:{tid}:{pid}:{page_num}", hot_owner(&bduss));
    if q.force_refresh == Some(true) {
        state.read_cache.refresh_comments(tid);
    } else if let Some(hit) = state.hot_reads.get::<Page<CommentItem>>(&hot_key, stamp) {
        return ok_json(Page::clone(&hit));
    }
    let comments = state
        .tieba
        .get_comments(tid, pid, page_num, &bduss)
        .await
        .map_err(|e| map_tieba_read_error("加载楼中楼失败", e))?;
    let observed_aliases = comments
        .items
        .iter()
        .map(|c| crate::db::ObservedUserAlias {
            portrait: c.author.portrait.clone(),
            user_id: c.author.user_id,
            tieba_uid: c.author.tieba_uid,
            user_name: c.author.user_name.clone(),
            nick_name: c.author.nick_name.clone(),
        })
        .collect();
    state.spawn_record_author_aliases(observed_aliases);
    state
        .hot_reads
        .put(hot_key, stamp, Arc::new(comments.clone()));
    ok_json(comments)
}

pub async fn agree_thread(
    State(state): State<AppState>,
    Path(tid): Path<i64>,
    Json(req): Json<AgreeRequest>,
) -> ApiResult<AgreeResult> {
    if tid <= 0 || req.fid <= 0 {
        return Err(ApiError::bad_request("贴吧或帖子编号无效"));
    }
    let (_, bduss, stoken) = state
        .auth_tuple_or_guest(req.account_id.as_deref())
        .await?;
    if bduss.trim().is_empty() {
        return Err(ApiError::unauthorized("请先登录贴吧账号后再点赞"));
    }
    let res = state
        .tieba
        .agree(
            req.fid,
            tid,
            req.pid,
            req.is_comment,
            req.cancel,
            &bduss,
            stoken.as_deref(),
        )
        .await
        .map_err(|e| map_tieba_write_error("点赞操作失败", e))?;
    ok_json(res)
}

pub async fn reply_thread(
    State(state): State<AppState>,
    Path(tid): Path<i64>,
    Json(req): Json<ReplyThreadRequest>,
) -> ApiResult<ReplyThreadResult> {
    if tid <= 0 || req.fid <= 0 {
        return Err(ApiError::bad_request("贴吧或帖子编号无效"));
    }
    let content = req.content.trim();
    if content.is_empty() {
        return Err(ApiError::bad_request("回复内容不能为空"));
    }
    if content.chars().count() > 4000 {
        return Err(ApiError::bad_request("回复内容不能超过 4000 字"));
    }
    let (_, bduss, stoken) = state
        .auth_tuple_or_guest(req.account_id.as_deref())
        .await?;
    if bduss.trim().is_empty() {
        return Err(ApiError::unauthorized("请先登录贴吧账号后再回帖"));
    }
    let fname = if req.fname.trim().is_empty() {
        state
            .store
            .get_forum(req.fid)
            .await
            .ok()
            .flatten()
            .map(|f| f.fname)
            .unwrap_or_default()
    } else {
        req.fname.trim().trim_end_matches('吧').trim().to_string()
    };
    let res = state
        .tieba
        .reply_post(
            req.fid,
            &fname,
            tid,
            content,
            req.quote_id,
            req.floor_num,
            req.reply_uid,
            &bduss,
            stoken.as_deref(),
        )
        .await
        .map_err(|e| map_tieba_write_error("回帖失败", e))?;
    ok_json(res)
}

/// 百度 `/c/f/pb/page` 在热门排序 (`r = 2`) 下往往不下发非一楼的 `floor` 字段（返回 0）。
/// 并发补拉少量正序页，按 `pid -> floor` 回填真实楼层号；结果会随热读缓存复用。
async fn backfill_hot_post_floors(
    state: &AppState,
    tid: i64,
    lz_only: bool,
    bduss: &str,
    detail: &mut ThreadDetail,
) {
    let mut floor_map: HashMap<i64, i64> = HashMap::new();
    let op_uid = detail.thread.author.user_id;
    let op_time = detail.thread.create_time;

    for p in &mut detail.posts {
        if p.floor == 0
            && p.is_thread_author
            && op_uid > 0
            && p.author.user_id == op_uid
            && op_time > 0
            && p.create_time == op_time
        {
            p.floor = 1;
        }
    }

    let mut missing: HashSet<i64> = detail
        .posts
        .iter()
        .filter(|p| p.floor == 0 && p.pid > 0)
        .map(|p| p.pid)
        .collect();
    if missing.is_empty() {
        return;
    }

    let Ok(first_asc) = state
        .tieba
        .get_posts_sorted(tid, 1, lz_only, PostSort::Asc, bduss)
        .await
    else {
        return;
    };
    let asc_total = first_asc.total_pages.max(detail.total_pages).max(1);
    for p in &first_asc.posts {
        if p.pid > 0 && p.floor > 0 {
            floor_map.insert(p.pid, p.floor);
            missing.remove(&p.pid);
        }
    }

    if !missing.is_empty() && asc_total > 1 {
        let mut pages_to_fetch: Vec<u32> = (2..=asc_total.min(6)).collect();
        if asc_total > 6 {
            for extra in [asc_total, asc_total.saturating_sub(1), asc_total / 2] {
                if extra > 6 && !pages_to_fetch.contains(&extra) {
                    pages_to_fetch.push(extra);
                }
            }
        }

        let mut join_set = tokio::task::JoinSet::new();
        for p in pages_to_fetch {
            let tieba = Arc::clone(&state.tieba);
            let bduss_owned = bduss.to_string();
            join_set.spawn(async move {
                tieba
                    .get_posts_sorted(tid, p, lz_only, PostSort::Asc, &bduss_owned)
                    .await
            });
        }
        while let Some(res) = join_set.join_next().await {
            if let Ok(Ok(page_detail)) = res {
                for post in &page_detail.posts {
                    if post.pid > 0 && post.floor > 0 {
                        floor_map.insert(post.pid, post.floor);
                    }
                }
            }
        }
    }

    apply_hot_floor_map(&mut detail.posts, &floor_map);
}

fn apply_hot_floor_map(posts: &mut [tieba_prime_domain::PostItem], floor_map: &HashMap<i64, i64>) {
    for p in posts {
        if p.floor == 0
            && let Some(&floor) = floor_map.get(&p.pid)
            && floor > 0
        {
            p.floor = floor;
        }
    }
}

#[cfg(test)]
mod hot_floor_tests {
    use super::*;
    use tieba_prime_domain::{AuthorBrief, DisplayMode, PostItem};

    fn sample_post(pid: i64, floor: i64) -> PostItem {
        PostItem {
            pid,
            tid: 1,
            fid: 1,
            floor,
            author: AuthorBrief {
                portrait: String::new(),
                user_id: 1,
                tieba_uid: 1,
                user_name: String::new(),
                nick_name: String::new(),
                avatar_url: String::new(),
                level: 1,
                ip_location: String::new(),
                is_bawu: false,
                local_note: None,
            },
            content: String::new(),
            images: Vec::new(),
            videos: Vec::new(),
            create_time: 0,
            agree_num: 0,
            sub_comment_num: 0,
            comments: Vec::new(),
            is_thread_author: false,
            badges: Vec::new(),
            display_mode: DisplayMode::Normal,
        }
    }

    #[test]
    fn apply_hot_floor_map_fills_missing_floors_without_overwriting_existing() {
        let mut posts = vec![
            sample_post(101, 0),
            sample_post(102, 5),
            sample_post(103, 0),
        ];
        let mut map = HashMap::new();
        map.insert(101, 14);
        map.insert(102, 99);
        map.insert(103, 27);
        apply_hot_floor_map(&mut posts, &map);
        assert_eq!(posts[0].floor, 14);
        assert_eq!(posts[1].floor, 5);
        assert_eq!(posts[2].floor, 27);
    }
}
