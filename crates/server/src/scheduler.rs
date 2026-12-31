//! 后台调度器：持久化零断档循环封禁执行器 + 增量自动巡检调度器（支持单吧间隔与即时唤醒） + 聚合通知定时冲刷 + 模型用量落库 + 7×24 留存清理

use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use tieba_prime_tieba::with_background_read_lane;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::state::AppState;
use crate::wait_stop;

/// 启动全部后台任务。返回全部后台任务句柄，停机时统一等待收敛后再释放运行锁与 checkpoint WAL。
pub fn spawn_background_schedulers(
    state: AppState,
    stop_rx: watch::Receiver<bool>,
) -> Vec<JoinHandle<()>> {
    let mut handles: Vec<JoinHandle<()>> = Vec::with_capacity(8);

    // 启动时先回收重启前未完成的批量任务（GAP-04 / CR-25）
    let recover_state = state.clone();
    handles.push(tokio::spawn(async move {
        if let Err(err) =
            with_background_read_lane(recover_state.recover_interrupted_batch_jobs()).await
        {
            tracing::warn!("恢复中断批量任务失败：{err}");
        }
    }));

    // 1. 循环封禁调度器（启动立即检查过期任务，实现重启零断档）
    let loop_state = state.clone();
    let mut loop_stop = stop_rx.clone();
    handles.push(tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            if let Ok(due) = loop_state.store.list_due_loop_bans(Utc::now()).await {
                for task in due {
                    if *loop_stop.borrow() {
                        return;
                    }
                    let run = with_background_read_lane(loop_state.run_due_loop_ban_task(&task.id));
                    if let Err(err) = run.await {
                        tracing::warn!(task_id = %task.id, "循环封禁执行失败：{err}");
                    }
                }
            }
            loop_state.confirm_store.prune_expired();
            tokio::select! {
                _ = interval.tick() => {}
                _ = loop_state.loop_ban_notify.notified() => {}
                _ = wait_stop(&mut loop_stop) => break,
            }
        }
    }));

    // 2. 聚合通知定时冲刷调度器（CR-36）
    let notify_state = state.clone();
    let mut notify_stop = stop_rx.clone();
    handles.push(tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    notify_state.flush_aggregated_notifications().await;
                }
                _ = wait_stop(&mut notify_stop) => break,
            }
        }
    }));

    // 3. 增量自动巡检调度器（遵循全局暂停开关、单吧 patrol_interval_secs 与 patrol_notify 即时唤醒）
    let patrol_state = state.clone();
    let mut patrol_stop = stop_rx.clone();
    handles.push(tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        let mut last_runs: HashMap<i64, Instant> = HashMap::new();
        loop {
            let mut forced = false;
            tokio::select! {
                _ = interval.tick() => {}
                _ = patrol_state.patrol_notify.notified() => {
                    forced = true;
                }
                _ = wait_stop(&mut patrol_stop) => break,
            }
            if patrol_state.is_patrol_paused() {
                continue;
            }
            let Ok(forums) = patrol_state.store.list_forums().await else {
                continue;
            };
            let intervals = patrol_state
                .store
                .list_forum_patrol_intervals()
                .await
                .unwrap_or_default();
            let now = Instant::now();
            last_runs.retain(|_, ts| now.saturating_duration_since(*ts) < Duration::from_secs(86_400));
            for f in forums {
                if patrol_state.is_patrol_paused() || *patrol_stop.borrow() {
                    break;
                }
                if !f.patrol_enabled {
                    continue;
                }
                let target_secs = intervals.get(&f.fid).copied().unwrap_or(180).clamp(60, 3600);
                let is_due = forced
                    || last_runs
                        .get(&f.fid)
                        .is_none_or(|t| now.saturating_duration_since(*t) >= Duration::from_secs(target_secs));
                if is_due {
                    last_runs.insert(f.fid, Instant::now());
                    // 单吧失败或崩溃只影响这一轮，后面的贴吧照常巡检
                    if let Err(err) = patrol_state.run_patrol_isolated(f.fid).await {
                        tracing::warn!(fid = f.fid, "自动巡检失败：{err}");
                    }
                }
            }
        }
    }));

    // 4. 模型用量落库：有新用量时合并写入，重启后当日额度不会清零
    let usage_state = state.clone();
    let mut usage_stop = stop_rx.clone();
    handles.push(tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = usage_state.budget.usage_changed() => {}
                _ = wait_stop(&mut usage_stop) => break,
            }
            if let Err(err) = usage_state.persist_daily_usage().await {
                tracing::warn!("保存今日模型用量失败，下次变化时重试：{err}");
            }
            // 合并短时间内的连续变化，避免每次调用都写库
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }));

    // 5. 7×24 持久化留存维护调度器（每日清理过期日志/缓存，并执行 SQLite WAL 截断）
    let maint_state = state.clone();
    let mut maint_stop_rx = stop_rx.clone();
    let mut cleanup_stop_rx = stop_rx.clone();
    let mut sign_stop_rx = stop_rx.clone();
    handles.push(tokio::spawn(async move {
        let mut first_delay = tokio::time::interval(Duration::from_secs(86_400));
        first_delay.tick().await;
        // 启动 30 秒后先执行一次温和维护
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(30)) => {}
            _ = wait_stop(&mut maint_stop_rx) => return,
        }
        loop {
            match maint_state.store.run_retention_maintenance(Utc::now()).await {
                Ok(report) => {
                    tracing::info!(
                        deleted_seen = report.deleted_seen_items,
                        deleted_runs = report.deleted_patrol_runs,
                        deleted_deliveries = report.deleted_deliveries,
                        deleted_audit = report.deleted_audit_events,
                        deleted_sign_logs = report.deleted_sign_logs,
                        deleted_bump_logs = report.deleted_thread_bump_logs,
                        deleted_batch_jobs = report.deleted_batch_ban_jobs,
                        deleted_msg_snaps = report.deleted_message_snapshots,
                        deleted_watermarks = report.deleted_patrol_watermarks,
                        deleted_usage = report.deleted_daily_usage_stats,
                        deleted_archive = report.deleted_user_post_archive,
                        deleted_confirm = report.deleted_confirm_cards,
                        deleted_analysis_cache = report.deleted_history_analysis_cache,
                        wal_checkpointed = report.wal_checkpointed,
                        "7×24 数据留存维护执行完成"
                    );
                }
                Err(err) => {
                    tracing::warn!("7×24 数据留存维护失败：{err}");
                }
            }
            tokio::select! {
                _ = first_delay.tick() => {}
                _ = wait_stop(&mut cleanup_stop_rx) => break,
            }
        }
    }));

    // 4) 每日自动签到定时循环（按北京时间 UTC+8 调度，遇风控/失效立即停机）
    let sign_state = state.clone();
    handles.push(tokio::spawn(async move {
        use chrono::Timelike;
        let cst = chrono::FixedOffset::east_opt(8 * 3600).expect("valid UTC+8");
        let mut last_run_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let now_cst = chrono::Utc::now().with_timezone(&cst);
                    let date_key = now_cst.format("%Y-%m-%d").to_string();
                    last_run_keys.retain(|k| k.ends_with(&date_key));
                    let cur_mins = now_cst.hour() * 60 + now_cst.minute();
                    if let Ok(accounts) = sign_state.store.list_accounts().await {
                        for acc in accounts {
                            let Ok(cfg) = sign_state.store.get_sign_config(&acc.id).await else {
                                continue;
                            };
                            if !cfg.auto_sign_enabled {
                                continue;
                            }
                            let target_mins = cfg.daily_hour_cst * 60 + cfg.daily_minute_cst;
                            if cur_mins < target_mins {
                                continue;
                            }
                            let run_key = format!("{}:{date_key}", acc.id);
                            if last_run_keys.contains(&run_key) {
                                continue;
                            }
                            // Wave 3C (P2-27): 遵守 jitter_secs 随机延迟，可被停机信号即时打断
                            if cfg.jitter_secs > 0 {
                                let delay_secs = (chrono::Utc::now().timestamp_subsec_nanos() as u64)
                                    % (u64::from(cfg.jitter_secs) + 1);
                                if delay_secs > 0 {
                                    tokio::select! {
                                        biased;
                                        _ = wait_stop(&mut sign_stop_rx) => return,
                                        _ = tokio::time::sleep(Duration::from_secs(delay_secs)) => {}
                                    }
                                }
                            }
                            // R3-P1-13: 监听停机信号优雅退出，且仅在执行成功后记录 last_run_keys
                            let sign_res = tokio::select! {
                                biased;
                                _ = sign_stop_rx.changed() => break,
                                res = with_background_read_lane(
                                    crate::routes::ops::run_account_sign_all(
                                        &sign_state,
                                        Some(&acc.id),
                                        cfg.retry_on_failure,
                                    ),
                                ) => res,
                            };
                            if let Ok(res) = sign_res {
                                last_run_keys.insert(run_key);
                                if res.stopped_reason.is_some() && cfg.notify_on_failure {
                                    sign_state
                                        .dispatch_notification(tieba_prime_engine::NotificationPayload {
                                            event_type: tieba_prime_domain::NotificationEventType::SignFailed,
                                            fid: 0,
                                            fname: String::new(),
                                            title: format!("账号 {} 自动签到已暂停", acc.label),
                                            body: res
                                                .stopped_reason
                                                .unwrap_or_else(|| "请检查账号状态".to_string()),
                                            deep_link: None,
                                            review_item_id: None,
                                            created_at: chrono::Utc::now(),
                                        })
                                        .await;
                                } else if cfg.notify_daily_summary {
                                    sign_state
                                        .dispatch_notification(tieba_prime_engine::NotificationPayload {
                                            event_type: tieba_prime_domain::NotificationEventType::SignDailySummary,
                                            fid: 0,
                                            fname: String::new(),
                                            title: format!("账号 {} 今日签到已完成", acc.label),
                                            body: format!(
                                                "新签 {} 个，已签 {} 个，失败 {} 个",
                                                res.signed, res.already_signed, res.failed
                                            ),
                                            deep_link: None,
                                            review_item_id: None,
                                            created_at: chrono::Utc::now(),
                                        })
                                        .await;
                                }
                            }
                        }
                    }
                }
                _ = wait_stop(&mut sign_stop_rx) => break,
            }
        }
    }));

    // 4) 合规定时维护调度器：30s 周期 + 即时唤醒，严格遵守租约锁、冷却与日上限
    let bump_state = state.clone();
    let mut bump_stop_rx = stop_rx.clone();
    handles.push(tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(30));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await; // 跳过启动即刻 tick
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    with_background_read_lane(bump_state.dispatch_due_thread_bumps()).await;
                }
                _ = bump_state.thread_bump_notify.notified() => {
                    with_background_read_lane(bump_state.dispatch_due_thread_bumps()).await;
                }
                _ = wait_stop(&mut bump_stop_rx) => break,
            }
        }
    }));

    // 8. 启动后延迟 2 秒静默自愈非超级会员活跃账号状态（不拖慢首屏启动）
    if !state.config.fixture_mode {
        let heal_state = state.clone();
        let mut heal_stop_rx = stop_rx.clone();
        handles.push(tokio::spawn(async move {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                _ = wait_stop(&mut heal_stop_rx) => return,
            }
            with_background_read_lane(heal_state.self_heal_account_svip_profiles()).await;
        }));
    }

    handles
}
