use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::Utc;
use futures_util::stream::{self, StreamExt};
use serde::Deserialize;
use tieba_prime_domain::*;
use tieba_prime_tieba::with_background_read_lane;
use uuid::Uuid;

use crate::ops_store::today_cst_date;
use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

use super::SIGN_FALLBACK_CONCURRENCY;

#[derive(Debug, Default, Deserialize)]
pub struct SignStatusQuery {
    pub account_id: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct SignLogsQuery {
    pub account_id: Option<String>,
    pub date: Option<String>,
    pub limit: Option<i64>,
}

pub async fn get_sign_status(
    State(state): State<AppState>,
    Query(q): Query<SignStatusQuery>,
) -> ApiResult<Vec<SignAccountStatus>> {
    let date = q.date.unwrap_or_else(today_cst_date);
    let accounts = state.store.list_accounts().await?;
    let is_multi_account = accounts.len() > 1;
    let forums = state.store.list_forums().await?;
    let mut out = Vec::new();
    for acc in accounts {
        if let Some(ref filter) = q.account_id
            && !filter.trim().is_empty()
            && acc.id != *filter
        {
            continue;
        }
        let cfg = state.store.get_sign_config(&acc.id).await?;
        let logs = state.store.list_sign_logs_for_date(&acc.id, &date).await?;
        let excluded: HashSet<i64> = cfg.excluded_fids.iter().copied().collect();
        let mut logged_fids: HashSet<i64> = HashSet::new();
        let mut signed_count = 0u32;
        let mut already_signed_count = 0u32;
        let mut failed_count = 0u32;
        let mut stopped_reason = None;
        for entry in &logs {
            logged_fids.insert(entry.fid);
            match entry.status {
                SignForumStatus::Success => signed_count += 1,
                SignForumStatus::AlreadySigned => already_signed_count += 1,
                SignForumStatus::RiskControl | SignForumStatus::AuthExpired => {
                    failed_count += 1;
                    stopped_reason = Some(entry.message.clone());
                }
                SignForumStatus::Failed => failed_count += 1,
                SignForumStatus::Skipped => {}
            }
        }
        // Wave 3C (P2-27): 按账号作用域统计应签吧数，避免多账号下混用全局 forums 总数
        let eligible_count = if is_multi_account {
            let scoped_fids: HashSet<i64> = forums
                .iter()
                .filter(|f| {
                    !excluded.contains(&f.fid)
                        && (f.managed_by_account_id.as_deref() == Some(acc.id.as_str())
                            || logged_fids.contains(&f.fid))
                })
                .map(|f| f.fid)
                .chain(
                    logged_fids
                        .iter()
                        .copied()
                        .filter(|fid| !excluded.contains(fid)),
                )
                .collect();
            scoped_fids.len() as u32
        } else {
            forums
                .iter()
                .filter(|f| !excluded.contains(&f.fid))
                .count() as u32
        };
        let done = signed_count + already_signed_count + failed_count;
        out.push(SignAccountStatus {
            account_id: acc.id.clone(),
            account_label: acc.label,
            nick_name: acc.nick_name,
            sign_date_cst: date.clone(),
            total_forums: eligible_count.max(done),
            signed_count,
            already_signed_count,
            failed_count,
            pending_count: eligible_count.saturating_sub(done),
            stopped_reason,
            config: cfg,
        });
    }
    ok_json(out)
}

pub async fn get_sign_config(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
) -> ApiResult<SignConfig> {
    let cfg = state.store.get_sign_config(&account_id).await?;
    ok_json(cfg)
}

pub async fn update_sign_config(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    Json(req): Json<UpdateSignConfigRequest>,
) -> ApiResult<SignConfig> {
    let mut cfg = state.store.get_sign_config(&account_id).await?;
    if let Some(v) = req.auto_sign_enabled {
        cfg.auto_sign_enabled = v;
    }
    if let Some(v) = req.daily_hour_cst {
        cfg.daily_hour_cst = v.min(23);
    }
    if let Some(v) = req.daily_minute_cst {
        cfg.daily_minute_cst = v.min(59);
    }
    if let Some(v) = req.retry_on_failure {
        cfg.retry_on_failure = v;
    }
    if let Some(v) = req.max_retries {
        cfg.max_retries = v.min(2);
    }
    if let Some(v) = req.jitter_secs {
        cfg.jitter_secs = v.min(30);
    }
    if let Some(v) = req.excluded_fids {
        cfg.excluded_fids = v;
    }
    if let Some(v) = req.notify_daily_summary {
        cfg.notify_daily_summary = v;
    }
    if let Some(v) = req.notify_on_failure {
        cfg.notify_on_failure = v;
    }
    cfg.updated_at = Utc::now();
    state.store.upsert_sign_config(&cfg).await?;
    ok_json(cfg)
}

pub async fn list_sign_logs(
    State(state): State<AppState>,
    Query(q): Query<SignLogsQuery>,
) -> ApiResult<Vec<SignLogEntry>> {
    let account_id = q
        .account_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let date = q.date.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let items = state
        .store
        .list_sign_logs(account_id, date, q.limit.unwrap_or(100))
        .await?;
    ok_json(items)
}

pub async fn sign_single_forum(
    State(state): State<AppState>,
    Json(req): Json<SignForumRequest>,
) -> ApiResult<SignLogEntry> {
    let (acc_id, bduss, stoken) = state.auth_tuple(req.account_id.as_deref(), true).await?;
    let date = today_cst_date();
    let fname = match req.fname.filter(|s| !s.trim().is_empty()) {
        Some(n) => n,
        None => state
            .store
            .get_forum(req.fid)
            .await?
            .map(|f| f.fname)
            .unwrap_or_default(),
    };
    let outcome = state
        .tieba
        .sign_forum(req.fid, &fname, &bduss, stoken.as_deref())
        .await
        .map_err(|e| ApiError::bad_gateway(format!("签到请求失败：{e}")))?;
    let entry = SignLogEntry {
        id: Uuid::new_v4().to_string(),
        account_id: acc_id,
        sign_date_cst: date,
        fid: req.fid,
        fname,
        status: outcome.status,
        exp_gain: outcome.exp_gain,
        continuous_days: outcome.continuous_days,
        rank: outcome.rank,
        attempt: 1,
        message: outcome.message,
        created_at: Utc::now(),
    };
    state.store.upsert_sign_log(&entry).await?;
    ok_json(entry)
}

pub async fn run_account_sign_all(
    state: &AppState,
    account_id: Option<&str>,
    force_retry_failed: bool,
) -> Result<SignRunResult, ApiError> {
    let (acc_id, bduss, stoken) = state.auth_tuple(account_id, true).await?;
    // R3-P1-13: 按 account_id 加 in-flight 互斥守卫，防止手动与定时签到并发重入
    let Some(_sign_guard) = state.sign_in_flight.try_acquire(acc_id.clone()) else {
        return Err(ApiError::with_code(
            StatusCode::CONFLICT,
            "sign_already_running",
            "该账号正在执行签到任务，请稍候",
        ));
    };
    let date = today_cst_date();
    let cfg = state.store.get_sign_config(&acc_id).await?;
    let excluded: HashSet<i64> = cfg.excluded_fids.iter().copied().collect();
    let existing: HashMap<i64, SignLogEntry> = state
        .store
        .list_sign_logs_for_date(&acc_id, &date)
        .await?
        .into_iter()
        .map(|e| (e.fid, e))
        .collect();

    let follows = with_background_read_lane(state.tieba.get_follow_forums(&bduss))
        .await
        .unwrap_or_default();
    // 每次执行签到前先失效服务端签到列表缓存，确保永远以贴吧实时已签状态为准（杜绝跨日或过期缓存误判为 already_signed）。
    state.read_cache.invalidate_sign_list();
    // Round 9 性能点 1：优先通过 get_forum_list_for_sign 一次性拿到全量关注吧与实时已签状态，
    // 直接跳过全部今日已签吧，并使用 msign_forums 分批极速批量签到（175 吧最多 4 次请求）。
    let sign_snapshot = with_background_read_lane(state.tieba.get_forum_list_for_sign(&bduss))
        .await
        .ok();
    let (targets, live_signed_fids, can_use_msign, msign_step_num): (
        Vec<(i64, String)>,
        HashSet<i64>,
        bool,
        usize,
    ) = if let Some(snap) = sign_snapshot {
        let mut live_signed = HashSet::new();
        let mut list = Vec::with_capacity(snap.forums.len());
        for f in snap.forums {
            if f.fid <= 0 || excluded.contains(&f.fid) {
                continue;
            }
            if f.is_sign_in {
                live_signed.insert(f.fid);
            }
            list.push((f.fid, f.fname));
        }
        let step = (snap.msign_step_num as usize).clamp(1, 50);
        if !list.is_empty() {
            (list, live_signed, snap.can_use, step)
        } else {
            let fallback: Vec<(i64, String)> = if !follows.is_empty() {
                follows
                    .into_iter()
                    .filter(|f| f.fid > 0 && !excluded.contains(&f.fid))
                    .map(|f| (f.fid, f.fname))
                    .collect()
            } else {
                state
                    .store
                    .list_forums()
                    .await?
                    .into_iter()
                    .filter(|f| f.fid > 0 && !excluded.contains(&f.fid))
                    .map(|f| (f.fid, f.fname))
                    .collect()
            };
            (fallback, live_signed, false, 50)
        }
    } else {
        let fallback: Vec<(i64, String)> = if !follows.is_empty() {
            follows
                .into_iter()
                .filter(|f| f.fid > 0 && !excluded.contains(&f.fid))
                .map(|f| (f.fid, f.fname))
                .collect()
        } else {
            state
                .store
                .list_forums()
                .await?
                .into_iter()
                .filter(|f| f.fid > 0 && !excluded.contains(&f.fid))
                .map(|f| (f.fid, f.fname))
                .collect()
        };
        (fallback, HashSet::new(), false, 50)
    };

    let total = targets.len() as u32;
    let mut signed = 0u32;
    let mut already_signed = 0u32;
    let mut failed = 0u32;
    let mut skipped = 0u32;
    let mut stopped_reason: Option<String> = None;
    let mut stopped_status: Option<SignForumStatus> = None;
    let mut entries = Vec::with_capacity(targets.len());
    let mut unsigned_targets: Vec<(i64, String)> = Vec::new();

    for (fid, fname) in targets {
        if let Some(prev) = existing.get(&fid) {
            match prev.status {
                SignForumStatus::Success => {
                    signed += 1;
                    entries.push(prev.clone());
                    continue;
                }
                SignForumStatus::AlreadySigned => {
                    already_signed += 1;
                    entries.push(prev.clone());
                    continue;
                }
                SignForumStatus::Failed if !force_retry_failed || prev.attempt > cfg.max_retries => {
                    skipped += 1;
                    entries.push(prev.clone());
                    continue;
                }
                _ => {}
            }
        }
        if live_signed_fids.contains(&fid) {
            let entry = SignLogEntry {
                id: Uuid::new_v4().to_string(),
                account_id: acc_id.clone(),
                sign_date_cst: date.clone(),
                fid,
                fname: fname.clone(),
                status: SignForumStatus::AlreadySigned,
                exp_gain: 0,
                continuous_days: 0,
                rank: 0,
                attempt: 1,
                message: "今日已签到（已自动跳过）".to_string(),
                created_at: Utc::now(),
            };
            let _ = state.store.upsert_sign_log(&entry).await;
            already_signed += 1;
            entries.push(entry);
            continue;
        }
        unsigned_targets.push((fid, fname));
    }

    // 批量快速通道：对未签吧按 msign_step_num 分批调用 msign_forums
    let mut fallback_targets: Vec<(i64, String)> = Vec::new();
    let mut msign_attempts: HashMap<i64, u32> = HashMap::new();
    if can_use_msign && !unsigned_targets.is_empty() {
        let fname_map: HashMap<i64, String> = unsigned_targets.iter().cloned().collect();
        let chunks: Vec<Vec<(i64, String)>> = unsigned_targets
            .chunks(msign_step_num)
            .map(|c| c.to_vec())
            .collect();
        let chunk_count = chunks.len();
        for (chunk_idx, chunk) in chunks.into_iter().enumerate() {
            let chunk_fids: Vec<i64> = chunk.iter().map(|(fid, _)| *fid).collect();
            for &fid in &chunk_fids {
                *msign_attempts.entry(fid).or_insert(0) += 1;
            }
            match with_background_read_lane(state.tieba.msign_forums(
                &chunk_fids,
                &bduss,
                stoken.as_deref(),
            ))
            .await
            {
                Ok(outcomes) => {
                    let mut seen_chunk = HashSet::new();
                    for o in outcomes {
                        seen_chunk.insert(o.fid);
                        let fname = if !o.fname.is_empty() {
                            o.fname.clone()
                        } else {
                            fname_map.get(&o.fid).cloned().unwrap_or_default()
                        };
                        if o.ok {
                            let status = if o.already_signed {
                                SignForumStatus::AlreadySigned
                            } else {
                                SignForumStatus::Success
                            };
                            let entry = SignLogEntry {
                                id: Uuid::new_v4().to_string(),
                                account_id: acc_id.clone(),
                                sign_date_cst: date.clone(),
                                fid: o.fid,
                                fname: fname.clone(),
                                status,
                                exp_gain: o.exp_gained.max(0),
                                continuous_days: 0,
                                rank: 0,
                                attempt: existing.get(&o.fid).map(|e| e.attempt + 1).unwrap_or(1),
                                message: if o.message.is_empty() {
                                    "批量签到成功".to_string()
                                } else {
                                    o.message
                                },
                                created_at: Utc::now(),
                            };
                            let _ = state.store.upsert_sign_log(&entry).await;
                            match status {
                                SignForumStatus::Success => signed += 1,
                                SignForumStatus::AlreadySigned => already_signed += 1,
                                _ => {}
                            }
                            state.ws.publish(WsEvent::SignProgress(SignProgressEvent {
                                account_id: acc_id.clone(),
                                sign_date_cst: date.clone(),
                                total,
                                done: signed + already_signed + failed + skipped,
                                signed,
                                already_signed,
                                failed,
                                current_fid: Some(o.fid),
                                current_fname: Some(fname),
                                status,
                                stopped_reason: None,
                            }));
                            entries.push(entry);
                        } else if let Some((stop_st, reason)) = classify_msign_failure(&o.message) {
                            let entry = SignLogEntry {
                                id: Uuid::new_v4().to_string(),
                                account_id: acc_id.clone(),
                                sign_date_cst: date.clone(),
                                fid: o.fid,
                                fname: fname.clone(),
                                status: stop_st,
                                exp_gain: 0,
                                continuous_days: 0,
                                rank: 0,
                                attempt: existing.get(&o.fid).map(|e| e.attempt + 1).unwrap_or(1),
                                message: reason.clone(),
                                created_at: Utc::now(),
                            };
                            let _ = state.store.upsert_sign_log(&entry).await;
                            failed += 1;
                            stopped_reason = Some(reason.clone());
                            stopped_status = Some(stop_st);
                            state.ws.publish(WsEvent::SignProgress(SignProgressEvent {
                                account_id: acc_id.clone(),
                                sign_date_cst: date.clone(),
                                total,
                                done: signed + already_signed + failed + skipped,
                                signed,
                                already_signed,
                                failed,
                                current_fid: Some(o.fid),
                                current_fname: Some(fname),
                                status: stop_st,
                                stopped_reason: Some(reason),
                            }));
                            entries.push(entry);
                            break;
                        } else {
                            fallback_targets.push((o.fid, fname));
                        }
                    }
                    if stopped_reason.is_none() {
                        for (fid, fname) in chunk {
                            if !seen_chunk.contains(&fid) {
                                fallback_targets.push((fid, fname));
                            }
                        }
                    }
                }
                Err(err) if matches!(err, tieba_prime_tieba::TiebaError::Guard(_)) => {
                    stopped_reason = Some(format!("测试安全围栏已拦截：{err}"));
                    stopped_status = Some(SignForumStatus::Skipped);
                    break;
                }
                Err(err) if err.is_auth_expired() => {
                    stopped_reason = Some("登录状态已失效，已暂停自动签到".to_string());
                    stopped_status = Some(SignForumStatus::AuthExpired);
                    break;
                }
                Err(err) if err.is_rate_limited_or_risk() => {
                    stopped_reason = Some("贴吧提示操作受限或需要验证，已暂停自动签到".to_string());
                    stopped_status = Some(SignForumStatus::RiskControl);
                    break;
                }
                Err(_) => {
                    fallback_targets.extend(chunk);
                }
            }
            if stopped_reason.is_some() {
                break;
            }
            if chunk_idx + 1 < chunk_count {
                let jitter_ms = if cfg.jitter_secs > 0 {
                    let seed = Utc::now().timestamp_subsec_nanos() as u64;
                    seed % (cfg.jitter_secs as u64 * 1000 + 1)
                } else {
                    0
                };
                tokio::time::sleep(Duration::from_millis(150 + jitter_ms)).await;
            }
        }
    } else {
        fallback_targets = unsigned_targets;
    }

    // 残余/回落单吧签到：6 路受控并发 + 原子风控熔断 + 实时进度广播
    if stopped_reason.is_none() && !fallback_targets.is_empty() {
        let aborted = Arc::new(AtomicBool::new(false));
        let stop_info: Arc<tokio::sync::Mutex<Option<(SignForumStatus, String)>>> =
            Arc::new(tokio::sync::Mutex::new(None));
        let signed_ctr = Arc::new(AtomicU32::new(signed));
        let already_ctr = Arc::new(AtomicU32::new(already_signed));
        let failed_ctr = Arc::new(AtomicU32::new(failed));
        let skipped_ctr = Arc::new(AtomicU32::new(skipped));
        let mut attempt_map_inner: HashMap<i64, u32> = existing
            .iter()
            .map(|(&fid, e)| (fid, e.attempt))
            .collect();
        for (fid, extra) in msign_attempts {
            *attempt_map_inner.entry(fid).or_insert(0) += extra;
        }
        let attempt_map: Arc<HashMap<i64, u32>> = Arc::new(attempt_map_inner);
        let bduss_arc: Arc<str> = Arc::from(bduss.as_str());
        let stoken_arc: Option<Arc<str>> = stoken.as_deref().map(Arc::from);

        let mut fb_stream = stream::iter(fallback_targets)
            .map(|(fid, fname)| {
                let state = state.clone();
                let acc_id = acc_id.clone();
                let date = date.clone();
                let bduss = Arc::clone(&bduss_arc);
                let stoken = stoken_arc.clone();
                let aborted = Arc::clone(&aborted);
                let stop_info = Arc::clone(&stop_info);
                let signed_ctr = Arc::clone(&signed_ctr);
                let already_ctr = Arc::clone(&already_ctr);
                let failed_ctr = Arc::clone(&failed_ctr);
                let skipped_ctr = Arc::clone(&skipped_ctr);
                let attempt_map = Arc::clone(&attempt_map);

                async move {
                    let attempt = attempt_map.get(&fid).copied().unwrap_or(0) + 1;
                    if aborted.load(Ordering::Acquire) {
                        let cur_skipped = skipped_ctr.fetch_add(1, Ordering::AcqRel) + 1;
                        let cur_signed = signed_ctr.load(Ordering::Acquire);
                        let cur_already = already_ctr.load(Ordering::Acquire);
                        let cur_failed = failed_ctr.load(Ordering::Acquire);
                        let cur_stop = stop_info
                            .lock()
                            .await
                            .as_ref()
                            .map(|(_, msg)| msg.clone());
                        let entry = SignLogEntry {
                            id: Uuid::new_v4().to_string(),
                            account_id: acc_id.clone(),
                            sign_date_cst: date.clone(),
                            fid,
                            fname: fname.clone(),
                            status: SignForumStatus::Skipped,
                            exp_gain: 0,
                            continuous_days: 0,
                            rank: 0,
                            attempt,
                            message: "已触发安全保护，跳过剩余签到".to_string(),
                            created_at: Utc::now(),
                        };
                        state.ws.publish(WsEvent::SignProgress(SignProgressEvent {
                            account_id: acc_id,
                            sign_date_cst: date,
                            total,
                            done: cur_signed + cur_already + cur_failed + cur_skipped,
                            signed: cur_signed,
                            already_signed: cur_already,
                            failed: cur_failed,
                            current_fid: Some(fid),
                            current_fname: Some(fname),
                            status: SignForumStatus::Skipped,
                            stopped_reason: cur_stop,
                        }));
                        return entry;
                    }

                    let mut outcome = match with_background_read_lane(state.tieba.sign_forum(
                        fid,
                        &fname,
                        &bduss,
                        stoken.as_deref(),
                    ))
                    .await
                    {
                        Ok(o) => o,
                        Err(err) if matches!(err, tieba_prime_tieba::TiebaError::Guard(_)) => {
                            aborted.store(true, Ordering::Release);
                            tieba_prime_tieba::SignForumOutcome {
                                status: SignForumStatus::Skipped,
                                exp_gain: 0,
                                continuous_days: 0,
                                rank: 0,
                                message: format!("测试安全围栏已拦截：{err}"),
                            }
                        }
                        Err(err) if err.is_auth_expired() => tieba_prime_tieba::SignForumOutcome {
                            status: SignForumStatus::AuthExpired,
                            exp_gain: 0,
                            continuous_days: 0,
                            rank: 0,
                            message: "登录状态已失效，已暂停自动签到".to_string(),
                        },
                        Err(err) if err.is_rate_limited_or_risk() => {
                            tieba_prime_tieba::SignForumOutcome {
                                status: SignForumStatus::RiskControl,
                                exp_gain: 0,
                                continuous_days: 0,
                                rank: 0,
                                message: "贴吧提示操作受限或需要验证，已暂停自动签到".to_string(),
                            }
                        }
                        Err(err) => tieba_prime_tieba::SignForumOutcome {
                            status: SignForumStatus::Failed,
                            exp_gain: 0,
                            continuous_days: 0,
                            rank: 0,
                            message: format!("签到失败：{err}"),
                        },
                    };

                    if !matches!(
                        outcome.status,
                        SignForumStatus::Success
                            | SignForumStatus::AlreadySigned
                            | SignForumStatus::Skipped
                    ) && is_risk_or_captcha_message(&outcome.message)
                    {
                        outcome.status = SignForumStatus::RiskControl;
                    }

                    let trip_breaker = matches!(
                        outcome.status,
                        SignForumStatus::RiskControl | SignForumStatus::AuthExpired
                    ) || (outcome.status == SignForumStatus::Skipped
                        && aborted.load(Ordering::Acquire));
                    if trip_breaker {
                        aborted.store(true, Ordering::Release);
                        let mut guard = stop_info.lock().await;
                        if guard.is_none() {
                            *guard = Some((outcome.status, outcome.message.clone()));
                        }
                    }

                    let entry = SignLogEntry {
                        id: Uuid::new_v4().to_string(),
                        account_id: acc_id.clone(),
                        sign_date_cst: date.clone(),
                        fid,
                        fname: fname.clone(),
                        status: outcome.status,
                        exp_gain: outcome.exp_gain,
                        continuous_days: outcome.continuous_days,
                        rank: outcome.rank,
                        attempt,
                        message: outcome.message.clone(),
                        created_at: Utc::now(),
                    };
                    if let Err(err) = state.store.upsert_sign_log(&entry).await {
                        tracing::warn!(fid, error = %err, "写入签到日志失败");
                    }

                    match entry.status {
                        SignForumStatus::Success => {
                            signed_ctr.fetch_add(1, Ordering::AcqRel);
                        }
                        SignForumStatus::AlreadySigned => {
                            already_ctr.fetch_add(1, Ordering::AcqRel);
                        }
                        SignForumStatus::RiskControl
                        | SignForumStatus::AuthExpired
                        | SignForumStatus::Failed => {
                            failed_ctr.fetch_add(1, Ordering::AcqRel);
                        }
                        SignForumStatus::Skipped => {
                            skipped_ctr.fetch_add(1, Ordering::AcqRel);
                        }
                    }

                    let cur_signed = signed_ctr.load(Ordering::Acquire);
                    let cur_already = already_ctr.load(Ordering::Acquire);
                    let cur_failed = failed_ctr.load(Ordering::Acquire);
                    let cur_skipped = skipped_ctr.load(Ordering::Acquire);
                    let cur_stop = stop_info
                        .lock()
                        .await
                        .as_ref()
                        .map(|(_, msg)| msg.clone());

                    state.ws.publish(WsEvent::SignProgress(SignProgressEvent {
                        account_id: acc_id,
                        sign_date_cst: date,
                        total,
                        done: cur_signed + cur_already + cur_failed + cur_skipped,
                        signed: cur_signed,
                        already_signed: cur_already,
                        failed: cur_failed,
                        current_fid: Some(fid),
                        current_fname: Some(fname),
                        status: entry.status,
                        stopped_reason: cur_stop,
                    }));

                    entry
                }
            })
            .buffer_unordered(SIGN_FALLBACK_CONCURRENCY);

        while let Some(entry) = fb_stream.next().await {
            entries.push(entry);
        }

        signed = signed_ctr.load(Ordering::Acquire);
        already_signed = already_ctr.load(Ordering::Acquire);
        failed = failed_ctr.load(Ordering::Acquire);
        skipped = skipped_ctr.load(Ordering::Acquire);
        if stopped_reason.is_none()
            && let Some((st, msg)) = stop_info.lock().await.clone()
        {
            stopped_status = Some(st);
            stopped_reason = Some(msg);
        }
    }

    // 可靠广播终态汇总事件，避免客户端因丢包/无未签吧而停留在签到中状态
    let final_done = if stopped_reason.is_some() {
        signed + already_signed + failed + skipped
    } else {
        total.max(signed + already_signed + failed + skipped)
    };
    let final_status = if let Some(st) = stopped_status {
        st
    } else if failed > 0 {
        SignForumStatus::Failed
    } else {
        SignForumStatus::AlreadySigned
    };
    state.ws.publish(WsEvent::SignProgress(SignProgressEvent {
        account_id: acc_id.clone(),
        sign_date_cst: date.clone(),
        total,
        done: final_done,
        signed,
        already_signed,
        failed,
        current_fid: None,
        current_fname: None,
        status: final_status,
        stopped_reason: stopped_reason.clone(),
    }));

    Ok(SignRunResult {
        account_id: acc_id,
        sign_date_cst: date,
        total,
        signed,
        already_signed,
        failed,
        skipped,
        stopped_reason,
        entries,
    })
}

pub(super) fn is_risk_or_captcha_message(msg: &str) -> bool {
    msg.contains("验证码")
        || msg.contains("安全验证")
        || msg.contains("风控")
        || msg.contains("操作受限")
        || msg.contains("过于频繁")
        || msg.contains("需要验证")
}

pub async fn sign_all(
    State(state): State<AppState>,
    Json(req): Json<SignAllRequest>,
) -> ApiResult<Vec<SignRunResult>> {
    if let Some(acc_id) = req
        .account_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let result =
            run_account_sign_all(&state, Some(acc_id), req.force_retry_failed).await?;
        return ok_json(vec![result]);
    }
    let accounts = state.store.list_accounts().await?;
    let mut results = Vec::new();
    for acc in accounts {
        if acc.health != AccountHealth::Active {
            continue;
        }
        match run_account_sign_all(&state, Some(&acc.id), req.force_retry_failed).await {
            Ok(res) => results.push(res),
            Err(err) => results.push(SignRunResult {
                account_id: acc.id,
                sign_date_cst: today_cst_date(),
                total: 0,
                signed: 0,
                already_signed: 0,
                failed: 0,
                skipped: 0,
                stopped_reason: Some(err.message),
                entries: Vec::new(),
            }),
        }
    }
    ok_json(results)
}

pub async fn sign_catch_up(State(state): State<AppState>) -> ApiResult<Vec<SignRunResult>> {
    let accounts = state.store.list_accounts().await?;
    let mut results = Vec::new();
    for acc in accounts {
        let cfg = state.store.get_sign_config(&acc.id).await?;
        if !cfg.auto_sign_enabled {
            continue;
        }
        if let Ok(r) = run_account_sign_all(&state, Some(&acc.id), cfg.retry_on_failure).await {
            results.push(r);
        }
    }
    ok_json(results)
}

fn classify_msign_failure(message: &str) -> Option<(SignForumStatus, String)> {
    let m = message.trim();
    let lower = m.to_ascii_lowercase();
    if m.contains("请先登录")
        || m.contains("登录失效")
        || m.contains("登录状态")
        || m.contains("未登录")
        || m.contains("110001")
        || m.contains("199901")
        || lower.contains("auth expired")
    {
        return Some((
            SignForumStatus::AuthExpired,
            if m.is_empty() {
                "登录状态已失效，已暂停自动签到".to_string()
            } else {
                m.to_string()
            },
        ));
    }
    if m.contains("验证码")
        || m.contains("风控")
        || m.contains("操作受限")
        || m.contains("操作过于频繁")
        || m.contains("频繁")
        || m.contains("异常")
        || m.contains("340006")
        || m.contains("2150040")
        || m.contains("220034")
        || m.contains("2130001")
    {
        return Some((
            SignForumStatus::RiskControl,
            if m.is_empty() {
                "贴吧提示操作受限或需要验证，已暂停自动签到".to_string()
            } else {
                m.to_string()
            },
        ));
    }
    None
}
