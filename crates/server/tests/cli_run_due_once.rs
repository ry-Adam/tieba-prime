//! 定时唤醒单次执行：以真实子进程验证参数、密钥、运行锁、测试白名单与到期任务领取

mod common;

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::Utc;
use common::*;
use serde_json::Value;
use tieba_prime::AppState;
use tieba_prime::instance_lock::{LockOutcome, try_acquire};
use tieba_prime::state::LoopBanRun;
use tieba_prime_domain::*;
use tieba_prime_tieba::TiebaGateway;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

fn db_url(dir: &Path) -> String {
    format!("sqlite://{}?mode=rwc", dir.join("tieba-prime.db").display())
}

fn task(id: &str, portrait: &str, due_in_minutes: i64) -> LoopBanTask {
    let now = Utc::now();
    LoopBanTask {
        id: id.to_string(),
        account_id: "demo-moderator".to_string(),
        fid: 1001,
        fname: "城市漫游".to_string(),
        portrait: portrait.to_string(),
        user_id: 0,
        nick_name: "敏感昵称".to_string(),
        day: 1,
        interval_hours: 22,
        reason: "敏感理由".to_string(),
        total_rounds: None,
        executed_rounds: 0,
        status: LoopBanStatus::Active,
        last_run_at: None,
        next_run_at: now + chrono::Duration::minutes(due_in_minutes),
        last_error: None,
        consecutive_failures: 0,
        created_at: now,
        updated_at: now,
    }
}

/// 建好一份「打开过一次应用」的数据目录：密钥文件 + 含一条到期、一条未到期任务的数据库
async fn prepared_dir(tag: &str) -> std::path::PathBuf {
    let dir = temp_dir(tag);
    std::fs::write(dir.join("master.key"), format!("{MASTER_KEY}\n")).unwrap();
    let state = open(&dir).await;
    // 移除演示数据自带的任务，结果只取决于下面两条
    for t in state.store.list_loop_bans(None).await.unwrap() {
        state.store.delete_loop_ban(&t.id).await.unwrap();
    }
    state.store.upsert_loop_ban(&task("due", "tb.1.dusk", -5)).await.unwrap();
    state.store.upsert_loop_ban(&task("later", "tb.1.test_alt", 90)).await.unwrap();
    state.store.close().await;
    dir
}

async fn open(dir: &Path) -> AppState {
    AppState::init(config(&db_url(dir), true, None)).await.unwrap()
}

async fn rounds(dir: &Path, id: &str) -> u32 {
    let state = open(dir).await;
    let n = state.store.get_loop_ban(id).await.unwrap().unwrap().executed_rounds;
    state.store.close().await;
    n
}

fn command(args: &[&str], env: &[(&str, &str)]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tieba-prime"));
    // 不继承外部配置，避免误用开发机上的数据库、密钥或白名单
    for (key, _) in std::env::vars() {
        if key.starts_with("TIEBA_PRIME_") || key == "RUST_LOG" {
            cmd.env_remove(key);
        }
    }
    cmd.args(args)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd
}

struct Outcome {
    code: i32,
    json: Value,
    all_output: String,
}

async fn run(args: &[&str], env: &[(&str, &str)]) -> Outcome {
    let out = tokio::time::timeout(Duration::from_secs(40), command(args, env).output())
        .await
        .expect("单次执行没有及时退出")
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(stdout.lines().count(), 1, "标准输出只能有一行：{stdout}\n{stderr}");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        json: serde_json::from_str(&stdout).unwrap(),
        all_output: format!("{stdout}{stderr}"),
    }
}

async fn run_due(dir: &Path, env: &[(&str, &str)]) -> Outcome {
    let d = dir.to_str().unwrap();
    run(&["--run-due-once", "--data-dir", d, "--fixture-mode"], env).await
}

#[tokio::test]
async fn executes_only_due_tasks_and_reports_without_leaking() {
    let dir = prepared_dir("due").await;
    let used = DailyUsageSnapshot {
        date: (Utc::now() + chrono::Duration::hours(8))
            .format("%Y-%m-%d")
            .to_string(),
        used_tokens: 321,
        ..Default::default()
    };
    let state = open(&dir).await;
    state.store.accumulate_daily_usage(&used).await.unwrap();
    state.store.close().await;

    let first = run_due(&dir, &[]).await;
    assert_eq!(first.code, 0, "{}", first.all_output);
    assert_eq!(first.json["ok"], true);
    assert_eq!(first.json["skipped"], false);
    assert_eq!(first.json["loop_bans"]["executed"], 1);
    assert_eq!(first.json["patrol"]["included"], false);
    assert_eq!(first.json["wal_checkpointed"], true);
    for secret in ["敏感昵称", "敏感理由", MASTER_KEY, "fixture-bduss"] {
        assert!(!first.all_output.contains(secret), "输出泄漏了：{secret}");
    }

    let second = run_due(&dir, &[]).await;
    assert_eq!((second.code, &second.json["loop_bans"]["due"]), (0, &Value::from(0)));
    assert_eq!(second.json["result"], "nothing_due");
    for out in [&first, &second] {
        assert_eq!(out.json["usage_persisted"], true);
        assert_eq!(out.json["daily_used_tokens"], 321, "用量账本不得归零");
    }

    let state = open(&dir).await;
    let done = state.store.get_loop_ban("due").await.unwrap().unwrap();
    assert_eq!(done.executed_rounds, 1);
    assert!(done.next_run_at > Utc::now() + chrono::Duration::hours(21));
    let later = state.store.get_loop_ban("later").await.unwrap().unwrap();
    assert_eq!((later.executed_rounds, later.last_run_at), (0, None));
    let audits = state.store.list_audit_events(50).await.unwrap();
    assert!(audits.iter().any(|a| a.action == "loop_ban_execute" && a.ok));
    state.store.close().await;
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn include_patrol_runs_enabled_forums_and_respects_pause() {
    let dir = prepared_dir("patrol").await;
    let state = open(&dir).await;
    let mut forum = state.store.get_forum(1001).await.unwrap().unwrap();
    forum.patrol_enabled = true;
    state.store.upsert_forum(&forum).await.unwrap();
    state.store.close().await;
    let d = dir.to_str().unwrap();
    let args = ["--run-due-once", "--include-patrol", "--data-dir", d, "--fixture-mode"];
    let out = run(&args, &[]).await;
    assert_eq!(out.code, 0, "{}", out.all_output);
    assert_eq!(out.json["patrol"]["forums"], 1);

    let state = open(&dir).await;
    state.set_patrol_paused(true).await.unwrap();
    state.store.close().await;
    let out = run(&args, &[]).await;
    assert_eq!(out.json["patrol"]["paused"], true);
    assert_eq!(out.json["patrol"]["forums"], 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn skips_while_locked_and_recovers_after_release() {
    let dir = prepared_dir("lock").await;
    let LockOutcome::Acquired(lock) = try_acquire(&db_url(&dir), Some(&dir)).await.unwrap() else {
        panic!("应能取得锁");
    };
    let busy = run_due(&dir, &[]).await;
    assert_eq!(busy.code, 0);
    assert_eq!(
        busy.json,
        serde_json::json!({ "ok": true, "skipped": true, "reason": "another_instance_running" })
    );
    assert_eq!(rounds(&dir, "due").await, 0);
    drop(lock);

    // 锁文件残留不影响下一次；两个进程同时启动也只执行一次
    let (a, b) = tokio::join!(run_due(&dir, &[]), run_due(&dir, &[]));
    assert_eq!((a.code, b.code), (0, 0), "{}{}", a.all_output, b.all_output);
    assert_eq!(rounds(&dir, "due").await, 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 与桌面端相同的启动方式：只传数据库地址，密钥走环境变量
#[cfg(unix)]
#[tokio::test]
async fn running_app_blocks_due_run_and_stops_quickly_on_terminate() {
    let dir = prepared_dir("app").await;
    let url = db_url(&dir);
    let mut child = command(
        &["--port", "0", "--mode", "desktop_local", "--database-url", &url, "--fixture-mode"],
        &[("TIEBA_PRIME_MASTER_KEY", MASTER_KEY), ("TIEBA_PRIME_LOCAL_TOKEN", TOKEN)],
    )
    .spawn()
    .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.contains("已监听") {
                return;
            }
        }
        panic!("服务没有正常启动");
    })
    .await
    .unwrap();

    let skipped = run_due(&dir, &[]).await;
    assert_eq!(skipped.json["reason"], "another_instance_running");

    let pid = child.id().unwrap().to_string();
    let sent = Command::new("kill").args(["-TERM", &pid]).status().await.unwrap();
    assert!(sent.success());
    let status = tokio::time::timeout(Duration::from_secs(4), child.wait())
        .await
        .expect("收到终止信号后应在数秒内退出")
        .unwrap();
    assert_eq!(status.code(), Some(0), "应为正常退出而不是被强制结束");

    let after = run_due(&dir, &[]).await;
    assert_eq!((after.code, &after.json["skipped"]), (0, &Value::Bool(false)));
    // 应用启动时已处理过到期任务，之后的唤醒不得重复封禁
    assert_eq!(rounds(&dir, "due").await, 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn test_mode_without_both_whitelists_stops_before_touching_data() {
    let dir = prepared_dir("guard").await;
    const MODE: (&str, &str) = ("TIEBA_PRIME_TEST_MODE", "1");
    const FIDS: (&str, &str) = ("TIEBA_PRIME_TEST_ALLOWED_FIDS", "1001");
    const TARGETS: (&str, &str) = ("TIEBA_PRIME_TEST_ALLOWED_TARGETS", "tb.1.dusk");
    let bad_fids = ("TIEBA_PRIME_TEST_ALLOWED_FIDS", "1001,abc");
    let empty = ("TIEBA_PRIME_TEST_ALLOWED_TARGETS", " , ");
    for env in [
        &[MODE][..],
        &[MODE, FIDS],
        &[MODE, TARGETS],
        &[MODE, FIDS, empty],
        &[MODE, bad_fids, TARGETS],
    ] {
        let out = run_due(&dir, env).await;
        assert_eq!(out.code, 4, "{env:?} {}", out.all_output);
        assert_eq!(out.json["reason"], "test_guard_refused");
    }
    // 连数据目录都不存在时，仍先报白名单问题，说明没有读到后面的步骤
    let missing = run(&["--run-due-once", "--data-dir", "/nonexistent-tp"], &[MODE]).await;
    assert_eq!(missing.code, 4);
    assert_eq!(rounds(&dir, "due").await, 0);

    // 白名单外的目标被拒绝；白名单内的正常执行
    let other = ("TIEBA_PRIME_TEST_ALLOWED_TARGETS", "tb.1.someone_else");
    let refused = run_due(&dir, &[MODE, FIDS, other]).await;
    assert_eq!(refused.code, 5, "{}", refused.all_output);
    assert_eq!(rounds(&dir, "due").await, 0);

    // 用过围栏的数据，之后脱离围栏的唤醒一律拒绝
    let state = open(&dir).await;
    state.store.upsert_loop_ban(&task("due", "tb.1.dusk", -5)).await.unwrap();
    state.store.close().await;
    let bare = run_due(&dir, &[]).await;
    assert_eq!((bare.code, &bare.json["reason"]), (4, &Value::from("test_guard_refused")));
    assert_eq!(rounds(&dir, "due").await, 0);
    let ok = run_due(&dir, &[MODE, FIDS, TARGETS]).await;
    assert_eq!(ok.code, 0, "{}", ok.all_output);
    assert_eq!(rounds(&dir, "due").await, 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn missing_data_or_key_never_creates_an_empty_database() {
    let dir = temp_dir("missing");
    let d = dir.to_str().unwrap();
    let args = ["--run-due-once", "--data-dir", d];
    let no_key = run(&args, &[]).await;
    assert_eq!((no_key.code, &no_key.json["reason"]), (3, &Value::from("key_unavailable")));
    std::fs::write(dir.join("master.key"), MASTER_KEY).unwrap();
    let no_db = run(&args, &[]).await;
    assert_eq!((no_db.code, &no_db.json["reason"]), (3, &Value::from("database_unavailable")));
    assert!(!dir.join("tieba-prime.db").exists());
    let bad_args = run(&["--run-due-once", "--data-dir", d, "--nope"], &[]).await;
    assert_eq!((bad_args.code, &bad_args.json["reason"]), (2, &Value::from("invalid_arguments")));
    std::fs::remove_dir_all(dir).unwrap();

    // 密钥与数据不匹配：停止，不执行任何任务
    let dir = prepared_dir("wrongkey").await;
    std::fs::write(dir.join("master.key"), "z".repeat(40)).unwrap();
    let wrong = run_due(&dir, &[]).await;
    assert_eq!((wrong.code, &wrong.json["reason"]), (3, &Value::from("key_unavailable")));
    assert_eq!(rounds(&dir, "due").await, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 即使绕过进程锁，数据库领取也保证同一轮只封禁一次
#[tokio::test]
async fn database_claim_prevents_double_ban() {
    let dir = prepared_dir("claim").await;
    let gateway = Arc::new(ScriptedGateway::default());
    let mut states = Vec::new();
    for _ in 0..4 {
        let mut s = open(&dir).await;
        s.tieba = gateway.clone() as Arc<dyn TiebaGateway>;
        states.push(s);
    }
    let runs = futures_util::future::join_all(states.iter().map(|s| s.run_due_loop_ban_task("due"))).await;
    let executed = runs
        .into_iter()
        .filter(|r| matches!(r, Ok(LoopBanRun::Executed(_))))
        .count();
    assert_eq!((executed, gateway.block_count()), (1, 1));
    assert!(matches!(
        states[0].run_due_loop_ban_task("later").await,
        Ok(LoopBanRun::Skipped)
    ));

    // 执行失败时推迟重试而不是立刻再次到期
    gateway.fail_block_portraits.lock().unwrap().insert("tb.1.dusk".into());
    gateway.fail_role_checks.store(false, Ordering::SeqCst);
    states[0].store.upsert_loop_ban(&task("due", "tb.1.dusk", -5)).await.unwrap();
    assert!(states[0].run_due_loop_ban_task("due").await.is_err());
    assert!(matches!(
        states[1].run_due_loop_ban_task("due").await,
        Ok(LoopBanRun::Skipped)
    ));
    for s in &states {
        s.store.close().await;
    }
    std::fs::remove_dir_all(dir).unwrap();
}
