use std::collections::HashSet;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::Deserialize;
use tieba_prime_domain::*;
use tieba_prime_tieba::Page;

use crate::ops::BatchPlanPayload;
use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

use super::{
    MAX_BATCH_CONSECUTIVE_ERRORS, MAX_BLACKLIST_SCAN_PAGES, MAX_PURGE_ITEMS_PER_BATCH,
    MAX_PURGE_SCAN_PAGES, MAX_RECYCLE_RECOVER_BATCH,
};

pub async fn set_thread_good(
    State(state): State<AppState>,
    Path((fid, tid)): Path<(i64, i64)>,
    Json(req): Json<ThreadModFlagRequest>,
) -> ApiResult<serde_json::Value> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Admin).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    state
        .tieba
        .set_thread_good(bduss, stoken, fid, &ctx.forum.fname, tid, req.cancel)
        .await
        .map_err(|e| ApiError::bad_gateway(format!("加精操作失败：{e}")))?;
    state.tieba.invalidate_forum_cache(fid);
    state
        .record_audit(
            "user",
            if req.cancel { "ungood_thread" } else { "good_thread" },
            &format!("{fid}:{tid}"),
            true,
            if req.cancel { "已取消加精" } else { "已设为精华" },
        )
        .await;
    ok_json(serde_json::json!({ "ok": true, "fid": fid, "tid": tid, "cancel": req.cancel }))
}

pub async fn set_thread_top(
    State(state): State<AppState>,
    Path((fid, tid)): Path<(i64, i64)>,
    Json(req): Json<ThreadModFlagRequest>,
) -> ApiResult<serde_json::Value> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Admin).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    state
        .tieba
        .set_thread_top(bduss, stoken, fid, &ctx.forum.fname, tid, req.cancel)
        .await
        .map_err(|e| ApiError::bad_gateway(format!("置顶操作失败：{e}")))?;
    state.tieba.invalidate_forum_cache(fid);
    state
        .record_audit(
            "user",
            if req.cancel { "untop_thread" } else { "top_thread" },
            &format!("{fid}:{tid}"),
            true,
            if req.cancel { "已取消置顶" } else { "已设为置顶" },
        )
        .await;
    ok_json(serde_json::json!({ "ok": true, "fid": fid, "tid": tid, "cancel": req.cancel }))
}

#[derive(Debug, Default, Deserialize)]
pub struct SimplePageQuery {
    pub page: Option<u32>,
}

pub async fn get_recycle_bin(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Query(q): Query<SimplePageQuery>,
) -> ApiResult<Page<RecycleBinItem>> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let page = state
        .tieba
        .get_recycle_bin(bduss, stoken, fid, q.page.unwrap_or(1).max(1))
        .await
        .map_err(|e| crate::routes::forums::map_tieba_read_error("读取回收站失败", e))?;
    ok_json(page)
}

pub async fn recover_recycle_bin(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<RecycleBinRecoverRequest>,
) -> ApiResult<RecycleBinRecoverResponse> {
    if req.items.is_empty() {
        return Err(ApiError::bad_request("请选择至少一条要恢复的帖子"));
    }
    if req.items.len() > MAX_RECYCLE_RECOVER_BATCH {
        return Err(ApiError::bad_request(format!(
            "单次最多恢复 {MAX_RECYCLE_RECOVER_BATCH} 条记录，请分批提交"
        )));
    }
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let mut succeeded = 0u32;
    let mut failed = 0u32;
    let mut consec_err = 0usize;
    let mut stopped_reason: Option<String> = None;
    let mut results = Vec::with_capacity(req.items.len());
    for item in req.items {
        let res = if let Some(pid) = item.pid {
            state
                .tieba
                .recover_post(bduss, stoken, fid, item.tid, pid)
                .await
        } else {
            state.tieba.recover_thread(bduss, stoken, fid, item.tid).await
        };
        match res {
            Ok(()) => {
                succeeded += 1;
                consec_err = 0;
                results.push(RecycleBinRecoverItemResult {
                    tid: item.tid,
                    pid: item.pid,
                    ok: true,
                    message: "已恢复".to_string(),
                });
            }
            Err(err) => {
                failed += 1;
                consec_err += 1;
                let msg = format!("{err}");
                let hit_breaker =
                    err.is_rate_limited_or_risk() || consec_err >= MAX_BATCH_CONSECUTIVE_ERRORS;
                results.push(RecycleBinRecoverItemResult {
                    tid: item.tid,
                    pid: item.pid,
                    ok: false,
                    message: msg.clone(),
                });
                if hit_breaker {
                    stopped_reason = Some(msg);
                    break;
                }
            }
        }
    }
    state.tieba.invalidate_forum_cache(fid);
    let audit_msg = match &stopped_reason {
        Some(reason) => {
            format!("恢复中止（风控或连续异常）：成功 {succeeded} 条，失败 {failed} 条；原因：{reason}")
        }
        None => format!("恢复完成：成功 {succeeded} 条，失败 {failed} 条"),
    };
    state
        .record_audit(
            "user",
            "recover_recycle_bin",
            &format!("{fid}"),
            failed == 0 && stopped_reason.is_none(),
            &audit_msg,
        )
        .await;
    ok_json(RecycleBinRecoverResponse {
        total: succeeded + failed,
        succeeded,
        failed,
        results,
    })
}

pub async fn get_forum_blacklist(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Query(q): Query<SimplePageQuery>,
) -> ApiResult<Page<ForumBlacklistEntry>> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let list = state
        .tieba
        .get_blacklist(bduss, stoken, fid, q.page.unwrap_or(1).max(1))
        .await
        .map_err(|e| crate::routes::forums::map_tieba_read_error("读取贴吧黑名单失败", e))?;
    ok_json(list)
}

pub async fn add_forum_blacklist(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<ForumBlacklistModifyRequest>,
) -> ApiResult<serde_json::Value> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let (uid, portrait) = resolve_target_identity(&state, bduss, &req).await?;
    // D3-04: 拒绝将自己账号或本地白名单用户加入黑名单
    let norm_portrait = crate::state::normalize_portrait(&portrait);
    let identities = state.store.list_account_identities().await?;
    let is_self = identities.iter().any(|(acc_portrait, acc_uid)| {
        let acc_p = crate::state::normalize_portrait(acc_portrait);
        (!norm_portrait.is_empty() && !acc_p.is_empty() && acc_p == norm_portrait)
            || (uid > 0 && *acc_uid > 0 && *acc_uid == uid)
    });
    if is_self {
        return Err(ApiError::bad_request("不能将自己的账号加入黑名单"));
    }
    if !norm_portrait.is_empty()
        && state
            .store
            .get_user_note(&norm_portrait)
            .await?
            .is_some_and(|n| {
                n.is_whitelisted
                    || n.tags
                        .iter()
                        .any(|tag| tag == "白名单" || tag == "whitelist")
            })
    {
        return Err(ApiError::bad_request(
            "目标用户位于本地保护白名单中，不能加入黑名单",
        ));
    }
    // 禁止将自己或本吧吧务加入黑名单（fail-closed）
    if portrait == ctx.account.account.portrait || (uid > 0 && uid == ctx.account.account.user_id) {
        return Err(ApiError::forbidden("不能将当前管理账号加入黑名单"));
    }
    let bawu = state
        .tieba
        .get_bawu_info(fid)
        .await
        .map_err(|e| ApiError::bad_gateway(format!("核验本吧吧务名单失败，已安全中止：{e}")))?;
    if bawu.iter().any(|m| {
        (!portrait.is_empty() && m.portrait == portrait) || (uid > 0 && m.user_id == uid)
    }) {
        return Err(ApiError::forbidden("不能将本吧吧务团队成员加入黑名单"));
    }
    state
        .tieba
        .add_blacklist(bduss, stoken, fid, uid, &portrait)
        .await
        .map_err(|e| ApiError::bad_gateway(format!("加入黑名单失败：{e}")))?;
    state.tieba.invalidate_forum_cache(fid);
    state
        .record_audit("user", "add_blacklist", &format!("{fid}:{portrait}"), true, "已加入贴吧黑名单")
        .await;
    ok_json(serde_json::json!({ "ok": true, "fid": fid, "portrait": portrait, "user_id": uid }))
}

pub async fn remove_forum_blacklist(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<ForumBlacklistModifyRequest>,
) -> ApiResult<serde_json::Value> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, stoken) = ctx.auth_tuple();
    let (uid, portrait) = resolve_target_identity(&state, bduss, &req).await?;
    state
        .tieba
        .remove_blacklist(bduss, stoken, fid, uid, &portrait)
        .await
        .map_err(|e| ApiError::bad_gateway(format!("移出黑名单失败：{e}")))?;
    state.tieba.invalidate_forum_cache(fid);
    state
        .record_audit("user", "remove_blacklist", &format!("{fid}:{portrait}"), true, "已移出贴吧黑名单")
        .await;
    ok_json(serde_json::json!({ "ok": true, "fid": fid, "portrait": portrait, "user_id": uid }))
}

async fn resolve_target_identity(
    state: &AppState,
    bduss: &str,
    req: &ForumBlacklistModifyRequest,
) -> Result<(i64, String), ApiError> {
    if let (Some(uid), Some(p)) = (req.user_id, req.portrait.as_deref())
        && uid > 0
        && !p.trim().is_empty()
    {
        return Ok((uid, p.trim().to_string()));
    }
    let q = req
        .portrait
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&req.target);
    let card = state
        .tieba
        .resolve_user(q, bduss)
        .await
        .map_err(|e| ApiError::not_found(format!("未找到目标用户：{e}")))?;
    Ok((card.user_id, card.portrait))
}

pub async fn preview_blacklist_sync(
    State(state): State<AppState>,
    Json(req): Json<BlacklistSyncPreviewRequest>,
) -> ApiResult<BlacklistSyncPreviewResponse> {
    if req.target_fids.is_empty() {
        return Err(ApiError::bad_request("请选择至少一个目标贴吧"));
    }
    let src_ctx = state.forum_mod_auth(req.source_fid, BawuRole::Manager).await?;
    let (src_bduss, src_stoken) = src_ctx.auth_tuple();
    let mut src_entries = Vec::new();
    let mut src_seen = HashSet::new();
    for page in 1..=MAX_BLACKLIST_SCAN_PAGES {
        let src_page = state
            .tieba
            .get_blacklist(src_bduss, src_stoken, req.source_fid, page)
            .await
            .map_err(|e| ApiError::bad_gateway(format!("读取源吧黑名单失败（第 {page} 页）：{e}")))?;
        let has_more = src_page.has_more;
        if src_page.items.is_empty() {
            break;
        }
        for entry in src_page.items {
            if src_seen.insert(entry.portrait.clone()) {
                src_entries.push(entry);
            }
        }
        if !has_more {
            break;
        }
    }
    let mut diffs = Vec::new();
    let mut plan_targets = Vec::new();
    for tfid in req.target_fids {
        if tfid == req.source_fid {
            continue;
        }
        let tgt_ctx = match state.forum_mod_auth(tfid, BawuRole::Manager).await {
            Ok(c) => c,
            Err(e) => {
                diffs.push(BlacklistSyncTargetDiff {
                    target_fid: tfid,
                    target_fname: String::new(),
                    to_add: Vec::new(),
                    skipped_existing: 0,
                    skipped_exempt: 0,
                    error: Some(e.message),
                });
                continue;
            }
        };
        let (tb, ts) = tgt_ctx.auth_tuple();
        let mut existing_set: HashSet<String> = HashSet::new();
        for page in 1..=MAX_BLACKLIST_SCAN_PAGES {
            match state.tieba.get_blacklist(tb, ts, tfid, page).await {
                Ok(p) => {
                    let has_more = p.has_more;
                    if p.items.is_empty() {
                        break;
                    }
                    for e in p.items {
                        existing_set.insert(e.portrait);
                    }
                    if !has_more {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let bawu_res = state.tieba.get_bawu_info(tfid).await;
        let Ok(bawu_list) = bawu_res else {
            diffs.push(BlacklistSyncTargetDiff {
                target_fid: tfid,
                target_fname: tgt_ctx.forum.fname,
                to_add: Vec::new(),
                skipped_existing: 0,
                skipped_exempt: 0,
                error: Some("无法核验目标吧吧务名单，已安全跳过".to_string()),
            });
            continue;
        };
        let mut to_add = Vec::new();
        let mut skipped_existing = 0u32;
        let mut skipped_exempt = 0u32;
        for entry in &src_entries {
            if existing_set.contains(&entry.portrait) {
                skipped_existing += 1;
                continue;
            }
            let is_self = entry.portrait == tgt_ctx.account.account.portrait
                || (entry.user_id > 0 && entry.user_id == tgt_ctx.account.account.user_id);
            let entry_norm_p = crate::state::normalize_portrait(&entry.portrait);
            let is_bawu = bawu_list.iter().any(|m| {
                (!entry_norm_p.is_empty()
                    && crate::state::normalize_portrait(&m.portrait) == entry_norm_p)
                    || (entry.user_id > 0 && m.user_id == entry.user_id)
            });
            let is_whitelisted = if entry_norm_p.is_empty() {
                false
            } else {
                match state.store.get_user_note(&entry_norm_p).await {
                    Ok(Some(n)) => crate::state::is_whitelisted_note(&n),
                    Ok(None) => false,
                    Err(e) => {
                        tracing::error!(error = %e, "查询用户白名单状态失败，按安全策略拒绝生成黑名单同步计划");
                        return Err(ApiError::internal("读取本地白名单状态失败，请稍后重试"));
                    }
                }
            };
            if is_self || is_bawu || is_whitelisted {
                skipped_exempt += 1;
                continue;
            }
            to_add.push(entry.clone());
        }
        plan_targets.push((tfid, tgt_ctx.forum.fname.clone(), to_add.clone()));
        diffs.push(BlacklistSyncTargetDiff {
            target_fid: tfid,
            target_fname: tgt_ctx.forum.fname,
            to_add,
            skipped_existing,
            skipped_exempt,
            error: None,
        });
    }
    let (plan_id, expires_at) = state.batch_plans.insert(BatchPlanPayload::BlacklistSync {
        source_fid: req.source_fid,
        account_id: src_ctx.account.account.id,
        targets: plan_targets,
    });
    ok_json(BlacklistSyncPreviewResponse {
        plan_id,
        source_fid: req.source_fid,
        source_fname: src_ctx.forum.fname,
        source_count: src_entries.len() as u32,
        targets: diffs,
        expires_at,
    })
}

pub async fn execute_blacklist_sync(
    State(state): State<AppState>,
    Json(req): Json<BlacklistSyncExecuteRequest>,
) -> ApiResult<Vec<BlacklistSyncExecuteResult>> {
    let Some(BatchPlanPayload::BlacklistSync { targets, .. }) =
        state.batch_plans.consume(&req.plan_id)
    else {
        return Err(ApiError::bad_request("同步计划已过期或已使用，请重新预览"));
    };
    let mut results = Vec::new();
    for (tfid, tfname, entries) in targets {
        let Ok(ctx) = state.forum_mod_auth(tfid, BawuRole::Manager).await else {
            results.push(BlacklistSyncExecuteResult {
                plan_id: req.plan_id.clone(),
                target_fid: tfid,
                target_fname: tfname,
                added: 0,
                failed: 0,
                skipped: entries.len() as u32,
                stopped_reason: Some("目标吧吧务权限已变更".to_string()),
            });
            continue;
        };
        let (bduss, stoken) = ctx.auth_tuple();
        // 执行前再次实时核验吧务名单（fail-closed）：失败立即中止该吧同步
        let Ok(bawu_list) = state.tieba.get_bawu_info(tfid).await else {
            results.push(BlacklistSyncExecuteResult {
                plan_id: req.plan_id.clone(),
                target_fid: tfid,
                target_fname: tfname,
                added: 0,
                failed: 0,
                skipped: entries.len() as u32,
                stopped_reason: Some("无法核验目标吧最新吧务名单，已安全中止".to_string()),
            });
            continue;
        };
        let mut added = 0u32;
        let mut failed = 0u32;
        let mut skipped = 0u32;
        let mut consec_err = 0usize;
        let mut stopped_reason = None;
        for entry in entries {
            let is_self = entry.portrait == ctx.account.account.portrait
                || (entry.user_id > 0 && entry.user_id == ctx.account.account.user_id);
            let entry_norm_p = crate::state::normalize_portrait(&entry.portrait);
            let is_bawu = bawu_list.iter().any(|m| {
                (!entry_norm_p.is_empty()
                    && crate::state::normalize_portrait(&m.portrait) == entry_norm_p)
                    || (entry.user_id > 0 && m.user_id == entry.user_id)
            });
            let is_whitelisted = if entry_norm_p.is_empty() {
                false
            } else {
                match state.store.get_user_note(&entry_norm_p).await {
                    Ok(Some(n)) => crate::state::is_whitelisted_note(&n),
                    Ok(None) => false,
                    Err(e) => {
                        tracing::error!(error = %e, "执行黑名单同步前校验白名单失败，已跳过该目标");
                        skipped += 1;
                        continue;
                    }
                }
            };
            if is_self || is_bawu || is_whitelisted {
                skipped += 1;
                continue;
            }
            match state
                .tieba
                .add_blacklist(bduss, stoken, tfid, entry.user_id, &entry.portrait)
                .await
            {
                Ok(()) => {
                    added += 1;
                    consec_err = 0;
                }
                Err(err) => {
                    failed += 1;
                    consec_err += 1;
                    if err.is_rate_limited_or_risk() || consec_err >= MAX_BATCH_CONSECUTIVE_ERRORS {
                        stopped_reason = Some(format!("连续异常已熔断：{err}"));
                        break;
                    }
                }
            }
        }
        state.tieba.invalidate_forum_cache(tfid);
        results.push(BlacklistSyncExecuteResult {
            plan_id: req.plan_id.clone(),
            target_fid: tfid,
            target_fname: tfname,
            added,
            failed,
            skipped,
            stopped_reason,
        });
    }
    ok_json(results)
}

pub async fn preview_purge_user(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<PurgeUserPreviewRequest>,
) -> ApiResult<PurgeUserPreviewResponse> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let (bduss, _) = ctx.auth_tuple();
    let card = state
        .tieba
        .resolve_user(&req.target, bduss)
        .await
        .map_err(|e| ApiError::not_found(format!("未找到目标用户：{e}")))?;
    // 强校验豁免（fail-closed）：无法核验吧务名单时直接中止
    let bawu = state
        .tieba
        .get_bawu_info(fid)
        .await
        .map_err(|e| ApiError::bad_gateway(format!("无法核验本吧吧务名单，已安全中止：{e}")))?;
    let local_note = state.store.get_user_note(&card.portrait).await?;
    let exempt_reason = if card.portrait == ctx.account.account.portrait
        || (card.user_id > 0 && card.user_id == ctx.account.account.user_id)
    {
        Some("当前管理账号本人受保护，不能清空".to_string())
    } else if bawu.iter().any(|m| {
        let card_p = crate::state::normalize_portrait(&card.portrait);
        (!card_p.is_empty() && crate::state::normalize_portrait(&m.portrait) == card_p)
            || (card.user_id > 0 && m.user_id == card.user_id)
    }) {
        Some("目标用户为本吧吧务团队成员，已自动豁免".to_string())
    } else if local_note
        .as_ref()
        .is_some_and(crate::state::is_whitelisted_note)
    {
        Some("目标用户在本地白名单中，已自动豁免".to_string())
    } else {
        None
    };

    let max_pages = req.max_pages.unwrap_or(2).clamp(1, MAX_PURGE_SCAN_PAGES);
    let mut items = Vec::new();
    let mut threads_count = 0u32;
    let mut posts_count = 0u32;
    if exempt_reason.is_none() {
        let mut seen = HashSet::new();
        for page in 1..=max_pages {
            let snaps = state
                .tieba
                .get_user_posts(&card.portrait, page, bduss)
                .await
                .map_err(|err| {
                    ApiError::bad_gateway(format!(
                        "扫描目标用户发帖记录失败（第 {page} 页），请稍后重试：{err}"
                    ))
                })?;
            if snaps.is_empty() {
                break;
            }
            for s in snaps {
                if s.fid != fid {
                    continue;
                }
                let is_thread = s.pid.is_none() && s.cid.is_none();
                if (is_thread && !req.include_threads) || (!is_thread && !req.include_posts) {
                    continue;
                }
                if !seen.insert((s.tid, s.pid, s.cid)) {
                    continue;
                }
                if is_thread {
                    threads_count += 1;
                } else {
                    posts_count += 1;
                }
                items.push(BatchPlanTarget {
                    tid: s.tid,
                    pid: s.pid,
                    cid: s.cid,
                    fid: s.fid,
                    fname: s.fname,
                    title: s.title,
                    snippet: s.content,
                    author_name: s.author_name,
                    author_portrait: s.portrait,
                    is_thread,
                    exempt_reason: None,
                });
                if items.len() >= MAX_PURGE_ITEMS_PER_BATCH {
                    break;
                }
            }
            if items.len() >= MAX_PURGE_ITEMS_PER_BATCH {
                break;
            }
        }
    }
    let sample_items: Vec<_> = items.iter().take(20).cloned().collect();
    let exempt_count = if exempt_reason.is_some() { 1 } else { 0 };
    let (plan_id, expires_at) = state.batch_plans.insert(BatchPlanPayload::PurgeUser {
        fid,
        fname: ctx.forum.fname.clone(),
        account_id: ctx.account.account.id,
        target_portrait: card.portrait.clone(),
        target_user_id: card.user_id,
        items,
    });
    ok_json(PurgeUserPreviewResponse {
        plan_id,
        fid,
        fname: ctx.forum.fname,
        target_portrait: card.portrait,
        target_nick_name: card.nick_name,
        target_user_id: card.user_id,
        threads_count,
        posts_count,
        exempt_count,
        exempt_reason,
        sample_items,
        expires_at,
    })
}

pub async fn execute_purge_user(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<PurgeUserExecuteRequest>,
) -> ApiResult<BatchPlanProgress> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let Some(BatchPlanPayload::PurgeUser {
        fid: plan_fid,
        target_portrait,
        target_user_id,
        mut items,
        ..
    }) = state.batch_plans.consume(&req.plan_id)
    else {
        return Err(ApiError::bad_request("清理计划已过期或已执行，请重新预览"));
    };
    if plan_fid != fid {
        return Err(ApiError::forbidden("计划与当前贴吧不匹配"));
    }
    // 执行前重新核验吧务名单与本地白名单（fail-closed）
    let bawu = state
        .tieba
        .get_bawu_info(fid)
        .await
        .map_err(|e| ApiError::bad_gateway(format!("无法核验本吧吧务名单，已安全中止：{e}")))?;
    let is_self = target_portrait == ctx.account.account.portrait
        || (target_user_id > 0 && target_user_id == ctx.account.account.user_id);
    let target_norm_p = crate::state::normalize_portrait(&target_portrait);
    let is_bawu = bawu.iter().any(|m| {
        (!target_norm_p.is_empty()
            && crate::state::normalize_portrait(&m.portrait) == target_norm_p)
            || (target_user_id > 0 && m.user_id == target_user_id)
    });
    let is_whitelisted = if target_norm_p.is_empty() {
        false
    } else {
        state
            .store
            .get_user_note(&target_norm_p)
            .await?
            .is_some_and(|n| crate::state::is_whitelisted_note(&n))
    };
    if is_self || is_bawu || is_whitelisted {
        return Err(ApiError::forbidden(
            "目标用户当前为受保护对象（本人、吧务或本地白名单），已中止清空",
        ));
    }
    let (bduss, stoken) = ctx.auth_tuple();
    super::sort_delete_targets(&mut items);
    let total = items.len() as u32;
    let mut succeeded = 0u32;
    let mut failed = 0u32;
    let mut errors = Vec::new();
    let mut consec_err = 0usize;
    let mut stopped_reason = None;
    for item in items {
        let res = if item.is_thread {
            if item.pid.is_some() || item.cid.is_some() {
                failed += 1;
                consec_err += 1;
                errors.push(format!(
                    "{}: 计划项标记异常（含楼层或楼中楼 ID），已拒绝整帖删除",
                    item.tid
                ));
                continue;
            }
            state.tieba.del_thread(bduss, stoken, fid, item.tid).await
        } else if let Some(target_pid) = super::resolve_delete_target_pid(&item) {
            state
                .tieba
                .del_post(bduss, stoken, fid, item.tid, target_pid)
                .await
        } else {
            failed += 1;
            consec_err += 1;
            errors.push(format!(
                "{}: 缺少楼层或楼中楼 ID，已跳过（拒绝整帖删除）",
                item.tid
            ));
            continue;
        };
        match res {
            Ok(()) => {
                succeeded += 1;
                consec_err = 0;
            }
            Err(err) => {
                failed += 1;
                consec_err += 1;
                errors.push(format!("{}: {err}", item.tid));
                if err.is_rate_limited_or_risk() || consec_err >= MAX_BATCH_CONSECUTIVE_ERRORS {
                    stopped_reason = Some(format!("连续错误触发熔断，已安全中止：{err}"));
                    break;
                }
            }
        }
    }
    state.tieba.invalidate_forum_cache(fid);
    state.user_card_cache.invalidate_user(&target_portrait, None);
    let progress = BatchPlanProgress {
        plan_id: req.plan_id,
        kind: "purge_user".to_string(),
        status: if stopped_reason.is_some() {
            "aborted"
        } else if failed > 0 {
            "partial_failed"
        } else {
            "completed"
        }
        .to_string(),
        total,
        succeeded,
        failed,
        skipped: total.saturating_sub(succeeded + failed),
        stopped_reason,
        errors,
    };
    state
        .ws
        .publish(WsEvent::BatchPlanProgress(progress.clone()));
    state
        .record_audit(
            "user",
            "purge_user",
            &format!("{fid}:{target_portrait}"),
            failed == 0 && progress.stopped_reason.is_none(),
            &format!("已处理：成功 {succeeded}，失败 {failed}"),
        )
        .await;
    ok_json(progress)
}
