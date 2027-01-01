use axum::{
    Json,
    extract::{Path, Query, RawQuery, State},
    http::{HeaderName, HeaderValue},
    response::{IntoResponse, Response},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tieba_prime_domain::*;
use tieba_prime_tieba::{
    KeywordAutoConfig, KeywordCommitItem, KeywordIdentifyPage, parse_user_target,
};
use uuid::Uuid;

use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

pub async fn block(
    State(state): State<AppState>,
    Json(req): Json<BlockRequest>,
) -> ApiResult<Vec<BlockResult>> {
    let results = state.execute_block_request(&req, "user").await?;
    for r in &results {
        if r.ok {
            state.read_cache.invalidate_blocks(r.fid);
            state.read_cache.invalidate_forum(r.fid);
            state.user_card_cache.invalidate_user(&r.portrait, None);
            state.user_dossier_cache.invalidate_user(&r.portrait);
            state
                .user_card_cache
                .invalidate_user(&req.target, None);
            state
                .user_dossier_cache
                .invalidate_user(&req.target);
        }
    }
    ok_json(results)
}

#[derive(Debug, Deserialize)]
pub struct UnblockRequest {
    pub account_id: Option<String>,
    pub fid: i64,
    pub target: Option<String>,
    pub portrait: Option<String>,
    pub user_id: Option<i64>,
}

pub async fn unblock(
    State(state): State<AppState>,
    Json(req): Json<UnblockRequest>,
) -> ApiResult<Value> {
    let (_, bduss, stoken) = state
        .forum_auth_tuple(req.fid, req.account_id.as_deref(), true)
        .await?;
    let (user_id, portrait, label) = if let Some(target) = req
        .target
        .as_deref()
        .or(req.portrait.as_deref())
        .filter(|s| !s.trim().is_empty())
    {
        match state.tieba.resolve_user(target, &bduss).await {
            Ok(card) => {
                // CR-15: 若显式传入 user_id 且与解析出的目标不一致，拒绝解封避免误解他人
                if let Some(explicit_uid) = req.user_id
                    && explicit_uid > 0
                    && card.user_id > 0
                    && explicit_uid != card.user_id
                {
                    return Err(ApiError::bad_request(
                        "指定的 user_id 与目标用户解析结果不一致，已拒绝解封",
                    ));
                }
                (card.user_id, card.portrait, card.nick_name)
            }
            Err(e) => {
                if let Some(uid) = req.user_id
                    && let Some(p) = req.portrait.clone()
                {
                    (uid, p.clone(), p)
                } else {
                    return Err(ApiError::bad_request(format!("未找到目标用户：{e}")));
                }
            }
        }
    } else if let Some(uid) = req.user_id {
        (uid, String::new(), uid.to_string())
    } else {
        return Err(ApiError::bad_request("请提供目标用户标识"));
    };

    let write_guard = state.lock_loop_ban_writes(req.fid).await;
    state
        .tieba
        .unblock(&bduss, stoken.as_deref(), req.fid, user_id, &portrait)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    state.read_cache.invalidate_blocks(req.fid);
    state.read_cache.invalidate_forum(req.fid);
    state
        .user_card_cache
        .invalidate_user(&portrait, (user_id > 0).then_some(user_id));
    state.user_dossier_cache.invalidate_user(&portrait);
    let paused_tasks = state
        .pause_loop_bans_for_unblocked_users(req.fid, &[(user_id, &portrait)])
        .await;
    drop(write_guard);
    state
        .record_audit(
            "user",
            "unblock_user",
            &format!("{}:{label}", req.fid),
            true,
            "已解除封禁",
        )
        .await;
    for task in paused_tasks? {
        state.notify_loop_ban_unblock_pause(&task, "user").await;
    }
    ok_json(json!({ "ok": true, "unblocked": true, "fid": req.fid, "portrait": portrait }))
}

#[derive(Debug, Deserialize)]
pub struct ContentModRequest {
    pub account_id: Option<String>,
    pub fid: i64,
    pub tid: i64,
    pub pid: Option<i64>,
}

pub async fn delete_content(
    State(state): State<AppState>,
    Json(req): Json<DeleteContentRequest>,
) -> ApiResult<Value> {
    let (_, bduss, stoken) = state
        .forum_auth_tuple(req.fid, req.account_id.as_deref(), true)
        .await?;

    // 若要求删后一并封禁，优先使用请求携带的 target_portrait，否则先读取目标楼层或主题作者
    let author_portrait = if req.also_block_days.is_some() {
        if let Some(p) = req.target_portrait.clone().filter(|s| !s.trim().is_empty()) {
            Some(p)
        } else if let Ok(detail) = state.tieba.get_posts(req.tid, 1, false, &bduss).await {
            if let Some(pid) = req.pid {
                // 楼层不在首页时查不到作者，此时不得改封楼主，交由下方明确提示
                detail.posts.iter().find_map(|p| {
                    if p.pid == pid {
                        return Some(p.author.portrait.clone());
                    }
                    p.comments
                        .iter()
                        .find(|c| c.cid == pid)
                        .map(|c| c.author.portrait.clone())
                })
            } else {
                Some(detail.thread.author.portrait.clone())
            }
        } else {
            None
        }
    } else {
        None
    };

    if req.cascade_thread.unwrap_or(false) || req.pid.is_none() {
        state
            .tieba
            .del_thread(&bduss, stoken.as_deref(), req.fid, req.tid)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        state
            .record_audit(
                "user",
                "delete_thread",
                &format!("{}:{}", req.fid, req.tid),
                true,
                "已删除主题帖",
            )
            .await;
    } else if let Some(pid) = req.pid {
        state
            .tieba
            .del_post(&bduss, stoken.as_deref(), req.fid, req.tid, pid)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        state
            .record_audit(
                "user",
                "delete_post",
                &format!("{}:{}:{}", req.fid, req.tid, pid),
                true,
                "已删除回复",
            )
            .await;
    }

    let mut blocked = false;
    let mut block_error: Option<String> = None;
    if let Some(day) = req.also_block_days {
        if !(1..=90).contains(&day) {
            block_error = Some("附加封禁天数必须在 1 至 90 天之间".to_string());
        } else if let Some(portrait) = author_portrait.filter(|p| !p.is_empty()) {
            let block_req = BlockRequest {
                account_id: req.account_id.clone(),
                fids: vec![req.fid],
                target: portrait,
                day,
                reason: req
                    .reason
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "违规删帖并封禁".to_string()),
                flag_mode: Some(LoopBanFlagMode::Auto),
                also_add_loop_ban: Some(false),
                loop_interval_hours: None,
            };
            match state.execute_block_request(&block_req, "user").await {
                Ok(results) => {
                    blocked = results.iter().any(|r| r.ok);
                    if !blocked {
                        block_error = results.first().map(|r| r.message.clone());
                    }
                }
                Err(e) => {
                    block_error = Some(e.to_string());
                }
            }
        } else {
            // CR-14: 无法确定楼层作者时不静默成功，显式回报封禁未执行原因
            block_error = Some("未能在当前页确认目标作者身份，已仅执行删除，未执行封禁".to_string());
        }
    }

    ok_json(json!({
        "ok": true,
        "deleted": true,
        "blocked": blocked,
        "block_error": block_error,
    }))
}

pub async fn recover_content(
    State(state): State<AppState>,
    Json(req): Json<ContentModRequest>,
) -> ApiResult<Value> {
    let (_, bduss, stoken) = state
        .forum_auth_tuple(req.fid, req.account_id.as_deref(), true)
        .await?;
    if let Some(pid) = req.pid {
        state
            .tieba
            .recover_post(&bduss, stoken.as_deref(), req.fid, req.tid, pid)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
    } else {
        state
            .tieba
            .recover_thread(&bduss, stoken.as_deref(), req.fid, req.tid)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    ok_json(json!({ "ok": true, "recovered": true }))
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    pub page: Option<u32>,
    pub fid: Option<i64>,
    pub kind: Option<String>,
}

fn with_x_has_more<T: Serialize>(items: T, has_more: bool) -> Result<Response, ApiError> {
    let mut resp = ok_json(items)?.into_response();
    resp.headers_mut().insert(
        HeaderName::from_static("x-has-more"),
        HeaderValue::from_static(if has_more { "true" } else { "false" }),
    );
    Ok(resp)
}

pub(crate) async fn list_blocks_data(
    state: AppState,
    fid: i64,
    page: u32,
) -> ApiResult<Vec<BanListEntry>> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let mut items = state
        .tieba
        .get_blocks(bduss, stoken, fid, page)
        .await
        .map_err(|e| crate::routes::forums::map_tieba_read_error("读取封禁名单失败", e))?;
    state
        .ban_portraits
        .fill(state.tieba.as_ref(), bduss, &mut items)
        .await;
    ok_json(items)
}

pub async fn list_blocks(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Query(q): Query<PageQuery>,
) -> Result<Response, ApiError> {
    let Json(resp) = list_blocks_data(state, fid, q.page.unwrap_or(1)).await?;
    // 百度 web 端 bawublock 单页上限 20 条
    let has_more = resp.data.len() >= 20;
    let mut http_resp = Json(resp).into_response();
    http_resp.headers_mut().insert(
        HeaderName::from_static("x-has-more"),
        HeaderValue::from_static(if has_more { "true" } else { "false" }),
    );
    Ok(http_resp)
}

pub(crate) async fn list_appeals_data(
    state: AppState,
    fid: i64,
    page: u32,
) -> ApiResult<Vec<UnblockAppeal>> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let items = state
        .tieba
        .get_unblock_appeals(bduss, stoken, fid, page)
        .await
        .map_err(|e| crate::routes::forums::map_tieba_read_error("读取申诉列表失败", e))?;
    ok_json(items)
}

pub async fn list_appeals(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Query(q): Query<PageQuery>,
) -> Result<Response, ApiError> {
    let Json(resp) = list_appeals_data(state, fid, q.page.unwrap_or(1)).await?;
    // 百度申诉接口 appeals_page 使用 rn=50
    let has_more = resp.data.len() >= 50;
    let mut http_resp = Json(resp).into_response();
    http_resp.headers_mut().insert(
        HeaderName::from_static("x-has-more"),
        HeaderValue::from_static(if has_more { "true" } else { "false" }),
    );
    Ok(http_resp)
}

#[derive(Debug, Deserialize)]
pub struct HandleAppealsRequest {
    pub appeal_ids: Vec<i64>,
    pub refuse: bool,
}

#[derive(Debug, Default, Deserialize)]
pub struct RemindersQuery {
    #[serde(default)]
    pub refresh: bool,
}

pub async fn get_reminders(
    State(state): State<AppState>,
    Query(query): Query<RemindersQuery>,
) -> ApiResult<ModerationRemindersSummary> {
    ok_json(state.get_moderation_reminders(query.refresh).await?)
}

pub async fn handle_appeals(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<HandleAppealsRequest>,
) -> ApiResult<Value> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let write_guard = if req.refuse {
        None
    } else {
        Some(state.lock_loop_ban_writes(fid).await)
    };
    // 审核成功后列表会移除对应申诉，须提前取得其用户标识。
    let mut approved_appeals = Vec::new();
    if !req.refuse
        && !req.appeal_ids.is_empty()
        && state
            .store
            .list_loop_bans(Some(fid))
            .await?
            .iter()
            .any(|task| task.status == LoopBanStatus::Active)
    {
        let mut pending: std::collections::HashSet<_> = req.appeal_ids.iter().copied().collect();
        for page in 1..=200 {
            let appeals = state
                .tieba
                .get_unblock_appeals(bduss, stoken, fid, page)
                .await
                .map_err(|e| crate::routes::forums::map_tieba_read_error("读取申诉列表失败", e))?;
            let is_last_page = appeals.len() < 50;
            approved_appeals.extend(
                appeals
                    .into_iter()
                    .filter(|appeal| pending.remove(&appeal.appeal_id)),
            );
            if pending.is_empty() || is_last_page {
                break;
            }
        }
        if !pending.is_empty()
            || approved_appeals.iter().any(|appeal| {
                appeal.user_id <= 0 && crate::state::normalize_portrait(&appeal.portrait).is_empty()
            })
        {
            return Err(ApiError::bad_request(
                "未能核对所选申诉的用户，请刷新申诉列表后重试",
            ));
        }
    }
    state
        .tieba
        .handle_unblock_appeals(bduss, stoken, fid, &req.appeal_ids, req.refuse)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let unblocked_users: Vec<_> = approved_appeals
        .iter()
        .map(|appeal| (appeal.user_id, appeal.portrait.as_str()))
        .collect();
    let paused_tasks = state
        .pause_loop_bans_for_unblocked_users(fid, &unblocked_users)
        .await;
    drop(write_guard);
    if !req.refuse {
        state.read_cache.invalidate_blocks(fid);
    }
    state.invalidate_moderation_reminders_async().await;
    state
        .record_audit(
            "user",
            "handle_appeals",
            &format!("{fid}"),
            true,
            &format!(
                "{} {} 条申诉",
                if req.refuse { "驳回" } else { "通过" },
                req.appeal_ids.len()
            ),
        )
        .await;
    for task in paused_tasks? {
        state.notify_loop_ban_unblock_pause(&task, "user").await;
    }
    ok_json(json!({ "ok": true, "handled": req.appeal_ids.len() }))
}

pub async fn list_bawu_logs(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Query(q): Query<PageQuery>,
) -> Result<Response, ApiError> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let page = q.page.unwrap_or(1);
    let items = if q.kind.as_deref() == Some("user") {
        state
            .tieba
            .get_bawu_userlogs(bduss, stoken, fid, page)
            .await
            .map_err(|e| crate::routes::forums::map_tieba_read_error("读取用户处理日志失败", e))?
    } else {
        state
            .tieba
            .get_bawu_postlogs(bduss, stoken, fid, page)
            .await
            .map_err(|e| crate::routes::forums::map_tieba_read_error("读取帖子处理日志失败", e))?
    };
    // 百度 listPostLog/listUserLog 单页上限 20 条
    let has_more = items.len() >= 20;
    with_x_has_more(items, has_more)
}

#[derive(Debug, Default, Deserialize)]
pub struct KeywordResultsQuery {
    pub page: Option<u32>,
    pub rn: Option<u32>,
    pub item_type: Option<i32>,
    pub keyword: Option<String>,
    pub keywords: Option<String>,
    #[serde(default)]
    pub history: bool,
    pub time_days: Option<u32>,
}

fn push_unique_keyword(out: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "不选择" {
        return;
    }
    if !out.iter().any(|existing| existing == trimmed) {
        out.push(trimmed.to_string());
    }
}

fn parse_keyword_results_raw_query(raw: &str) -> (KeywordResultsQuery, Vec<String>) {
    let mut q = KeywordResultsQuery::default();
    let mut keywords = Vec::new();
    let parsed_url = reqwest::Url::parse(&format!("http://localhost/?{raw}"));
    let pairs: Vec<(String, String)> = parsed_url
        .map(|u| {
            u.query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect()
        })
        .unwrap_or_default();
    for (k, v) in pairs {
        match k.as_str() {
            "page" => q.page = v.parse::<u32>().ok(),
            "rn" => q.rn = v.parse::<u32>().ok(),
            "item_type" => q.item_type = v.parse::<i32>().ok(),
            "history" => {
                q.history = matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                );
            }
            "time_days" => q.time_days = v.parse::<u32>().ok(),
            "keyword" => {
                if q.keyword.is_none() {
                    q.keyword = Some(v.to_string());
                }
                push_unique_keyword(&mut keywords, &v);
            }
            "keywords" | "keywords[]" => {
                for part in v.split(',') {
                    push_unique_keyword(&mut keywords, part);
                }
            }
            _ => {}
        }
    }
    (q, keywords)
}

pub async fn list_keyword_results(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    RawQuery(raw_query): RawQuery,
) -> ApiResult<KeywordIdentifyPage> {
    if fid <= 0 {
        return Err(ApiError::bad_request("无效的贴吧 ID"));
    }
    let (q, mut keywords) = parse_keyword_results_raw_query(raw_query.as_deref().unwrap_or(""));
    let page = q.page.unwrap_or(1).max(1);
    let rn = q.rn.unwrap_or(20).clamp(1, 50);
    let item_type = q.item_type.unwrap_or(0);
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    if q.history && keywords.is_empty() {
        let cfg = state
            .tieba
            .get_keyword_auto_config(fid, bduss, stoken)
            .await
            .map_err(|e| crate::routes::forums::map_tieba_read_error("读取关键词配置失败", e))?;
        if let Some(first) = cfg
            .keywords_list
            .iter()
            .chain(cfg.low_keywords_list.iter())
            .map(|s| s.trim())
            .find(|s| !s.is_empty() && *s != "不选择")
        {
            keywords.push(first.to_string());
        } else {
            return ok_json(KeywordIdentifyPage {
                items: Vec::new(),
                has_more: false,
                total: 0,
                page,
                tbs: None,
            });
        }
    }
    let res = state
        .tieba
        .list_keyword_results(
            fid,
            page,
            rn,
            item_type,
            &keywords,
            q.history,
            q.time_days,
            bduss,
            stoken,
        )
        .await
        .map_err(|e| crate::routes::forums::map_tieba_read_error("读取关键词识别结果失败", e))?;
    ok_json(res)
}

pub async fn get_keyword_config(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
) -> ApiResult<KeywordAutoConfig> {
    if fid <= 0 {
        return Err(ApiError::bad_request("无效的贴吧 ID"));
    }
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let cfg = state
        .tieba
        .get_keyword_auto_config(fid, bduss, stoken)
        .await
        .map_err(|e| crate::routes::forums::map_tieba_read_error("读取关键词配置失败", e))?;
    ok_json(cfg)
}

#[derive(Debug, Deserialize)]
pub struct CommitKeywordResultsRequest {
    pub deal_type: i32,
    pub call_from: Option<i32>,
    pub items: Vec<KeywordCommitItem>,
    pub del_reason: Option<String>,
}

pub async fn commit_keyword_results(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<CommitKeywordResultsRequest>,
) -> ApiResult<Value> {
    if fid <= 0 {
        return Err(ApiError::bad_request("无效的贴吧 ID"));
    }
    if !matches!(req.deal_type, 1..=3) {
        return Err(ApiError::bad_request(
            "deal_type 仅允许 1（忽略/放行）、2（警告）或 3（删除）",
        ));
    }
    let call_from = req.call_from.unwrap_or(1);
    if !matches!(call_from, 1 | 2) {
        return Err(ApiError::bad_request(
            "call_from 仅允许 1（待处理）或 2（历史）",
        ));
    }
    if req.items.is_empty() {
        return Err(ApiError::bad_request("请至少选择一条关键词识别记录"));
    }
    if req.items.len() > 20 {
        return Err(ApiError::bad_request("单次最多处理 20 条关键词识别记录"));
    }
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let del_reason = req
        .del_reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    state
        .tieba
        .commit_keyword_results(
            fid,
            req.deal_type,
            call_from,
            &req.items,
            del_reason,
            bduss,
            stoken,
        )
        .await
        .map_err(|e| crate::routes::forums::map_tieba_read_error("处理关键词识别结果失败", e))?;
    state.invalidate_moderation_reminders_async().await;
    let action_label = match req.deal_type {
        1 => "忽略/放行",
        2 => "警告",
        3 => "删除",
        _ => "处理",
    };
    state
        .record_audit(
            "user",
            "commit_keyword_results",
            &format!("{fid}"),
            true,
            &format!("{action_label} {} 条关键词识别结果", req.items.len()),
        )
        .await;
    ok_json(json!({
        "ok": true,
        "count": req.items.len(),
        "deal_type": req.deal_type,
    }))
}

// -----------------------------------------------------------------------------
// 批量封禁任务
// -----------------------------------------------------------------------------

pub async fn list_batch_jobs(State(state): State<AppState>) -> ApiResult<Vec<BatchBanJob>> {
    ok_json(state.store.list_batch_jobs().await?)
}

#[derive(Debug, Deserialize)]
pub struct ParseBatchRequest {
    pub raw_text: Option<String>,
    pub text: Option<String>,
    pub fid: Option<i64>,
}

pub async fn parse_batch_targets(
    State(state): State<AppState>,
    Json(req): Json<ParseBatchRequest>,
) -> ApiResult<Vec<BatchBanItem>> {
    let raw_text = req.raw_text.or(req.text).unwrap_or_default();
    let mut parsed = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let bawu_portraits: std::collections::HashSet<String> = if let Some(fid) = req.fid {
        state
            .tieba
            .get_bawu_info(fid)
            .await
            .map(|members| members.into_iter().map(|m| m.portrait).collect())
            .unwrap_or_default()
    } else {
        std::collections::HashSet::new()
    };

    let mut seen_portraits = std::collections::HashSet::new();
    for line in raw_text
        .split(['\n', '\r', ',', '，', ';', '；'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !seen.insert(line.to_string()) {
            continue;
        }
        let target_ok = parse_user_target(line).is_ok();
        let mut item = BatchBanItem {
            id: Uuid::new_v4().to_string(),
            raw_input: line.to_string(),
            portrait: String::new(),
            nick_name: String::new(),
            status: if target_ok {
                "pending".to_string()
            } else {
                "failed".to_string()
            },
            error: if target_ok {
                None
            } else {
                Some("无法识别的目标格式".to_string())
            },
        };
        if target_ok {
            match state.build_user_card(line).await {
                Ok(card) if !card.portrait.trim().is_empty() => {
                    if !seen_portraits.insert(card.portrait.clone()) {
                        continue;
                    }
                    item.portrait = card.portrait.clone();
                    item.nick_name = card.nick_name.clone();
                    if card
                        .local_note
                        .as_ref()
                        .is_some_and(crate::state::is_whitelisted_note)
                    {
                        item.status = "skipped_protected".to_string();
                        item.error = Some("白名单保护，已自动跳过".to_string());
                    } else if bawu_portraits.contains(&card.portrait) {
                        item.status = "skipped_protected".to_string();
                        item.error = Some("目标为本吧吧务，已自动跳过".to_string());
                    }
                }
                _ => {
                    item.status = "failed".to_string();
                    item.error = Some("无法解析目标用户信息，已禁用勾选".to_string());
                }
            }
        }
        parsed.push(item);
    }
    ok_json(parsed)
}

#[derive(Debug, Deserialize)]
pub struct CreateBatchJobRequest {
    pub account_id: Option<String>,
    pub fid: i64,
    pub fname: Option<String>,
    pub day: u32,
    pub reason: String,
    #[serde(default)]
    pub items: Option<Vec<BatchBanItem>>,
    #[serde(default)]
    pub targets: Option<Vec<String>>,
}

pub const MAX_BATCH_BAN_ITEMS: usize = 200;

pub async fn create_batch_job(
    State(state): State<AppState>,
    Json(req): Json<CreateBatchJobRequest>,
) -> ApiResult<BatchBanJob> {
    if !(1..=90).contains(&req.day) {
        return Err(ApiError::bad_request("封禁天数必须在 1 至 90 天之间"));
    }
    let mut seen_dedup = std::collections::HashSet::new();
    let items: Vec<BatchBanItem> = if let Some(list) = req.items {
        list.into_iter()
            .filter(|it| !it.raw_input.trim().is_empty() || !it.portrait.trim().is_empty())
            .filter(|it| {
                let key = if !it.portrait.trim().is_empty() {
                    format!("p:{}", it.portrait.trim())
                } else {
                    format!("r:{}", it.raw_input.trim())
                };
                seen_dedup.insert(key)
            })
            .map(|mut it| {
                if it.id.trim().is_empty() {
                    it.id = Uuid::new_v4().to_string();
                }
                if !matches!(it.status.as_str(), "skipped" | "skipped_protected" | "failed") {
                    it.status = "pending".to_string();
                }
                it
            })
            .collect()
    } else {
        req.targets
            .unwrap_or_default()
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .filter(|s| seen_dedup.insert(format!("r:{s}")))
            .map(|raw| BatchBanItem {
                id: Uuid::new_v4().to_string(),
                raw_input: raw,
                portrait: String::new(),
                nick_name: String::new(),
                status: "pending".to_string(),
                error: None,
            })
            .collect()
    };
    if items.is_empty() {
        return Err(ApiError::bad_request("请至少输入一个目标用户"));
    }
    if items.len() > MAX_BATCH_BAN_ITEMS {
        return Err(ApiError::bad_request(format!(
            "单次批量封禁最多支持 {MAX_BATCH_BAN_ITEMS} 个目标，当前共 {} 个",
            items.len()
        )));
    }
    let (acc_id, bduss, stoken) = state
        .forum_auth_tuple(req.fid, req.account_id.as_deref(), true)
        .await?;
    let fname = match req.fname.filter(|s| !s.trim().is_empty()) {
        Some(n) => n,
        None => state
            .resolve_forum_by_fid(req.fid, &bduss, stoken.as_deref())
            .await
            .fname,
    };
    let now = Utc::now();
    let job = BatchBanJob {
        id: Uuid::new_v4().to_string(),
        account_id: acc_id,
        fid: req.fid,
        fname,
        day: req.day,
        reason: req.reason,
        status: BatchJobStatus::Pending,
        total: items.len() as u32,
        completed: 0,
        failed: 0,
        items,
        created_at: now,
        updated_at: now,
    };
    state.store.upsert_batch_job(&job).await?;
    let _ = state.spawn_batch_job(job.id.clone());
    ok_json(job)
}

pub async fn cancel_batch_job(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<BatchBanJob> {
    let mut job = state
        .store
        .get_batch_job(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到批量任务"))?;
    if matches!(
        job.status,
        BatchJobStatus::Completed | BatchJobStatus::PartialFailed | BatchJobStatus::Cancelled
    ) {
        return ok_json(job);
    }
    if let Ok(mut cancelled) = state.cancelled_batch_jobs.lock() {
        cancelled.insert(id.clone());
    }
    job.status = BatchJobStatus::Cancelled;
    job.updated_at = Utc::now();
    state.store.upsert_batch_job(&job).await?;
    state.ws.publish(WsEvent::BatchProgress(job.clone()));
    ok_json(job)
}

pub async fn retry_batch_failed(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<BatchBanJob> {
    let Some(guard) = state.try_acquire_batch_job(&id) else {
        return Err(ApiError::conflict("任务正在执行中，请勿并发重入重试"));
    };
    let mut job = state
        .store
        .get_batch_job(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到批量任务"))?;
    // CR-25: 禁止并发重入重试正在等待或执行中的任务
    if matches!(job.status, BatchJobStatus::Pending | BatchJobStatus::Running) {
        return Err(ApiError::conflict("任务正在执行中，请等待完成后再重试失败项"));
    }
    for item in &mut job.items {
        if item.status == "failed" {
            item.status = "pending".to_string();
            item.error = None;
        }
    }
    job.failed = 0;
    job.status = BatchJobStatus::Pending;
    job.updated_at = Utc::now();
    state.store.upsert_batch_job(&job).await?;
    state.spawn_batch_job_with_guard(job.id.clone(), guard);
    ok_json(job)
}

// -----------------------------------------------------------------------------
// 循环封禁任务
// -----------------------------------------------------------------------------

pub async fn list_loop_bans(
    State(state): State<AppState>,
    Query(q): Query<PageQuery>,
) -> ApiResult<Vec<LoopBanTask>> {
    ok_json(state.store.list_loop_bans(q.fid).await?)
}

pub async fn create_loop_ban(
    State(state): State<AppState>,
    Json(req): Json<CreateLoopBanRequest>,
) -> ApiResult<LoopBanTask> {
    if !(1..=90).contains(&req.day) {
        return Err(ApiError::bad_request("封禁天数必须在 1 至 90 天之间"));
    }
    let (acc_id, bduss, stoken) = state
        .forum_auth_tuple(req.fid, req.account_id.as_deref(), true)
        .await?;
    let forum = state
        .resolve_forum_by_fid(req.fid, &bduss, stoken.as_deref())
        .await;
    let user = state
        .tieba
        .resolve_user(&req.target, &bduss)
        .await
        .map_err(|e| ApiError::bad_request(format!("未找到目标用户：{e}")))?;
    let interval_hours = req.interval_hours.unwrap_or(if req.day >= 90 {
        2112
    } else if req.day >= 30 {
        696
    } else if req.day >= 10 {
        216
    } else if req.day >= 3 {
        66
    } else {
        22
    });
    if !(1..=8760).contains(&interval_hours) {
        return Err(ApiError::bad_request("间隔小时数必须在 1 至 8760 之间"));
    }
    if let Some(tr) = req.total_rounds
        && !(1..=1000).contains(&tr)
    {
        return Err(ApiError::bad_request("总轮次必须在 1 至 1000 之间"));
    }
    if let Some(reason) = state
        .protected_target_reason(req.fid, &user.portrait, user.user_id)
        .await?
    {
        return Err(ApiError::forbidden(reason));
    }
    // GAP-03 / GAP-05: 阻止同一 (account_id, fid, portrait) 创建重复活跃循封任务
    if state
        .find_active_loop_ban(&acc_id, req.fid, &user.portrait)
        .await?
        .is_some()
    {
        return Err(ApiError::bad_request(
            "该用户在此贴吧已存在运行中的循环封禁任务，请直接编辑原任务",
        ));
    }
    let now = Utc::now();
    let run_immediately = req.run_immediately.unwrap_or(false);
    let task = LoopBanTask {
        id: Uuid::new_v4().to_string(),
        account_id: acc_id,
        fid: req.fid,
        fname: forum.fname,
        portrait: user.portrait,
        user_id: user.user_id,
        nick_name: user.nick_name,
        day: req.day,
        interval_hours: interval_hours.max(1),
        reason: req.reason,
        total_rounds: req.total_rounds,
        executed_rounds: 0,
        status: LoopBanStatus::Active,
        last_run_at: None,
        next_run_at: if run_immediately {
            now
        } else {
            crate::state::checked_next_run_at(now, interval_hours)
                .map_err(|e| ApiError::bad_request(e.to_string()))?
        },
        last_error: None,
        consecutive_failures: 0,
        created_at: now,
        updated_at: now,
    };
    state.store.upsert_loop_ban(&task).await?;
    // GAP-03: 尊重 run_immediately 立即执行首轮封禁
    let saved_task = if run_immediately {
        match state.run_loop_ban_task(&task.id).await {
            Ok(updated) => updated,
            Err(_) => state
                .store
                .get_loop_ban(&task.id)
                .await?
                .unwrap_or(task),
        }
    } else {
        state.loop_ban_notify.notify_one();
        task
    };
    state
        .user_card_cache
        .invalidate_user(&saved_task.portrait, (saved_task.user_id > 0).then_some(saved_task.user_id));
    ok_json(saved_task)
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

#[derive(Debug, Deserialize)]
pub struct PatchLoopBanRequest {
    pub status: Option<LoopBanStatus>,
    pub interval_hours: Option<u32>,
    pub day: Option<u32>,
    pub reason: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub total_rounds: Option<Option<u32>>,
}

pub async fn patch_loop_ban(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<PatchLoopBanRequest>,
) -> ApiResult<LoopBanTask> {
    if let Some(d) = req.day
        && !(1..=90).contains(&d)
    {
        return Err(ApiError::bad_request("封禁天数必须在 1 至 90 天之间"));
    }
    let validated_interval = if let Some(ih) = req.interval_hours {
        if !(1..=8760).contains(&ih) {
            return Err(ApiError::bad_request("间隔小时数必须在 1 至 8760 之间"));
        }
        Some(ih)
    } else {
        None
    };
    if let Some(Some(tr)) = req.total_rounds
        && !(1..=1000).contains(&tr)
    {
        return Err(ApiError::bad_request("总轮次必须在 1 至 1000 之间"));
    }
    let reset_failures = req.status == Some(LoopBanStatus::Active);
    // R3-P1-14: 仅更新请求实际修改的字段，避免整行覆盖后台执行器刚推进的 executed_rounds/next_run_at/last_error
    let task = state
        .store
        .patch_loop_ban_fields(
            &id,
            req.status,
            reset_failures,
            req.day,
            validated_interval,
            req.reason.as_deref(),
            req.total_rounds,
            None,
        )
        .await?
        .ok_or_else(|| ApiError::not_found("未找到循环封禁任务"))?;
    if reset_failures {
        state.loop_ban_notify.notify_one();
    }
    state
        .user_card_cache
        .invalidate_user(&task.portrait, (task.user_id > 0).then_some(task.user_id));
    ok_json(task)
}

pub async fn delete_loop_ban(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let existing = state.store.get_loop_ban(&id).await?;
    let deleted = state.store.delete_loop_ban(&id).await?;
    if deleted && let Some(task) = existing {
        state
            .user_card_cache
            .invalidate_user(&task.portrait, (task.user_id > 0).then_some(task.user_id));
    }
    ok_json(json!({ "deleted": deleted }))
}

pub async fn run_loop_ban_now(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<LoopBanTask> {
    let task = state.run_loop_ban_task(&id).await?;
    state
        .user_card_cache
        .invalidate_user(&task.portrait, (task.user_id > 0).then_some(task.user_id));
    ok_json(task)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::http::StatusCode;
    use reqwest::Client;
    use serde_json::{Value, json};
    use tieba_prime_tieba::{CachedTiebaGateway, FixtureTiebaClient};

    use crate::ServerConfig;
    use crate::routes::build_router;
    use crate::state::AppState;

    async fn spawn_fixture_server() -> (String, Client, tokio::task::JoinHandle<()>) {
        let cfg = ServerConfig {
            host: "127.0.0.1".to_string(),
            local_token: None,
            fixture_mode: true,
            database_url: "sqlite::memory:".to_string(),
            ..Default::default()
        };
        let mut state = AppState::init(cfg).await.expect("init fixture state");
        let cached = Arc::new(CachedTiebaGateway::new(Arc::new(
            FixtureTiebaClient::default(),
        )));
        state.read_cache = cached.clone();
        state.tieba = cached;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr");
        let router = build_router(state);
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (format!("http://{addr}"), Client::new(), handle)
    }

    fn sample_commit_item(thread_id: i64) -> Value {
        json!({
            "item_type": 1,
            "thread_id": thread_id,
            "post_id": thread_id * 10,
            "sub_post_id": 0,
            "keywords": ["广告"],
        })
    }

    #[tokio::test]
    async fn keyword_results_pending_history_and_config_queries_work() {
        let (base, client, handle) = spawn_fixture_server().await;

        // 待处理列表（默认 page=1, rn=20, item_type=0, history=false）
        let resp = client
            .get(format!("{base}/api/forums/1001/keyword-results"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["data"]["page"], 1);
        assert_eq!(body["data"]["tbs"], "fixture-tbs");
        assert!(body["data"]["items"].is_array());
        assert_eq!(body["data"]["total"], 0);

        // 历史记录查询 + 参数边界钳制（page=0 -> 1, rn=99 -> 50）
        let resp = client
            .get(format!(
                "{base}/api/forums/1001/keyword-results?page=0&rn=99&item_type=2&keyword=%20%E5%B9%BF%E5%91%8A%20&history=true"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["data"]["page"], 1);
        assert!(body["data"]["items"].is_array());

        // 自动管理关键词配置查询
        let resp = client
            .get(format!("{base}/api/forums/1001/keyword-config"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["data"]["keywords_list"], json!(["广告", "代练"]));
        assert_eq!(body["data"]["low_keywords_list"], json!(["低危词"]));

        // 非法 fid 返回 400
        let resp = client
            .get(format!("{base}/api/forums/0/keyword-results"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        let resp = client
            .get(format!("{base}/api/forums/-1/keyword-config"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        handle.abort();
    }

    #[tokio::test]
    async fn keyword_results_commit_validates_payload_and_invalidates_reminders() {
        let (base, client, handle) = spawn_fixture_server().await;

        // 预热吧务提醒缓存
        let r1: Value = client
            .get(format!("{base}/api/moderation/reminders"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r1["data"]["cached"], false);
        let r2: Value = client
            .get(format!("{base}/api/moderation/reminders"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r2["data"]["cached"], true);

        // 非法 deal_type 返回 400
        for bad_deal in [0, 4, -1] {
            let resp = client
                .post(format!("{base}/api/forums/1001/keyword-results/commit"))
                .json(&json!({
                    "deal_type": bad_deal,
                    "items": [sample_commit_item(1)],
                }))
                .send()
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "deal_type={bad_deal} should return 400"
            );
        }

        // 非法 call_from 返回 400
        for bad_call_from in [0, 3] {
            let resp = client
                .post(format!("{base}/api/forums/1001/keyword-results/commit"))
                .json(&json!({
                    "deal_type": 1,
                    "call_from": bad_call_from,
                    "items": [sample_commit_item(1)],
                }))
                .send()
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "call_from={bad_call_from} should return 400"
            );
        }

        // 空 items 返回 400
        let resp = client
            .post(format!("{base}/api/forums/1001/keyword-results/commit"))
            .json(&json!({
                "deal_type": 1,
                "items": [],
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // 超过 20 条返回 400
        let too_many: Vec<Value> = (1..=21).map(sample_commit_item).collect();
        let resp = client
            .post(format!("{base}/api/forums/1001/keyword-results/commit"))
            .json(&json!({
                "deal_type": 3,
                "items": too_many,
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // 非法 fid 返回 400
        let resp = client
            .post(format!("{base}/api/forums/0/keyword-results/commit"))
            .json(&json!({
                "deal_type": 1,
                "items": [sample_commit_item(1)],
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // 合法提交（恰好 2 条，默认 call_from=1，带 del_reason）
        let resp = client
            .post(format!("{base}/api/forums/1001/keyword-results/commit"))
            .json(&json!({
                "deal_type": 3,
                "items": [sample_commit_item(101), sample_commit_item(102)],
                "del_reason": "  广告引流  ",
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["data"]["ok"], true);
        assert_eq!(body["data"]["count"], 2);
        assert_eq!(body["data"]["deal_type"], 3);

        // 确认提交后吧务提醒缓存已失效
        let r3: Value = client
            .get(format!("{base}/api/moderation/reminders"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r3["data"]["cached"], false);

        handle.abort();
    }

    #[tokio::test]
    async fn keyword_history_defaults_to_config_keyword_and_handles_empty_config() {
        use std::sync::Arc;
        use async_trait::async_trait;
        use axum::extract::{Path, RawQuery, State};
        use tieba_prime_domain::BawuRole;
        use tieba_prime_tieba::{
            CachedTiebaGateway, FixtureTiebaClient, KeywordAutoConfig, KeywordIdentifyPage,
            Result as TiebaResult, TiebaGateway,
        };

        struct RecordingKeywordGateway {
            inner: FixtureTiebaClient,
            cfg: KeywordAutoConfig,
            seen_keywords: std::sync::Mutex<Vec<Vec<String>>>,
            seen_days: std::sync::Mutex<Vec<Option<u32>>>,
        }

        #[async_trait]
        impl TiebaGateway for RecordingKeywordGateway {
            async fn get_self_info(
                &self,
                bduss: &str,
                stoken: Option<&str>,
            ) -> TiebaResult<tieba_prime_tieba::SelfInfo> {
                self.inner.get_self_info(bduss, stoken).await
            }
            async fn qr_login_start(
                &self,
            ) -> TiebaResult<tieba_prime_domain::QrLoginSession> {
                self.inner.qr_login_start().await
            }
            async fn qr_login_poll(
                &self,
                sign: &str,
            ) -> TiebaResult<tieba_prime_tieba::QrLoginPoll> {
                self.inner.qr_login_poll(sign).await
            }
            async fn resolve_forum(
                &self,
                fname: &str,
                bduss: &str,
                stoken: Option<&str>,
            ) -> TiebaResult<tieba_prime_domain::Forum> {
                self.inner.resolve_forum(fname, bduss, stoken).await
            }
            async fn get_follow_forums(
                &self,
                bduss: &str,
            ) -> TiebaResult<Vec<tieba_prime_domain::Forum>> {
                self.inner.get_follow_forums(bduss).await
            }
            async fn get_bawu_info(
                &self,
                fid: i64,
            ) -> TiebaResult<Vec<tieba_prime_tieba::BawuMember>> {
                self.inner.get_bawu_info(fid).await
            }
            async fn get_threads(
                &self,
                fid: i64,
                fname: &str,
                page: u32,
                sort: i32,
                bduss: &str,
            ) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::ThreadSummary>> {
                self.inner.get_threads(fid, fname, page, sort, bduss).await
            }
            async fn get_posts(
                &self,
                tid: i64,
                page: u32,
                lz_only: bool,
                bduss: &str,
            ) -> TiebaResult<tieba_prime_domain::ThreadDetail> {
                self.inner.get_posts(tid, page, lz_only, bduss).await
            }
            async fn get_comments(
                &self,
                tid: i64,
                pid: i64,
                page: u32,
                bduss: &str,
            ) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::CommentItem>> {
                self.inner.get_comments(tid, pid, page, bduss).await
            }
            async fn resolve_user(
                &self,
                query: &str,
                bduss: &str,
            ) -> TiebaResult<tieba_prime_domain::UserCard> {
                self.inner.resolve_user(query, bduss).await
            }
            async fn get_user_posts(
                &self,
                portrait_or_uid: &str,
                page: u32,
                bduss: &str,
            ) -> TiebaResult<Vec<tieba_prime_domain::ContentSnapshot>> {
                self.inner.get_user_posts(portrait_or_uid, page, bduss).await
            }
            async fn block(
                &self,
                bduss: &str,
                fid: i64,
                fname: &str,
                portrait: &str,
                day: u32,
                reason: &str,
                flag_mode: tieba_prime_domain::LoopBanFlagMode,
            ) -> TiebaResult<()> {
                self.inner
                    .block(bduss, fid, fname, portrait, day, reason, flag_mode)
                    .await
            }
            async fn unblock(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                user_id: i64,
                portrait: &str,
            ) -> TiebaResult<()> {
                self.inner.unblock(bduss, stoken, fid, user_id, portrait).await
            }
            async fn get_blocks(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                page: u32,
            ) -> TiebaResult<Vec<tieba_prime_domain::BanListEntry>> {
                self.inner.get_blocks(bduss, stoken, fid, page).await
            }
            async fn del_thread(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                tid: i64,
            ) -> TiebaResult<()> {
                self.inner.del_thread(bduss, stoken, fid, tid).await
            }
            async fn del_post(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                tid: i64,
                pid: i64,
            ) -> TiebaResult<()> {
                self.inner.del_post(bduss, stoken, fid, tid, pid).await
            }
            async fn recover_thread(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                tid: i64,
            ) -> TiebaResult<()> {
                self.inner.recover_thread(bduss, stoken, fid, tid).await
            }
            async fn recover_post(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                tid: i64,
                pid: i64,
            ) -> TiebaResult<()> {
                self.inner.recover_post(bduss, stoken, fid, tid, pid).await
            }
            async fn get_unblock_appeals(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                page: u32,
            ) -> TiebaResult<Vec<tieba_prime_domain::UnblockAppeal>> {
                self.inner.get_unblock_appeals(bduss, stoken, fid, page).await
            }
            async fn handle_unblock_appeals(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                appeal_ids: &[i64],
                refuse: bool,
            ) -> TiebaResult<()> {
                self.inner
                    .handle_unblock_appeals(bduss, stoken, fid, appeal_ids, refuse)
                    .await
            }
            async fn get_bawu_postlogs(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                page: u32,
            ) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> {
                self.inner.get_bawu_postlogs(bduss, stoken, fid, page).await
            }
            async fn get_bawu_userlogs(
                &self,
                bduss: &str,
                stoken: Option<&str>,
                fid: i64,
                page: u32,
            ) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> {
                self.inner.get_bawu_userlogs(bduss, stoken, fid, page).await
            }

            async fn get_keyword_auto_config(
                &self,
                _fid: i64,
                _auth_bduss: &str,
                _auth_stoken: Option<&str>,
            ) -> TiebaResult<KeywordAutoConfig> {
                Ok(self.cfg.clone())
            }

            async fn list_keyword_results(
                &self,
                _fid: i64,
                page: u32,
                _rn: u32,
                _item_type: i32,
                keywords: &[String],
                _history: bool,
                time_days: Option<u32>,
                _auth_bduss: &str,
                _auth_stoken: Option<&str>,
            ) -> TiebaResult<KeywordIdentifyPage> {
                self.seen_keywords.lock().unwrap().push(keywords.to_vec());
                self.seen_days.lock().unwrap().push(time_days);
                Ok(KeywordIdentifyPage {
                    items: Vec::new(),
                    has_more: false,
                    total: 0,
                    page,
                    tbs: None,
                })
            }
        }

        let make_state = |cfg: KeywordAutoConfig| async move {
            let server_cfg = ServerConfig {
                host: "127.0.0.1".to_string(),
                local_token: None,
                fixture_mode: true,
                database_url: "sqlite::memory:".to_string(),
                ..Default::default()
            };
            let mut state = AppState::init(server_cfg).await.unwrap();
            let acc = state.store.list_accounts().await.unwrap().into_iter().next().unwrap();
            let mut forum = state.store.get_forum(1001).await.unwrap().unwrap();
            forum.bawu_role = BawuRole::Admin;
            forum.mod_check_status = tieba_prime_domain::ModCheckStatus::Confirmed;
            forum.managed_by_account_id = Some(acc.id);
            state.store.upsert_forum(&forum).await.unwrap();
            let raw = Arc::new(RecordingKeywordGateway {
                inner: FixtureTiebaClient::default(),
                cfg,
                seen_keywords: std::sync::Mutex::default(),
                seen_days: std::sync::Mutex::default(),
            });
            let gw = Arc::new(CachedTiebaGateway::new(raw.clone()));
            state.read_cache = gw.clone();
            state.tieba = gw;
            (state, raw)
        };

        // 1) 未传 keyword 时自动选用 keywords_list[0]，并透传 time_days 与多关键词
        let (state1, raw1) = make_state(KeywordAutoConfig {
            keywords_list: vec!["首发词".into(), "次词".into()],
            low_keywords_list: vec!["低危词".into()],
        })
        .await;
        let resp1 = super::list_keyword_results(
            State(state1.clone()),
            Path(1001),
            RawQuery(Some("history=true&time_days=30".into())),
        )
        .await
        .unwrap();
        assert_eq!(resp1.0.data.total, 0);
        assert_eq!(
            raw1.seen_keywords.lock().unwrap().as_slice(),
            &[vec!["首发词".to_string()]]
        );
        assert_eq!(raw1.seen_days.lock().unwrap().as_slice(), &[Some(30)]);

        let _ = super::list_keyword_results(
            State(state1),
            Path(1001),
            RawQuery(Some("history=true&keywords=甲&keywords[]=乙".into())),
        )
        .await
        .unwrap();
        assert_eq!(
            raw1.seen_keywords.lock().unwrap()[1],
            vec!["甲".to_string(), "乙".to_string()]
        );

        // 2) 词库彻底为空时直接返回 200 空结果，绝不调上游历史接口撞 110003
        let (state2, raw2) = make_state(KeywordAutoConfig::default()).await;
        let resp2 = super::list_keyword_results(
            State(state2),
            Path(1001),
            RawQuery(Some("history=true".into())),
        )
        .await
        .unwrap();
        assert_eq!(resp2.0.data.items.len(), 0);
        assert_eq!(resp2.0.data.total, 0);
        assert!(raw2.seen_keywords.lock().unwrap().is_empty());
    }
}
