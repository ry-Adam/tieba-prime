//! 双模持久化存储层：SQLite WAL（桌面/安卓/轻量云端）与 PostgreSQL（高可用云端）
//! 严格使用显式枚举分支 `DbBackend::Sqlite(SqlitePool) | DbBackend::Postgres(PgPool)`，不使用 `AnyPool`。

use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{
    PgPool, Row, SqlitePool,
    postgres::PgPoolOptions,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use tieba_prime_domain::*;
use tieba_prime_engine::{ResolvedNotificationChannel, ResolvedProvider};

use crate::crypto::SecretCipher;

const SQLITE_SCHEMA: &str = include_str!("../../migrations/sqlite/0001_init.sql");
const POSTGRES_SCHEMA: &str = include_str!("../../migrations/postgres/0001_init.sql");

#[derive(Clone)]
pub enum DbBackend {
    Sqlite(SqlitePool),
    Postgres(PgPool),
}

#[derive(Clone)]
pub struct AccountWithSecrets {
    pub account: Account,
    pub bduss: String,
    pub stoken: Option<String>,
}

#[derive(Clone)]
pub struct StoredForum {
    pub forum: Forum,
    pub last_patrol_cursor_tid: Option<i64>,
}

#[derive(Clone)]
pub struct StoredSnapshot {
    pub fid: i64,
    pub fname: String,
    pub portrait: String,
    pub user_name: String,
    pub nick_name: String,
    pub level: u32,
    pub level_name: String,
    pub is_follow: Option<bool>,
    pub sign_days: Option<u32>,
    pub bawu_role: BawuRole,
    pub last_seen_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReviewEnrichment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleaned_content: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image_urls: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationDeliveryRecord {
    pub id: String,
    pub channel_id: String,
    pub channel_name: String,
    pub title: String,
    pub body: String,
    pub status: String,
    pub error: Option<String>,
    pub attempts: u32,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatrolRunRecord {
    pub id: String,
    pub fid: i64,
    pub forum_name: String,
    pub started_at: DateTime<Utc>,
    pub scanned_threads: u32,
    pub scanned_replies: u32,
    pub scanned_images: u32,
    pub cache_hits: u32,
    pub llm_calls: u32,
    pub queued_reviews: u32,
    pub auto_executed: u32,
    pub radar_alerts: u32,
    pub duration_ms: u64,
    pub status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RetentionReport {
    pub deleted_seen_items: u64,
    pub deleted_patrol_runs: u64,
    pub deleted_deliveries: u64,
    pub deleted_audit_events: u64,
    pub deleted_sign_logs: u64,
    pub deleted_thread_bump_logs: u64,
    pub deleted_batch_ban_jobs: u64,
    pub deleted_message_snapshots: u64,
    pub deleted_patrol_watermarks: u64,
    pub deleted_daily_usage_stats: u64,
    pub deleted_user_post_archive: u64,
    pub deleted_confirm_cards: u64,
    pub deleted_history_analysis_cache: u64,
    pub deleted_reviews: u64,
    pub deleted_assistant_messages: u64,
    pub deleted_assistant_sessions: u64,
    pub deleted_user_forum_snapshots: u64,
    pub wal_checkpointed: bool,
}


/// 被动建档或本地曾用名检索用到的用户档案条目。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObservedUserAlias {
    pub portrait: String,
    pub user_id: i64,
    pub tieba_uid: i64,
    pub user_name: String,
    pub nick_name: String,
}

#[derive(Clone)]
pub struct Store {
    pub(crate) backend: DbBackend,
    pub(super) cipher: SecretCipher,
    /// 逛吧规则、文本清洗或用户备注每次改动后递增，供热读缓存判断是否过期
    pub(super) browse_revision: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

mod accounts;
mod assistant_chat;
mod assistant_rp;
mod forums;
mod helpers;
mod message_snapshots;
mod migrations;
mod moderation;
mod patrol_logs;
mod providers_config;
mod retention;
mod rules_lore;
mod settings_kv;
mod users_snapshots;

pub use helpers::{
    AssistantMessageSearchHit, derive_session_title, redact_channel_config,
    sanitize_provider_for_api,
};
pub use message_snapshots::{
    MAX_MESSAGE_SNAPSHOTS_PER_BUCKET, MessageSnapshotRow, is_deleted_placeholder,
    merge_agree_page_with_snapshots, merge_message_page_with_snapshots,
};

use helpers::tighten_sqlite_file_permissions;

impl Store {
    pub async fn connect(database_url: &str, master_key: &str) -> Result<Self> {
        let cipher = SecretCipher::from_master_key(master_key);
        let url_trimmed = database_url.trim();

        let (backend, sqlite_path) = if url_trimmed.starts_with("postgres://")
            || url_trimmed.starts_with("postgresql://")
        {
            let pool = PgPoolOptions::new()
                .max_connections(10)
                .connect(url_trimmed)
                .await
                .context("连接 PostgreSQL 数据库失败")?;
            (DbBackend::Postgres(pool), None)
        } else {
            let normalized = if url_trimmed == ":memory:" || url_trimmed == "sqlite::memory:" {
                "sqlite::memory:".to_string()
            } else if url_trimmed.starts_with("sqlite:") {
                if let Some(path_part) = url_trimmed
                    .strip_prefix("sqlite://")
                    .or_else(|| url_trimmed.strip_prefix("sqlite:"))
                {
                    let file_only = path_part.split('?').next().unwrap_or(path_part);
                    if !file_only.is_empty()
                        && file_only != ":memory:"
                        && let Some(parent) = Path::new(file_only).parent()
                        && !parent.as_os_str().is_empty()
                    {
                        let _ = std::fs::create_dir_all(parent);
                    }
                }
                url_trimmed.to_string()
            } else {
                if let Some(parent) = Path::new(url_trimmed).parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                format!("sqlite://{url_trimmed}?mode=rwc")
            };

            let is_memory = normalized == "sqlite::memory:";
            let opts = SqliteConnectOptions::from_str(&normalized)
                .context("解析 SQLite 数据库地址失败")?
                .create_if_missing(true)
                .journal_mode(if is_memory {
                    SqliteJournalMode::Memory
                } else {
                    SqliteJournalMode::Wal
                })
                .synchronous(SqliteSynchronous::Normal)
                .busy_timeout(std::time::Duration::from_secs(5))
                .foreign_keys(true);

            let max_conn = if is_memory { 1 } else { 8 };
            let sqlite_path = if is_memory {
                None
            } else {
                Some(opts.get_filename().to_path_buf())
            };
            let pool = SqlitePoolOptions::new()
                .max_connections(max_conn)
                .connect_with(opts)
                .await
                .context("连接 SQLite 数据库失败")?;
            if let Some(ref p) = sqlite_path {
                tighten_sqlite_file_permissions(p);
            }
            (DbBackend::Sqlite(pool), sqlite_path)
        };

        let store = Self {
            backend,
            cipher,
            browse_revision: std::sync::Arc::default(),
        };
        store.run_migrations(sqlite_path.as_deref()).await?;
        Ok(store)
    }

    pub fn browse_revision(&self) -> u64 {
        self.browse_revision.load(std::sync::atomic::Ordering::Acquire)
    }

    fn touch_browse_settings(&self) {
        self.browse_revision
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }

    pub fn db_kind(&self) -> &'static str {
        match self.backend {
            DbBackend::Sqlite(_) => "sqlite",
            DbBackend::Postgres(_) => "postgres",
        }
    }


    /// 把 SQLite 预写日志合并回主文件；PostgreSQL 无需处理
    pub async fn checkpoint_wal(&self) -> bool {
        match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
                .execute(pool)
                .await
                .is_ok(),
            DbBackend::Postgres(_) => true,
        }
    }

    pub async fn close(&self) {
        match &self.backend {
            DbBackend::Sqlite(pool) => pool.close().await,
            DbBackend::Postgres(pool) => pool.close().await,
        }
    }

}

#[cfg(test)]
#[path = "tests.rs"]
mod round9_db_tests;
