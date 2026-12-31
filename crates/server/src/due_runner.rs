//! 定时唤醒的单次执行：处理到期循封（可选加跑一轮巡检）后立即退出。
//!
//! 不监听端口、不启动后台调度、不回收批量任务；输出一行不含昵称、理由、路径与凭证的摘要。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{Value, json};
use tieba_prime_tieba::TestWriteGuard;
use tokio::sync::watch;

use crate::ServerConfig;
use crate::db::Store;
use crate::instance_lock::{self, LockOutcome};
use crate::state::{AppState, LoopBanRun, TEST_GUARD_REQUIRED_KEY};

pub const EXIT_OK: i32 = 0;
pub const EXIT_INTERNAL: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_UNAVAILABLE: i32 = 3;
pub const EXIT_GUARD_REFUSED: i32 = 4;
pub const EXIT_PARTIAL_FAILURE: i32 = 5;
pub const EXIT_INTERRUPTED: i32 = 6;

/// 到此时限后不再领取新任务
const SOFT_LIMIT: Duration = Duration::from_secs(200);
/// 总时长上限，低于最短 5 分钟的唤醒间隔
const HARD_LIMIT: Duration = Duration::from_secs(235);
/// 单次最多处理的循封任务数，其余留给下一次唤醒
const MAX_TASKS_PER_RUN: usize = 100;

pub struct DueRunOptions {
    pub config: ServerConfig,
    pub data_dir: Option<PathBuf>,
    pub include_patrol: bool,
    /// 变为 `true` 后不再领取新任务，写完当前结果即退出
    pub stop: watch::Receiver<bool>,
}

pub struct DueRunReport {
    pub exit_code: i32,
    pub summary: Value,
}

impl DueRunReport {
    pub fn failed(exit_code: i32, reason: &str, message: &str) -> Self {
        Self {
            exit_code,
            summary: json!({
                "ok": false,
                "skipped": false,
                "reason": reason,
                "message": message,
            }),
        }
    }
}

pub async fn run_due_once(opts: DueRunOptions) -> DueRunReport {
    let started = Instant::now();
    // 必须先于数据库与网络：测试模式缺少任一白名单时什么都不做
    if let Err(err) = TestWriteGuard::preflight_from_env() {
        return DueRunReport::failed(EXIT_GUARD_REFUSED, "test_guard_refused", &err.to_string());
    }
    let cfg = &opts.config;
    if let Some(file) = instance_lock::sqlite_file_path(&cfg.database_url)
        && !file.is_file()
        && !cfg.fixture_mode
    {
        // 找不到数据时绝不新建空库，否则会误以为「没有到期任务」
        return DueRunReport::failed(
            EXIT_UNAVAILABLE,
            "database_unavailable",
            "没有找到已有数据，请先打开一次应用",
        );
    }

    let lock = match instance_lock::try_acquire(&cfg.database_url, opts.data_dir.as_deref()).await {
        Ok(LockOutcome::Acquired(lock)) => Some(lock),
        Ok(LockOutcome::NotNeeded) => None,
        Ok(LockOutcome::Busy) => {
            return DueRunReport {
                exit_code: EXIT_OK,
                summary: json!({
                    "ok": true,
                    "skipped": true,
                    "reason": "another_instance_running",
                }),
            };
        }
        Err(err) => {
            tracing::error!("取得运行锁失败：{err:#}");
            return DueRunReport::failed(
                EXIT_UNAVAILABLE,
                "lock_unavailable",
                "无法取得运行锁，已停止",
            );
        }
    };

    if let Err(report) = verify_key(cfg).await {
        return report;
    }
    let report = match AppState::init(opts.config.clone()).await {
        Ok(state) => {
            let report = tokio::time::timeout(HARD_LIMIT, run_with_state(&state, &opts, started))
                .await
                .unwrap_or_else(|_| {
                    DueRunReport::failed(
                        EXIT_INTERRUPTED,
                        "timed_out",
                        "单次执行超过时限，已停止",
                    )
                });
            state.store.close().await;
            report
        }
        Err(err) => {
            tracing::error!("打开数据失败：{err:#}");
            DueRunReport::failed(EXIT_UNAVAILABLE, "database_unavailable", "数据暂时无法打开")
        }
    };
    drop(lock);
    report
}

/// 密钥不匹配或受限测试库缺少白名单时，必须在初始化写入任何数据之前直接停止
async fn verify_key(cfg: &ServerConfig) -> Result<(), DueRunReport> {
    let store = Store::connect(&cfg.database_url, &cfg.master_key)
        .await
        .map_err(|err| {
            tracing::error!("打开数据失败：{err:#}");
            DueRunReport::failed(EXIT_UNAVAILABLE, "database_unavailable", "数据暂时无法打开")
        })?;
    let guard_required = store.get_system_setting(TEST_GUARD_REQUIRED_KEY).await;
    match guard_required {
        Ok(Some(Value::Bool(true))) if !TestWriteGuard::test_mode_requested() => {
            store.close().await;
            return Err(DueRunReport::failed(
                EXIT_GUARD_REFUSED,
                "test_guard_refused",
                "这份数据曾用于受限测试，缺少测试白名单时不会执行",
            ));
        }
        Ok(_) => {}
        Err(err) => {
            store.close().await;
            tracing::error!("读取数据失败：{err:#}");
            return Err(DueRunReport::failed(
                EXIT_UNAVAILABLE,
                "database_unavailable",
                "数据暂时无法读取",
            ));
        }
    }
    let accounts = store.list_accounts_with_secrets().await;
    store.close().await;
    accounts.map(drop).map_err(|err| {
        tracing::error!("解密账号凭据失败：{err:#}");
        DueRunReport::failed(
            EXIT_UNAVAILABLE,
            "key_unavailable",
            "密钥与数据不匹配，已停止",
        )
    })
}

async fn run_with_state(state: &AppState, opts: &DueRunOptions, started: Instant) -> DueRunReport {
    let data_error = |err: anyhow::Error| {
        tracing::error!("读取数据失败：{err:#}");
        DueRunReport::failed(EXIT_UNAVAILABLE, "database_unavailable", "数据暂时无法读取")
    };
    match state.store.get_system_setting(TEST_GUARD_REQUIRED_KEY).await {
        Ok(Some(Value::Bool(true))) if !TestWriteGuard::test_mode_requested() => {
            return DueRunReport::failed(
                EXIT_GUARD_REFUSED,
                "test_guard_refused",
                "这份数据曾用于受限测试，缺少测试白名单时不会执行",
            );
        }
        Ok(_) => {}
        Err(err) => return data_error(err),
    }

    let should_stop = || *opts.stop.borrow() || started.elapsed() >= SOFT_LIMIT;
    let due = match state.store.list_due_loop_bans(Utc::now()).await {
        Ok(list) => list,
        Err(err) => return data_error(err),
    };
    let (mut executed, mut skipped, mut failed, mut deferred) = (0u32, 0u32, 0u32, 0u32);
    for (idx, task) in due.iter().enumerate() {
        if idx >= MAX_TASKS_PER_RUN || should_stop() {
            deferred += 1;
            continue;
        }
        match state.run_due_loop_ban_task(&task.id).await {
            Ok(LoopBanRun::Executed(_)) => executed += 1,
            Ok(LoopBanRun::Skipped) => skipped += 1,
            Err(err) => {
                tracing::warn!(task_id = %task.id, "到期循封执行失败：{err}");
                failed += 1;
            }
        }
    }

    let paused = state.is_patrol_paused();
    let (mut patrolled, mut patrol_failed) = (0u32, 0u32);
    if opts.include_patrol && !paused {
        let forums = match state.store.list_forums().await {
            Ok(list) => list,
            Err(err) => {
                tracing::error!("读取贴吧列表失败：{err:#}");
                patrol_failed += 1;
                Vec::new()
            }
        };
        for forum in forums.into_iter().filter(|f| f.patrol_enabled) {
            if should_stop() {
                deferred += 1;
                continue;
            }
            match state.run_patrol_isolated(forum.fid).await {
                Ok(_) => patrolled += 1,
                Err(err) => {
                    tracing::warn!(fid = forum.fid, "巡检失败：{err}");
                    patrol_failed += 1;
                }
            }
        }
    }

    state.flush_all_notifications().await;
    let usage = state.persist_daily_usage().await;
    if let Err(err) = &usage {
        tracing::warn!("保存今日模型用量失败：{err:#}");
    }
    let checkpointed = state.store.checkpoint_wal().await;

    let stopped = *opts.stop.borrow();
    let any_failed = failed > 0 || patrol_failed > 0 || usage.is_err();
    let (exit_code, result) = if stopped {
        (EXIT_INTERRUPTED, "terminated")
    } else if any_failed {
        (EXIT_PARTIAL_FAILURE, "partial_failure")
    } else if due.is_empty() && patrolled == 0 {
        (EXIT_OK, "nothing_due")
    } else {
        (EXIT_OK, "completed")
    };
    DueRunReport {
        exit_code,
        summary: json!({
            "ok": exit_code == EXIT_OK,
            "skipped": false,
            "result": result,
            "loop_bans": {
                "due": due.len(),
                "executed": executed,
                "skipped": skipped,
                "failed": failed,
            },
            "patrol": {
                "included": opts.include_patrol,
                "paused": paused,
                "forums": patrolled,
                "failed": patrol_failed,
            },
            "deferred": deferred,
            "usage_persisted": usage.is_ok(),
            "daily_used_tokens": usage.map(|u| u.used_tokens).unwrap_or(0),
            "wal_checkpointed": checkpointed,
            "duration_ms": started.elapsed().as_millis() as u64,
        }),
    }
}
