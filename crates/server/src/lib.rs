//! 贴吧 Prime 统一服务端（Axum API / WS / SQLite+PG 双模 / rust-embed / 可作为独立二进制或移动端内嵌库运行）

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub mod auth;
pub mod ban_portraits;
pub mod capability_registry;
pub mod cli;
pub mod crypto;
pub mod db;
pub mod due_runner;
pub mod embed;
pub mod hot_cache;
pub mod instance_lock;
pub mod ops;
pub mod ops_store;
pub mod bump;
pub mod automation_store;
pub mod history_analysis;
pub mod zip_export;
pub mod routes;
pub mod scheduler;
pub mod state;
pub mod update;
pub mod ws;

use instance_lock::LockOutcome;
pub use routes::build_router;
pub use state::AppState;

pub fn placeholder_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub database_url: String,
    pub mode: String, // "desktop" | "cloud" | "mobile"
    pub local_token: Option<String>,
    pub admin_password: Option<String>,
    pub master_key: String,
    pub fixture_mode: bool,
}

impl std::fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("database_url", &self.database_url)
            .field("mode", &self.mode)
            .field(
                "local_token",
                &self.local_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "admin_password",
                &self.admin_password.as_ref().map(|_| "[REDACTED]"),
            )
            .field("master_key", &"[REDACTED]")
            .field("fixture_mode", &self.fixture_mode)
            .finish()
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 0,
            database_url: "sqlite::memory:".to_string(),
            mode: "desktop".to_string(),
            local_token: None,
            admin_password: None,
            master_key: cli::DEFAULT_MASTER_KEY.to_string(),
            fixture_mode: false,
        }
    }
}

pub struct BoundServer {
    pub addr: SocketAddr,
    pub shutdown_tx: Option<watch::Sender<bool>>,
    /// 服务完全停止（用量已落库、运行锁已释放）后结束
    pub stopped: Option<JoinHandle<()>>,
}

impl BoundServer {
    /// 通知停止并等待收尾，最多等待 `limit`
    pub async fn stop(mut self, limit: Duration) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(true);
        }
        if let Some(stopped) = self.stopped.take()
            && tokio::time::timeout(limit, stopped).await.is_err()
        {
            tracing::warn!("部分任务未能及时结束，直接退出");
        }
    }
}

/// 停止时等待已有连接与在途任务自然结束的时间；桌面端 3 秒后会强制结束进程
const DRAIN_LIMIT: Duration = Duration::from_millis(1_500);
/// 启动时锁被占用（通常是定时唤醒正在执行），每隔这么久重试一次
const LOCK_RETRY_INTERVAL: Duration = Duration::from_secs(2);

/// 单次执行前的测试白名单检查；返回可直接展示的原因
pub fn test_guard_preflight() -> Result<(), String> {
    tieba_prime_tieba::TestWriteGuard::preflight_from_env().map_err(|e| e.to_string())
}

/// 等待停止通知；发送端被丢弃也视为停止，避免后台循环空转
pub(crate) async fn wait_stop(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|stop| *stop).await;
}

pub async fn start_embedded_server(cfg: ServerConfig) -> anyhow::Result<BoundServer> {
    start_server(cfg, None).await
}

pub async fn start_server(
    cfg: ServerConfig,
    data_dir: Option<PathBuf>,
) -> anyhow::Result<BoundServer> {
    let bind_addr: SocketAddr = resolve_bind_addr(&cfg.host, cfg.port).await?;
    let database_url = cfg.database_url.clone();
    // Wave 3C (R5-P2-2): 先抢单实例锁，Busy 时直接拒绝启动第二个可写 HTTP 实例
    let first = instance_lock::try_acquire(&database_url, data_dir.as_deref()).await;
    if matches!(first, Ok(LockOutcome::Busy)) {
        return Err(anyhow::anyhow!(
            "已有另一个 Tieba Prime 实例正在使用该数据库，请先关闭旧实例或使用不同的数据目录"
        ));
    }
    let mut state = AppState::init(cfg).await?;
    if let Some(dir) = &data_dir {
        state.data_dir = Some(dir.clone());
    }
    let app = build_router(state.clone());
    let listener = tokio::net::TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("绑定端口失败：{bind_addr}"))?;
    let addr = listener.local_addr()?;
    let (tx, rx) = watch::channel(false);

    let background = tokio::spawn(run_background(
        state.clone(),
        database_url,
        data_dir,
        first,
        rx.clone(),
    ));

    let stopped = tokio::spawn(async move {
        let mut serve_rx = rx.clone();
        let mut drain_rx = rx;
        let serve = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move { wait_stop(&mut serve_rx).await });
        tokio::select! {
            _ = async { serve.await } => {}
            _ = async {
                wait_stop(&mut drain_rx).await;
                tokio::time::sleep(DRAIN_LIMIT).await;
            } => {}
        }
        if let Err(err) = state.persist_daily_usage().await {
            tracing::warn!("停止前保存今日模型用量失败：{err:#}");
        }
        // 等所有后台任务结束 → archive_queue.drain() → WAL checkpoint 释放运行锁
        let _ = background.await;
        state.store.checkpoint_wal().await;
    });
    Ok(BoundServer {
        addr,
        shutdown_tx: Some(tx),
        stopped: Some(stopped),
    })
}

async fn resolve_bind_addr(host: &str, port: u16) -> anyhow::Result<SocketAddr> {
    let trimmed = host.trim();
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        return Ok(SocketAddr::new(ip, port));
    }
    let bare = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return Ok(SocketAddr::new(ip, port));
    }
    let mut resolved = tokio::net::lookup_host((bare, port))
        .await
        .with_context(|| format!("解析监听地址失败：{host}:{port}"))?;
    resolved
        .next()
        .ok_or_else(|| anyhow::anyhow!("解析监听地址无可用结果：{host}:{port}"))
}

/// 后台任务与运行锁同生命周期：拿到锁才开始调度，停止后等全部句柄收尾再释放
async fn run_background(
    state: AppState,
    database_url: String,
    data_dir: Option<PathBuf>,
    first: anyhow::Result<LockOutcome>,
    mut rx: watch::Receiver<bool>,
) {
    let mut attempt = first;
    let mut announced = false;
    let _lock = loop {
        match attempt {
            Ok(LockOutcome::Acquired(lock)) => break Some(lock),
            Ok(LockOutcome::NotNeeded) => break None,
            Ok(LockOutcome::Busy) => {
                if !announced {
                    tracing::warn!("另一个实例正在处理后台任务，等它结束后再开始自动执行");
                    announced = true;
                }
            }
            Err(err) => {
                // 单条任务仍有数据库领取保护，不因锁不可用而让应用无法使用
                tracing::warn!("当前环境无法使用运行锁，后台任务照常执行：{err:#}");
                break None;
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(LOCK_RETRY_INTERVAL) => {}
            _ = wait_stop(&mut rx) => return,
        }
        attempt = instance_lock::try_acquire(&database_url, data_dir.as_deref()).await;
    };
    let handles = scheduler::spawn_background_schedulers(state.clone(), rx.clone());
    wait_stop(&mut rx).await;
    // 等所有后台任务（patrol / sign / bump / retention / loop_ban 等）在超时上限内收敛
    let _ = tokio::time::timeout(DRAIN_LIMIT, async {
        for h in handles {
            let _ = h.await;
        }
    })
    .await;
    // 停机前排空已入队的异步归档任务，随后立即执行 WAL checkpoint（确保已排空归档完整落盘）
    let _ = tokio::time::timeout(Duration::from_secs(3), state.archive_queue.drain()).await;
    state.store.checkpoint_wal().await;
}

#[cfg(test)]
mod wave3c_tests {
    use super::*;
    use chrono::Utc;
    use tieba_prime_domain::{
        Account, AccountRole, BookmarkItem, ReadHistoryItem, UpdateAssetPlatform,
    };

    #[test]
    fn sensitive_structs_redact_secrets_in_debug() {
        let cfg = ServerConfig {
            local_token: Some("tok_super_secret".into()),
            admin_password: Some("pw_super_secret".into()),
            master_key: "mk_super_secret".into(),
            ..ServerConfig::default()
        };
        let cfg_dbg = format!("{cfg:?}");
        assert!(!cfg_dbg.contains("tok_super_secret"));
        assert!(!cfg_dbg.contains("pw_super_secret"));
        assert!(!cfg_dbg.contains("mk_super_secret"));
        assert!(cfg_dbg.contains("[REDACTED]"));

        let acc_req = routes::accounts::CreateAccountRequest {
            label: Some("qa".into()),
            role: Some(AccountRole::Moderator),
            bduss: "BDUSS_SECRET_123".into(),
            stoken: Some("STOKEN_SECRET_456".into()),
            is_default: Some(true),
        };
        let acc_dbg = format!("{acc_req:?}");
        assert!(!acc_dbg.contains("BDUSS_SECRET_123"));
        assert!(!acc_dbg.contains("STOKEN_SECRET_456"));
        assert!(acc_dbg.contains("[REDACTED]"));

        let login = routes::system::LoginRequest {
            password: "LOGIN_PW_789".into(),
        };
        assert!(!format!("{login:?}").contains("LOGIN_PW_789"));
        assert!(format!("{login:?}").contains("[REDACTED]"));
    }

    #[test]
    fn update_classifier_recognizes_lite_assets() {
        assert_eq!(
            update::classify_asset("TiebaPrime-1.2.3-Lite-win-x64.exe"),
            UpdateAssetPlatform::WindowsPortable
        );
        assert_eq!(
            update::classify_asset("TiebaPrime-1.2.3-Lite-linux-x64.tar.gz"),
            UpdateAssetPlatform::LinuxAppImage
        );
        assert_eq!(
            update::classify_asset("TiebaPrime-1.2.3-Lite-macos-arm64.tar.gz"),
            UpdateAssetPlatform::MacosDmg
        );
    }

    #[test]
    fn hot_cache_does_not_wipe_other_stamp_entries_on_eviction() {
        let cache = hot_cache::HotReadCache::new(Duration::from_secs(30), 2);
        cache.put("k1".into(), (1, 0), std::sync::Arc::new("v1".to_string()));
        std::thread::sleep(Duration::from_millis(2));
        cache.put("k2".into(), (1, 0), std::sync::Arc::new("v2".to_string()));
        std::thread::sleep(Duration::from_millis(2));
        // Inserting with stamp=(2, 0) should evict only the oldest entry (k1), keeping k2
        cache.put("k3".into(), (2, 0), std::sync::Arc::new("v3".to_string()));
        assert!(cache.get::<String>("k2", (1, 0)).is_some());
        assert!(cache.get::<String>("k3", (2, 0)).is_some());
    }

    #[tokio::test]
    async fn multi_account_bookmarks_history_sessions_and_locate_cache_are_isolated() {
        let store = db::Store::connect("sqlite::memory:", "test_master_key_wave3c_123456")
            .await
            .unwrap();
        let now = Utc::now();
        for (id, label) in [("acc_a", "A"), ("acc_b", "B")] {
            store
                .upsert_account(
                    &Account {
                        id: id.into(),
                        label: label.into(),
                        role: AccountRole::Moderator,
                        is_default: id == "acc_a",
                        user_id: 0,
                        tieba_uid: 0,
                        portrait: format!("tb.1.{id}"),
                        user_name: label.into(),
                        nick_name: label.into(),
                        avatar_url: String::new(),
                        is_svip: false,
                        has_stoken: false,
                        health: tieba_prime_domain::AccountHealth::Active,
                        max_block_days: 1,
                        created_at: now,
                        updated_at: now,
                    },
                    "bduss_x",
                    None,
                )
                .await
                .unwrap();
        }
        // Same tid=999 bookmarked independently by A and B
        store
            .upsert_bookmark_for_account(
                "acc_a",
                &BookmarkItem {
                    tid: 999,
                    fid: 1,
                    fname: "f1".into(),
                    title: "A note".into(),
                    author_name: "u".into(),
                    author_portrait: "p".into(),
                    last_floor: 1,
                    last_page: 1,
                    note: "note_a".into(),
                    created_at: now,
                    updated_at: now,
                },
            )
            .await
            .unwrap();
        store
            .upsert_bookmark_for_account(
                "acc_b",
                &BookmarkItem {
                    tid: 999,
                    fid: 1,
                    fname: "f1".into(),
                    title: "B note".into(),
                    author_name: "u".into(),
                    author_portrait: "p".into(),
                    last_floor: 2,
                    last_page: 1,
                    note: "note_b".into(),
                    created_at: now,
                    updated_at: now,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            store.list_bookmarks_for_account("acc_a").await.unwrap()[0].note,
            "note_a"
        );
        assert_eq!(
            store.list_bookmarks_for_account("acc_b").await.unwrap()[0].note,
            "note_b"
        );

        store
            .record_read_history_for_account(
                "acc_a",
                &ReadHistoryItem {
                    tid: 100,
                    fid: 1,
                    fname: "f1".into(),
                    title: "hist_a".into(),
                    author_name: "u".into(),
                    last_page: 1,
                    last_floor: 5,
                    viewed_at: now,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            store
                .list_read_history_for_account("acc_a", 10)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(
            store
                .list_read_history_for_account("acc_b", 10)
                .await
                .unwrap()
                .is_empty()
        );

        // Assistant sessions isolated per account
        let msg_a = tieba_prime_domain::AssistantChatMessage {
            id: "m1".into(),
            session_id: "s_a".into(),
            role: "user".into(),
            content: "hello from A".into(),
            thinking: None,
            tool_steps: Vec::new(),
            confirm_cards: Vec::new(),
            deep_links: Vec::new(),
            attachments: Vec::new(),
            swipes: Vec::new(),
            swipe_index: 0,
            triggered_lore: Vec::new(),
            created_at: now,
        };
        store
            .append_assistant_message_for_account("acc_a", &msg_a)
            .await
            .unwrap();
        assert_eq!(
            store
                .list_assistant_sessions_for_account("acc_a", 10)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(
            store
                .list_assistant_sessions_for_account("acc_b", 10)
                .await
                .unwrap()
                .is_empty()
        );

        // delete_account cascades bookmarks, read_history, assistant_sessions
        assert!(store.delete_account("acc_a").await.unwrap());
        assert!(
            store
                .list_bookmarks_for_account("acc_a")
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store.list_bookmarks_for_account("acc_b").await.unwrap().len(),
            1
        );
        assert!(
            store
                .list_read_history_for_account("acc_a", 10)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .list_assistant_sessions_for_account("acc_a", 10)
                .await
                .unwrap()
                .is_empty()
        );

        // LocatePidCache scoped per account
        let cache = state::LocatePidCache::default();
        cache.put_for_account("acc_a", 42, false, 7, Some(3)).await;
        assert_eq!(
            cache.get_for_account("acc_a", 42, false, 7).await,
            Some(Some(3))
        );
        assert_eq!(cache.get_for_account("acc_b", 42, false, 7).await, None);
    }

    #[tokio::test]
    async fn extra_terms_match_beyond_120_chars_and_archive_delete_works() {
        let store = db::Store::connect("sqlite::memory:", "test_master_key_wave3c_123456")
            .await
            .unwrap();
        let long_body = format!("prefix {} target_tail_token", "字".repeat(160));
        let snap = tieba_prime_domain::ContentSnapshot {
            id: "snap_555_1".into(),
            fid: 10,
            fname: "测试吧".into(),
            tid: 555,
            pid: Some(1),
            cid: None,
            floor: Some(1),
            portrait: "tb.1.u".into(),
            author_name: "作者".into(),
            title: "长帖标题".into(),
            content: long_body,
            images: Vec::new(),
            source: "browse".into(),
            created_at: Utc::now(),
        };
        store
            .upsert_archived_posts_batch(&[(snap, 1, "browse".to_string())])
            .await
            .unwrap();
        let (hits, _) = store
            .search_archived_posts_fts("prefix target_tail_token", None, 10)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].tid, 555);
        // LIKE wildcard escaping: literal '%' should NOT match normal text
        let wild_hits = store
            .search_local_archived_threads("%", None, 10)
            .await
            .unwrap();
        assert!(wild_hits.is_empty());
        // Delete archived thread
        let (deleted_posts, _) = store.delete_archived_thread(555).await.unwrap();
        assert!(deleted_posts >= 1);
        let (after, _) = store
            .search_archived_posts_fts("prefix", None, 10)
            .await
            .unwrap();
        assert!(after.is_empty());
    }
}
