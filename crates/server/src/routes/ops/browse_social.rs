use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, State},
};
use tieba_prime_domain::*;
use tieba_prime_tieba::with_background_read_lane;

use crate::ops::BatchPlanPayload;
use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

use super::{MAX_BATCH_CONSECUTIVE_ERRORS, MAX_PURGE_ITEMS_PER_BATCH, MAX_PURGE_SCAN_PAGES};

pub async fn preview_unfollow(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    Json(req): Json<UnfollowPreviewRequest>,
) -> ApiResult<UnfollowPreviewResponse> {
    let acc = state
        .store
        .get_account_with_secrets(&account_id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该账号"))?;
    let mut forums: HashMap<i64, Forum> = state
        .store
        .list_forums()
        .await?
        .into_iter()
        .map(|f| (f.fid, f))
        .collect();
    let raw_fids: Vec<i64> = if req.fids.is_empty() {
        let followed = with_background_read_lane(state.tieba.get_follow_forums(&acc.bduss))
            .await
            .map_err(|e| ApiError::bad_gateway(format!("获取已关注贴吧列表失败：{e}")))?;
        let mut auto_fids = Vec::with_capacity(followed.len());
        for f in followed {
            auto_fids.push(f.fid);
            forums.entry(f.fid).or_insert(f);
        }
        auto_fids
    } else {
        req.fids
    };
    let mut seen_fids = HashSet::new();
    let mut items = Vec::new();
    let mut eligible_count = 0u32;
    let mut excluded_count = 0u32;
    for fid in raw_fids {
        if !seen_fids.insert(fid) {
            continue;
        }
        let forum = forums.get(&fid);
        let role = forum.map(|f| f.bawu_role).unwrap_or(BawuRole::None);
        let is_managed = role != BawuRole::None
            && forum
                .and_then(|f| f.managed_by_account_id.as_deref())
                .is_none_or(|mid| mid == acc.account.id);
        let exempt_reason = if req.exclude_managed && is_managed {
            Some("该贴吧为当前账号管辖吧，默认保留不取关".to_string())
        } else {
            None
        };
        if exempt_reason.is_some() {
            excluded_count += 1;
        } else {
            eligible_count += 1;
        }
        items.push(UnfollowPreviewItem {
            fid,
            fname: forum.map(|f| f.fname.clone()).unwrap_or_default(),
            member_num: forum.map(|f| f.member_num).unwrap_or(0),
            bawu_role: role,
            exempt_reason,
        });
    }
    let (plan_id, expires_at) = state.batch_plans.insert(BatchPlanPayload::Unfollow {
        account_id: account_id.clone(),
        items: items.clone(),
    });
    ok_json(UnfollowPreviewResponse {
        plan_id,
        account_id,
        items,
        eligible_count,
        excluded_count,
        expires_at,
    })
}

pub async fn execute_unfollow(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    Json(req): Json<UnfollowExecuteRequest>,
) -> ApiResult<BatchPlanProgress> {
    let Some(BatchPlanPayload::Unfollow {
        account_id: plan_acc,
        items,
    }) = state.batch_plans.consume(&req.plan_id)
    else {
        return Err(ApiError::bad_request("取关计划已过期或已使用，请重新预览"));
    };
    if plan_acc != account_id {
        return Err(ApiError::forbidden("计划与当前账号不匹配"));
    }
    let acc = state
        .store
        .get_account_with_secrets(&account_id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该账号"))?;
    let selected_set: Option<HashSet<i64>> = req
        .selected_fids
        .as_ref()
        .map(|ids| ids.iter().copied().collect());
    let items: Vec<_> = match selected_set {
        Some(ref allowed) => items
            .into_iter()
            .filter(|item| allowed.contains(&item.fid))
            .collect(),
        None => items,
    };
    let total = items.len() as u32;
    let mut succeeded = 0u32;
    let mut failed = 0u32;
    let mut skipped = 0u32;
    let mut errors = Vec::new();
    let mut consec_err = 0usize;
    let mut stopped_reason = None;
    for item in items {
        if item.exempt_reason.is_some() {
            skipped += 1;
            continue;
        }
        match state
            .tieba
            .unfollow_forum(&acc.bduss, acc.stoken.as_deref(), item.fid, &item.fname)
            .await
        {
            Ok(()) => {
                succeeded += 1;
                consec_err = 0;
            }
            Err(err) => {
                failed += 1;
                consec_err += 1;
                errors.push(format!("{}({}): {err}", item.fname, item.fid));
                if err.is_rate_limited_or_risk() || consec_err >= MAX_BATCH_CONSECUTIVE_ERRORS {
                    stopped_reason = Some(format!("连续异常触发熔断：{err}"));
                    break;
                }
            }
        }
    }
    let progress = BatchPlanProgress {
        plan_id: req.plan_id,
        kind: "unfollow".to_string(),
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
        skipped,
        stopped_reason,
        errors,
    };
    state
        .ws
        .publish(WsEvent::BatchPlanProgress(progress.clone()));
    ok_json(progress)
}

pub async fn scan_self_posts(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    Json(req): Json<SelfPostsScanRequest>,
) -> ApiResult<SelfPostsScanResponse> {
    let acc = state
        .store
        .get_account_with_secrets(&account_id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该账号"))?;
    let max_pages = req.max_pages.unwrap_or(2).clamp(1, MAX_PURGE_SCAN_PAGES);
    let mut items = Vec::new();
    let mut threads_count = 0u32;
    let mut posts_count = 0u32;
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    'outer: for page in 1..=max_pages {
        let snaps = match with_background_read_lane(state.tieba.get_user_posts(
            &acc.account.portrait,
            page,
            &acc.bduss,
        ))
        .await
        {
            Ok(list) => list,
            Err(e) => {
                if page == 1 {
                    return Err(ApiError::bad_gateway(format!("扫描历史发帖失败：{e}")));
                }
                warnings.push(format!("第 {page} 页读取失败，已保留前序结果：{e}"));
                break;
            }
        };
        if snaps.is_empty() {
            break;
        }
        for s in snaps {
            if let Some(target_fid) = req.fid
                && target_fid > 0
                && s.fid != target_fid
            {
                continue;
            }
            // 严格强校作者本人归属
            if s.portrait != acc.account.portrait {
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
                warnings.push(format!(
                    "已达到单批上限 {MAX_PURGE_ITEMS_PER_BATCH} 条，提前停止翻页扫描"
                ));
                break 'outer;
            }
        }
    }
    let sample_items: Vec<_> = items.iter().take(20).cloned().collect();
    let (plan_id, expires_at) = state.batch_plans.insert(BatchPlanPayload::SelfClean {
        account_id: account_id.clone(),
        portrait: acc.account.portrait.clone(),
        items,
    });
    ok_json(SelfPostsScanResponse {
        plan_id,
        account_id,
        portrait: acc.account.portrait,
        threads_count,
        posts_count,
        sample_items,
        warnings,
        expires_at,
    })
}

pub async fn delete_self_posts(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    Json(req): Json<SelfPostsDeleteRequest>,
) -> ApiResult<BatchPlanProgress> {
    let Some(BatchPlanPayload::SelfClean {
        account_id: plan_acc,
        portrait: plan_portrait,
        mut items,
    }) = state.batch_plans.consume(&req.plan_id)
    else {
        return Err(ApiError::bad_request("清理计划已过期或已使用，请重新扫描"));
    };
    if plan_acc != account_id {
        return Err(ApiError::forbidden("计划与当前账号不匹配"));
    }
    let acc = state
        .store
        .get_account_with_secrets(&account_id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该账号"))?;
    if acc.account.portrait != plan_portrait {
        return Err(ApiError::forbidden("账号身份已变化，已拒绝执行"));
    }
    // 强校每一条待删内容作者均等于当前本人账号，越界直接 403
    for item in &items {
        if item.author_portrait != acc.account.portrait {
            return Err(ApiError::forbidden("检测到非本人发布的内容，已拒绝删除"));
        }
    }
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
            state
                .tieba
                .del_thread(&acc.bduss, acc.stoken.as_deref(), item.fid, item.tid)
                .await
        } else if let Some(target_pid) = super::resolve_delete_target_pid(&item) {
            state
                .tieba
                .del_post(
                    &acc.bduss,
                    acc.stoken.as_deref(),
                    item.fid,
                    item.tid,
                    target_pid,
                )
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
                    stopped_reason = Some(format!("连续异常触发熔断：{err}"));
                    break;
                }
            }
        }
    }
    let progress = BatchPlanProgress {
        plan_id: req.plan_id,
        kind: "self_clean".to_string(),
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
    ok_json(progress)
}
