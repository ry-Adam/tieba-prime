use super::helpers::*;
use super::*;

pub(super) const CURRENT_SQLITE_SCHEMA_VERSION: i64 = 1;
pub(super) const MAX_PRE_MIGRATION_BACKUPS: usize = 3;

fn backup_file_prefix(db_path: &Path) -> Option<String> {
    let file_name = db_path.file_name()?.to_str()?;
    Some(format!("{file_name}.bak-v"))
}

fn next_backup_path(db_path: &Path, old_version: i64, unix_ts: u64) -> Option<std::path::PathBuf> {
    let parent = db_path.parent().unwrap_or_else(|| Path::new("."));
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let file_name = db_path.file_name()?.to_str()?;
    let base = parent.join(format!("{file_name}.bak-v{old_version}-{unix_ts}"));
    if !base.exists() {
        return Some(base);
    }
    for seq in 1..1000u32 {
        let candidate = parent.join(format!("{file_name}.bak-v{old_version}-{unix_ts}-{seq}"));
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

pub(super) fn prune_old_db_backups(db_path: &Path, keep: usize) -> usize {
    let Some(prefix) = backup_file_prefix(db_path) else {
        return 0;
    };
    let parent = db_path.parent().unwrap_or_else(|| Path::new("."));
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return 0;
    };
    let mut backups: Vec<(std::time::SystemTime, String, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let name = entry.file_name().into_string().ok()?;
            if !name.starts_with(&prefix) {
                return None;
            }
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((mtime, name, path))
        })
        .collect();
    backups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let mut removed = 0usize;
    for (_, _, path) in backups.into_iter().skip(keep) {
        if std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

async fn maybe_backup_sqlite_before_migration(
    pool: &SqlitePool,
    sqlite_path: Option<&Path>,
) -> Option<std::path::PathBuf> {
    let db_path = sqlite_path?;
    if !db_path.exists() {
        return None;
    }

    let table_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
            .fetch_one(pool)
            .await
            .ok()?;
    if table_count <= 0 {
        return None;
    }

    let current_version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(pool)
        .await
        .ok()?;
    if current_version >= CURRENT_SQLITE_SCHEMA_VERSION {
        return None;
    }

    let unix_ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup_path = next_backup_path(db_path, current_version, unix_ts)?;
    let backup_str = backup_path.to_string_lossy().to_string();

    if let Err(err) = sqlx::query("VACUUM INTO ?1")
        .bind(&backup_str)
        .execute(pool)
        .await
    {
        tracing::warn!(
            db = %db_path.display(),
            backup = %backup_path.display(),
            error = %err,
            "SQLite 迁移前自动备份失败，继续执行幂等迁移"
        );
        return None;
    }

    tighten_sqlite_file_permissions(&backup_path);
    let pruned = prune_old_db_backups(db_path, MAX_PRE_MIGRATION_BACKUPS);
    tracing::info!(
        db = %db_path.display(),
        backup = %backup_path.display(),
        from_version = current_version,
        to_version = CURRENT_SQLITE_SCHEMA_VERSION,
        pruned,
        "已创建 SQLite 迁移前自动备份"
    );
    Some(backup_path)
}

impl Store {
    pub(super) async fn run_migrations(&self, sqlite_path: Option<&Path>) -> Result<()> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let _ = maybe_backup_sqlite_before_migration(pool, sqlite_path).await;
                for stmt in split_sql_statements(SQLITE_SCHEMA) {
                    sqlx::query(stmt)
                        .execute(pool)
                        .await
                        .with_context(|| format!("执行 SQLite 建表语句失败：{stmt}"))?;
                }
                let extras = [
                    "UPDATE accounts SET is_default = 0 WHERE is_default = 1 AND id NOT IN (SELECT id FROM accounts WHERE is_default = 1 ORDER BY created_at DESC LIMIT 1)",
                    "CREATE UNIQUE INDEX IF NOT EXISTS idx_accounts_single_default ON accounts (is_default) WHERE is_default = 1",
                    "CREATE TABLE IF NOT EXISTS confirm_cards (token TEXT PRIMARY KEY, status TEXT NOT NULL, payload_json TEXT NOT NULL, expires_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS app_settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS notification_deliveries (id TEXT PRIMARY KEY, channel_id TEXT NOT NULL, channel_name TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL, status TEXT NOT NULL, error TEXT, attempts INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_notification_deliveries_created ON notification_deliveries (created_at)",
                    "CREATE TABLE IF NOT EXISTS patrol_thread_watermarks (fid INTEGER NOT NULL, tid INTEGER NOT NULL, last_reply_count INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL, PRIMARY KEY (fid, tid))",
                    "CREATE TABLE IF NOT EXISTS patrol_runs (id TEXT PRIMARY KEY, fid INTEGER NOT NULL, forum_name TEXT NOT NULL, started_at TEXT NOT NULL, scanned_threads INTEGER NOT NULL DEFAULT 0, scanned_replies INTEGER NOT NULL DEFAULT 0, scanned_images INTEGER NOT NULL DEFAULT 0, cache_hits INTEGER NOT NULL DEFAULT 0, llm_calls INTEGER NOT NULL DEFAULT 0, queued_reviews INTEGER NOT NULL DEFAULT 0, auto_executed INTEGER NOT NULL DEFAULT 0, radar_alerts INTEGER NOT NULL DEFAULT 0, duration_ms INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_patrol_runs_started ON patrol_runs (started_at)",
                    "CREATE TABLE IF NOT EXISTS daily_usage_stats (usage_date TEXT PRIMARY KEY, used_tokens INTEGER NOT NULL DEFAULT 0, prompt_tokens INTEGER NOT NULL DEFAULT 0, cached_input_tokens INTEGER NOT NULL DEFAULT 0, cache_creation_tokens INTEGER NOT NULL DEFAULT 0, completion_tokens INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS sign_configs (account_id TEXT PRIMARY KEY, payload_json TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS sign_logs (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, sign_date_cst TEXT NOT NULL, fid INTEGER NOT NULL, fname TEXT NOT NULL, status TEXT NOT NULL, exp_gain INTEGER NOT NULL DEFAULT 0, continuous_days INTEGER NOT NULL DEFAULT 0, rank_num INTEGER NOT NULL DEFAULT 0, attempt INTEGER NOT NULL DEFAULT 1, message TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, UNIQUE(account_id, sign_date_cst, fid))",
                    "CREATE INDEX IF NOT EXISTS idx_sign_logs_account_date ON sign_logs(account_id, sign_date_cst)",
                    "CREATE TABLE IF NOT EXISTS bookmarks (account_id TEXT NOT NULL DEFAULT '', tid INTEGER NOT NULL, fid INTEGER NOT NULL, fname TEXT NOT NULL, title TEXT NOT NULL, author_name TEXT NOT NULL DEFAULT '', author_portrait TEXT NOT NULL DEFAULT '', last_floor INTEGER NOT NULL DEFAULT 1, last_page INTEGER NOT NULL DEFAULT 1, note TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (account_id, tid))",
                    "CREATE TABLE IF NOT EXISTS read_history (account_id TEXT NOT NULL DEFAULT '', tid INTEGER NOT NULL, fid INTEGER NOT NULL, fname TEXT NOT NULL, title TEXT NOT NULL, author_name TEXT NOT NULL DEFAULT '', last_page INTEGER NOT NULL DEFAULT 1, last_floor INTEGER NOT NULL DEFAULT 1, viewed_at TEXT NOT NULL, PRIMARY KEY (account_id, tid))",
                    // Round 8: 定时维护任务与执行日志
                    "CREATE TABLE IF NOT EXISTS thread_bump_tasks (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, fid INTEGER NOT NULL, fname TEXT NOT NULL, tid INTEGER NOT NULL, thread_title TEXT NOT NULL, interval_hours INTEGER NOT NULL, daily_cap INTEGER NOT NULL DEFAULT 5, max_rounds INTEGER, executed_rounds INTEGER NOT NULL DEFAULT 0, messages_json TEXT NOT NULL, next_msg_index INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL, lease_until TEXT, consecutive_errors INTEGER NOT NULL DEFAULT 0, last_run_at TEXT, next_run_at TEXT, last_error TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, UNIQUE(account_id, fid, tid))",
                    "CREATE INDEX IF NOT EXISTS idx_thread_bump_due ON thread_bump_tasks(status, next_run_at)",
                    "CREATE INDEX IF NOT EXISTS idx_thread_bump_account ON thread_bump_tasks(account_id, status)",
                    "CREATE TABLE IF NOT EXISTS thread_bump_logs (id TEXT PRIMARY KEY, task_id TEXT NOT NULL, account_id TEXT NOT NULL, fid INTEGER NOT NULL, tid INTEGER NOT NULL, pid INTEGER, content_preview TEXT NOT NULL, content_norm TEXT NOT NULL DEFAULT '', status TEXT NOT NULL, error TEXT, created_at TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_thread_bump_logs_task ON thread_bump_logs(task_id, created_at DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_thread_bump_logs_account_day ON thread_bump_logs(account_id, created_at)",
                    // Round 8: 离线存档同步游标表
                    "CREATE TABLE IF NOT EXISTS archive_sync_state (tid INTEGER PRIMARY KEY, fid INTEGER NOT NULL, fname TEXT NOT NULL, title TEXT NOT NULL, author_name TEXT NOT NULL DEFAULT '', post_count INTEGER NOT NULL DEFAULT 0, last_synced_floor INTEGER NOT NULL DEFAULT 0, last_synced_page INTEGER NOT NULL DEFAULT 0, last_synced_at TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_archive_sync_state_synced ON archive_sync_state(last_synced_at DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_archive_sync_state_fid ON archive_sync_state(fid, last_synced_at DESC)",
                    // Round 8: SQLite FTS5 全文检索虚表与同步触发器（bundled libsqlite3-sys 默认开启 FTS5）
                    "CREATE VIRTUAL TABLE IF NOT EXISTS user_post_archive_fts USING fts5(title, content, nick_name, fname, content='user_post_archive', content_rowid='rowid', tokenize='trigram')",
                    "CREATE TRIGGER IF NOT EXISTS user_post_archive_ai AFTER INSERT ON user_post_archive BEGIN INSERT INTO user_post_archive_fts(rowid, title, content, nick_name, fname) VALUES (new.rowid, new.title, new.content, new.nick_name, new.fname); END",
                    "CREATE TRIGGER IF NOT EXISTS user_post_archive_ad AFTER DELETE ON user_post_archive BEGIN INSERT INTO user_post_archive_fts(user_post_archive_fts, rowid, title, content, nick_name, fname) VALUES ('delete', old.rowid, old.title, old.content, old.nick_name, old.fname); END",
                    "CREATE TRIGGER IF NOT EXISTS user_post_archive_au AFTER UPDATE ON user_post_archive BEGIN INSERT INTO user_post_archive_fts(user_post_archive_fts, rowid, title, content, nick_name, fname) VALUES ('delete', old.rowid, old.title, old.content, old.nick_name, old.fname); INSERT INTO user_post_archive_fts(rowid, title, content, nick_name, fname) VALUES (new.rowid, new.title, new.content, new.nick_name, new.fname); END",
                    // Round 9: 吧专属历史分析画像与分析结果缓存表
                    "CREATE TABLE IF NOT EXISTS forum_analysis_profiles (fid INTEGER PRIMARY KEY, fname TEXT NOT NULL, profile_json TEXT NOT NULL, profile_hash TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 0, version INTEGER NOT NULL DEFAULT 1, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS user_history_analysis_cache (portrait TEXT NOT NULL, fid INTEGER NOT NULL, profile_hash TEXT NOT NULL, result_json TEXT NOT NULL, expires_at TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (portrait, fid, profile_hash))",
                    "CREATE INDEX IF NOT EXISTS idx_uhac_expires ON user_history_analysis_cache(expires_at)",
                    // Wave 1D: 消息本地持久化防删留存快照表
                    "CREATE TABLE IF NOT EXISTS message_snapshots (account_id TEXT NOT NULL, kind TEXT NOT NULL, dedupe_key TEXT NOT NULL, tid INTEGER NOT NULL DEFAULT 0, pid INTEGER NOT NULL DEFAULT 0, fid INTEGER NOT NULL DEFAULT 0, fname TEXT NOT NULL DEFAULT '', thread_title TEXT NOT NULL DEFAULT '', content TEXT NOT NULL DEFAULT '', quote_content TEXT NOT NULL DEFAULT '', author_name TEXT NOT NULL DEFAULT '', author_portrait TEXT NOT NULL DEFAULT '', created_ts INTEGER NOT NULL DEFAULT 0, payload_json TEXT NOT NULL, upstream_deleted INTEGER NOT NULL DEFAULT 0, first_seen_at TEXT NOT NULL, last_seen_at TEXT NOT NULL, PRIMARY KEY (account_id, kind, dedupe_key))",
                    "CREATE INDEX IF NOT EXISTS idx_msg_snap_acct_kind_ts ON message_snapshots(account_id, kind, created_ts DESC)",
                    // Wave 2A: AI 助手会话元数据、长期记忆与动态用户侧写
                    "CREATE TABLE IF NOT EXISTS assistant_sessions (session_id TEXT PRIMARY KEY, title TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS assistant_memories (id TEXT PRIMARY KEY, category TEXT NOT NULL, content TEXT NOT NULL, source_session_id TEXT, enabled INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_assistant_memories_updated ON assistant_memories(updated_at DESC)",
                    "CREATE TABLE IF NOT EXISTS assistant_user_profiles (profile_key TEXT PRIMARY KEY, summary TEXT NOT NULL, auto_generated INTEGER NOT NULL DEFAULT 1, updated_at TEXT NOT NULL)",
                    // Wave 2 RP: 统一 SillyTavern 兼容角色卡、用户人设、预设、世界书包元信息与会话 RP 状态
                    "CREATE TABLE IF NOT EXISTS rp_characters (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS rp_personas (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS rp_presets (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS rp_lore_packs (pack_id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS assistant_session_rp (session_id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL)",
                ];
                for stmt in extras {
                    sqlx::query(stmt)
                        .execute(pool)
                        .await
                        .with_context(|| format!("执行 SQLite 增量建表失败：{stmt}"))?;
                }
                // 兼容旧数据库缺少的列
                for (table, column, stmt) in [
                    (
                        "forums",
                        "patrol_interval_secs",
                        "ALTER TABLE forums ADD COLUMN patrol_interval_secs INTEGER NOT NULL DEFAULT 180",
                    ),
                    (
                        "forums",
                        "mod_check_status",
                        "ALTER TABLE forums ADD COLUMN mod_check_status TEXT NOT NULL DEFAULT 'confirmed'",
                    ),
                    (
                        "model_providers",
                        "thinking_effort",
                        "ALTER TABLE model_providers ADD COLUMN thinking_effort TEXT NOT NULL DEFAULT 'auto'",
                    ),
                    (
                        "forums",
                        "thread_num",
                        "ALTER TABLE forums ADD COLUMN thread_num INTEGER NOT NULL DEFAULT 0",
                    ),
                    (
                        "forums",
                        "nav_tabs_json",
                        "ALTER TABLE forums ADD COLUMN nav_tabs_json TEXT NOT NULL DEFAULT '[]'",
                    ),
                    (
                        "assistant_messages",
                        "tool_steps_json",
                        "ALTER TABLE assistant_messages ADD COLUMN tool_steps_json TEXT",
                    ),
                    (
                        "user_alias_history",
                        "user_id",
                        "ALTER TABLE user_alias_history ADD COLUMN user_id INTEGER NOT NULL DEFAULT 0",
                    ),
                    (
                        "user_alias_history",
                        "tieba_uid",
                        "ALTER TABLE user_alias_history ADD COLUMN tieba_uid INTEGER NOT NULL DEFAULT 0",
                    ),
                    (
                        "user_alias_history",
                        "user_name",
                        "ALTER TABLE user_alias_history ADD COLUMN user_name TEXT NOT NULL DEFAULT ''",
                    ),
                    (
                        "review_queue",
                        "account_id",
                        "ALTER TABLE review_queue ADD COLUMN account_id TEXT",
                    ),
                    (
                        "assistant_sessions",
                        "account_id",
                        "ALTER TABLE assistant_sessions ADD COLUMN account_id TEXT NOT NULL DEFAULT ''",
                    ),
                    (
                        "assistant_messages",
                        "swipes_json",
                        "ALTER TABLE assistant_messages ADD COLUMN swipes_json TEXT",
                    ),
                    (
                        "assistant_messages",
                        "swipe_index",
                        "ALTER TABLE assistant_messages ADD COLUMN swipe_index INTEGER NOT NULL DEFAULT 0",
                    ),
                    (
                        "assistant_messages",
                        "triggered_lore_json",
                        "ALTER TABLE assistant_messages ADD COLUMN triggered_lore_json TEXT",
                    ),
                ] {
                    if let Err(err) = sqlx::query(stmt).execute(pool).await
                        && !err
                            .to_string()
                            .to_ascii_lowercase()
                            .contains("duplicate column")
                    {
                        return Err(err)
                            .with_context(|| format!("升级 SQLite {table}.{column} 列失败"));
                    }
                }
                // Wave 3C: 旧版 bookmarks / read_history 无 account_id 时重建为 (account_id, tid) 联合主键
                let sole_account_id: String = {
                    let row = sqlx::query("SELECT COUNT(*) AS cnt, MIN(id) AS min_id FROM accounts")
                        .fetch_one(pool)
                        .await?;
                    let cnt: i64 = row.try_get("cnt").unwrap_or(0);
                    if cnt == 1 {
                        row.try_get::<Option<String>, _>("min_id")
                            .ok()
                            .flatten()
                            .unwrap_or_default()
                    } else {
                        String::new()
                    }
                };
                let bookmarks_has_acct = sqlx::query("PRAGMA table_info(bookmarks)")
                    .fetch_all(pool)
                    .await?
                    .iter()
                    .any(|r| r.try_get::<String, _>("name").ok().as_deref() == Some("account_id"));
                if !bookmarks_has_acct {
                    let mut tx = pool.begin().await?;
                    sqlx::query(
                        "CREATE TABLE bookmarks_v2 (account_id TEXT NOT NULL DEFAULT '', tid INTEGER NOT NULL, fid INTEGER NOT NULL, fname TEXT NOT NULL, title TEXT NOT NULL, author_name TEXT NOT NULL DEFAULT '', author_portrait TEXT NOT NULL DEFAULT '', last_floor INTEGER NOT NULL DEFAULT 1, last_page INTEGER NOT NULL DEFAULT 1, note TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (account_id, tid))",
                    )
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query(
                        "INSERT INTO bookmarks_v2 (account_id, tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at) \
                         SELECT ?1, tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at FROM bookmarks",
                    )
                    .bind(&sole_account_id)
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query("DROP TABLE bookmarks").execute(&mut *tx).await?;
                    sqlx::query("ALTER TABLE bookmarks_v2 RENAME TO bookmarks")
                        .execute(&mut *tx)
                        .await?;
                    tx.commit().await?;
                }
                let history_has_acct = sqlx::query("PRAGMA table_info(read_history)")
                    .fetch_all(pool)
                    .await?
                    .iter()
                    .any(|r| r.try_get::<String, _>("name").ok().as_deref() == Some("account_id"));
                if !history_has_acct {
                    let mut tx = pool.begin().await?;
                    sqlx::query(
                        "CREATE TABLE read_history_v2 (account_id TEXT NOT NULL DEFAULT '', tid INTEGER NOT NULL, fid INTEGER NOT NULL, fname TEXT NOT NULL, title TEXT NOT NULL, author_name TEXT NOT NULL DEFAULT '', last_page INTEGER NOT NULL DEFAULT 1, last_floor INTEGER NOT NULL DEFAULT 1, viewed_at TEXT NOT NULL, PRIMARY KEY (account_id, tid))",
                    )
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query(
                        "INSERT INTO read_history_v2 (account_id, tid, fid, fname, title, author_name, last_page, last_floor, viewed_at) \
                         SELECT ?1, tid, fid, fname, title, author_name, last_page, last_floor, viewed_at FROM read_history",
                    )
                    .bind(&sole_account_id)
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query("DROP TABLE read_history").execute(&mut *tx).await?;
                    sqlx::query("ALTER TABLE read_history_v2 RENAME TO read_history")
                        .execute(&mut *tx)
                        .await?;
                    tx.commit().await?;
                }
                if !sole_account_id.is_empty() {
                    sqlx::query("UPDATE assistant_sessions SET account_id = ?1 WHERE account_id = ''")
                        .bind(&sole_account_id)
                        .execute(pool)
                        .await?;
                }
                for idx_stmt in [
                    "CREATE INDEX IF NOT EXISTS idx_read_history_viewed ON read_history(account_id, viewed_at DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_assistant_sessions_account ON assistant_sessions(account_id, updated_at DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_user_alias_user_name ON user_alias_history (user_name)",
                    "CREATE INDEX IF NOT EXISTS idx_user_alias_tieba_uid ON user_alias_history (tieba_uid)",
                    "UPDATE review_queue SET status = 'pending' WHERE status = 'processing'",
                ] {
                    sqlx::query(idx_stmt)
                        .execute(pool)
                        .await
                        .with_context(|| format!("执行 SQLite 增量索引失败：{idx_stmt}"))?;
                }
                let set_version_sql = format!("PRAGMA user_version = {CURRENT_SQLITE_SCHEMA_VERSION}");
                sqlx::query(&set_version_sql)
                    .execute(pool)
                    .await
                    .context("更新 SQLite user_version 失败")?;
            }
            DbBackend::Postgres(pool) => {
                for stmt in split_sql_statements(POSTGRES_SCHEMA) {
                    sqlx::query(stmt)
                        .execute(pool)
                        .await
                        .with_context(|| format!("执行 PostgreSQL 建表语句失败：{stmt}"))?;
                }
                let extras = [
                    "UPDATE accounts SET is_default = FALSE WHERE is_default = TRUE AND id NOT IN (SELECT id FROM accounts WHERE is_default = TRUE ORDER BY created_at DESC LIMIT 1)",
                    "CREATE UNIQUE INDEX IF NOT EXISTS idx_accounts_single_default ON accounts (is_default) WHERE is_default = TRUE",
                    "CREATE TABLE IF NOT EXISTS confirm_cards (token TEXT PRIMARY KEY, status TEXT NOT NULL, payload_json TEXT NOT NULL, expires_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS app_settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS notification_deliveries (id TEXT PRIMARY KEY, channel_id TEXT NOT NULL, channel_name TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL, status TEXT NOT NULL, error TEXT, attempts INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_notification_deliveries_created ON notification_deliveries (created_at)",
                    "CREATE TABLE IF NOT EXISTS patrol_thread_watermarks (fid BIGINT NOT NULL, tid BIGINT NOT NULL, last_reply_count BIGINT NOT NULL DEFAULT 0, updated_at TEXT NOT NULL, PRIMARY KEY (fid, tid))",
                    "CREATE TABLE IF NOT EXISTS patrol_runs (id TEXT PRIMARY KEY, fid BIGINT NOT NULL, forum_name TEXT NOT NULL, started_at TEXT NOT NULL, scanned_threads INTEGER NOT NULL DEFAULT 0, scanned_replies INTEGER NOT NULL DEFAULT 0, scanned_images INTEGER NOT NULL DEFAULT 0, cache_hits INTEGER NOT NULL DEFAULT 0, llm_calls INTEGER NOT NULL DEFAULT 0, queued_reviews INTEGER NOT NULL DEFAULT 0, auto_executed INTEGER NOT NULL DEFAULT 0, radar_alerts INTEGER NOT NULL DEFAULT 0, duration_ms BIGINT NOT NULL DEFAULT 0, status TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_patrol_runs_started ON patrol_runs (started_at)",
                    "CREATE TABLE IF NOT EXISTS daily_usage_stats (usage_date TEXT PRIMARY KEY, used_tokens BIGINT NOT NULL DEFAULT 0, prompt_tokens BIGINT NOT NULL DEFAULT 0, cached_input_tokens BIGINT NOT NULL DEFAULT 0, cache_creation_tokens BIGINT NOT NULL DEFAULT 0, completion_tokens BIGINT NOT NULL DEFAULT 0, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS sign_configs (account_id TEXT PRIMARY KEY, payload_json TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS sign_logs (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, sign_date_cst TEXT NOT NULL, fid BIGINT NOT NULL, fname TEXT NOT NULL, status TEXT NOT NULL, exp_gain BIGINT NOT NULL DEFAULT 0, continuous_days BIGINT NOT NULL DEFAULT 0, rank_num BIGINT NOT NULL DEFAULT 0, attempt INTEGER NOT NULL DEFAULT 1, message TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, UNIQUE(account_id, sign_date_cst, fid))",
                    "CREATE INDEX IF NOT EXISTS idx_sign_logs_account_date ON sign_logs(account_id, sign_date_cst)",
                    "CREATE TABLE IF NOT EXISTS bookmarks (account_id TEXT NOT NULL DEFAULT '', tid BIGINT NOT NULL, fid BIGINT NOT NULL, fname TEXT NOT NULL, title TEXT NOT NULL, author_name TEXT NOT NULL DEFAULT '', author_portrait TEXT NOT NULL DEFAULT '', last_floor BIGINT NOT NULL DEFAULT 1, last_page INTEGER NOT NULL DEFAULT 1, note TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (account_id, tid))",
                    "CREATE TABLE IF NOT EXISTS read_history (account_id TEXT NOT NULL DEFAULT '', tid BIGINT NOT NULL, fid BIGINT NOT NULL, fname TEXT NOT NULL, title TEXT NOT NULL, author_name TEXT NOT NULL DEFAULT '', last_page INTEGER NOT NULL DEFAULT 1, last_floor BIGINT NOT NULL DEFAULT 1, viewed_at TEXT NOT NULL, PRIMARY KEY (account_id, tid))",
                    // Round 8: 定时维护任务与执行日志（PG 分支）
                    "CREATE TABLE IF NOT EXISTS thread_bump_tasks (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, fid BIGINT NOT NULL, fname TEXT NOT NULL, tid BIGINT NOT NULL, thread_title TEXT NOT NULL, interval_hours INTEGER NOT NULL, daily_cap INTEGER NOT NULL DEFAULT 5, max_rounds INTEGER, executed_rounds INTEGER NOT NULL DEFAULT 0, messages_json TEXT NOT NULL, next_msg_index INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL, lease_until TEXT, consecutive_errors INTEGER NOT NULL DEFAULT 0, last_run_at TEXT, next_run_at TEXT, last_error TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, UNIQUE(account_id, fid, tid))",
                    "CREATE INDEX IF NOT EXISTS idx_thread_bump_due ON thread_bump_tasks(status, next_run_at)",
                    "CREATE INDEX IF NOT EXISTS idx_thread_bump_account ON thread_bump_tasks(account_id, status)",
                    "CREATE TABLE IF NOT EXISTS thread_bump_logs (id TEXT PRIMARY KEY, task_id TEXT NOT NULL, account_id TEXT NOT NULL, fid BIGINT NOT NULL, tid BIGINT NOT NULL, pid BIGINT, content_preview TEXT NOT NULL, content_norm TEXT NOT NULL DEFAULT '', status TEXT NOT NULL, error TEXT, created_at TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_thread_bump_logs_task ON thread_bump_logs(task_id, created_at DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_thread_bump_logs_account_day ON thread_bump_logs(account_id, created_at)",
                    // Round 8: 离线存档同步游标表（PG 分支）
                    "CREATE TABLE IF NOT EXISTS archive_sync_state (tid BIGINT PRIMARY KEY, fid BIGINT NOT NULL, fname TEXT NOT NULL, title TEXT NOT NULL, author_name TEXT NOT NULL DEFAULT '', post_count INTEGER NOT NULL DEFAULT 0, last_synced_floor BIGINT NOT NULL DEFAULT 0, last_synced_page INTEGER NOT NULL DEFAULT 0, last_synced_at TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_archive_sync_state_synced ON archive_sync_state(last_synced_at DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_archive_sync_state_fid ON archive_sync_state(fid, last_synced_at DESC)",
                    // Round 9: 吧专属历史分析画像与分析结果缓存表（PG 分支）
                    "CREATE TABLE IF NOT EXISTS forum_analysis_profiles (fid BIGINT PRIMARY KEY, fname TEXT NOT NULL, profile_json TEXT NOT NULL, profile_hash TEXT NOT NULL, enabled BOOLEAN NOT NULL DEFAULT FALSE, version INTEGER NOT NULL DEFAULT 1, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS user_history_analysis_cache (portrait TEXT NOT NULL, fid BIGINT NOT NULL, profile_hash TEXT NOT NULL, result_json TEXT NOT NULL, expires_at TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (portrait, fid, profile_hash))",
                    "CREATE INDEX IF NOT EXISTS idx_uhac_expires ON user_history_analysis_cache(expires_at)",
                    // Wave 1D: 消息本地持久化防删留存快照表（PG 分支）
                    "CREATE TABLE IF NOT EXISTS message_snapshots (account_id TEXT NOT NULL, kind TEXT NOT NULL, dedupe_key TEXT NOT NULL, tid BIGINT NOT NULL DEFAULT 0, pid BIGINT NOT NULL DEFAULT 0, fid BIGINT NOT NULL DEFAULT 0, fname TEXT NOT NULL DEFAULT '', thread_title TEXT NOT NULL DEFAULT '', content TEXT NOT NULL DEFAULT '', quote_content TEXT NOT NULL DEFAULT '', author_name TEXT NOT NULL DEFAULT '', author_portrait TEXT NOT NULL DEFAULT '', created_ts BIGINT NOT NULL DEFAULT 0, payload_json TEXT NOT NULL, upstream_deleted INTEGER NOT NULL DEFAULT 0, first_seen_at TEXT NOT NULL, last_seen_at TEXT NOT NULL, PRIMARY KEY (account_id, kind, dedupe_key))",
                    "CREATE INDEX IF NOT EXISTS idx_msg_snap_acct_kind_ts ON message_snapshots(account_id, kind, created_ts DESC)",
                    // Wave 2A: AI 助手会话元数据、长期记忆与动态用户侧写（PG 分支）
                    "CREATE TABLE IF NOT EXISTS assistant_sessions (session_id TEXT PRIMARY KEY, title TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS assistant_memories (id TEXT PRIMARY KEY, category TEXT NOT NULL, content TEXT NOT NULL, source_session_id TEXT, enabled BOOLEAN NOT NULL DEFAULT TRUE, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
                    "CREATE INDEX IF NOT EXISTS idx_assistant_memories_updated ON assistant_memories(updated_at DESC)",
                    "CREATE TABLE IF NOT EXISTS assistant_user_profiles (profile_key TEXT PRIMARY KEY, summary TEXT NOT NULL, auto_generated BOOLEAN NOT NULL DEFAULT TRUE, updated_at TEXT NOT NULL)",
                    "ALTER TABLE forums ADD COLUMN IF NOT EXISTS patrol_interval_secs INTEGER NOT NULL DEFAULT 180",
                    "ALTER TABLE forums ADD COLUMN IF NOT EXISTS mod_check_status TEXT NOT NULL DEFAULT 'confirmed'",
                    "ALTER TABLE forums ADD COLUMN IF NOT EXISTS thread_num BIGINT NOT NULL DEFAULT 0",
                    "ALTER TABLE forums ADD COLUMN IF NOT EXISTS nav_tabs_json TEXT NOT NULL DEFAULT '[]'",
                    "ALTER TABLE model_providers ADD COLUMN IF NOT EXISTS thinking_effort TEXT NOT NULL DEFAULT 'auto'",
                    "ALTER TABLE assistant_messages ADD COLUMN IF NOT EXISTS tool_steps_json TEXT",
                    "ALTER TABLE user_alias_history ADD COLUMN IF NOT EXISTS user_id BIGINT NOT NULL DEFAULT 0",
                    "ALTER TABLE user_alias_history ADD COLUMN IF NOT EXISTS tieba_uid BIGINT NOT NULL DEFAULT 0",
                    "ALTER TABLE user_alias_history ADD COLUMN IF NOT EXISTS user_name TEXT NOT NULL DEFAULT ''",
                    "ALTER TABLE review_queue ADD COLUMN IF NOT EXISTS account_id TEXT",
                    "ALTER TABLE assistant_sessions ADD COLUMN IF NOT EXISTS account_id TEXT NOT NULL DEFAULT ''",
                    "ALTER TABLE assistant_messages ADD COLUMN IF NOT EXISTS swipes_json TEXT",
                    "ALTER TABLE assistant_messages ADD COLUMN IF NOT EXISTS swipe_index INTEGER NOT NULL DEFAULT 0",
                    "ALTER TABLE assistant_messages ADD COLUMN IF NOT EXISTS triggered_lore_json TEXT",
                    "CREATE TABLE IF NOT EXISTS rp_characters (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at BIGINT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS rp_personas (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at BIGINT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS rp_presets (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at BIGINT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS rp_lore_packs (pack_id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at BIGINT NOT NULL)",
                    "CREATE TABLE IF NOT EXISTS assistant_session_rp (session_id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at BIGINT NOT NULL)",
                    "UPDATE assistant_sessions SET account_id = (SELECT id FROM accounts LIMIT 1) WHERE account_id = '' AND (SELECT COUNT(*) FROM accounts) = 1",
                    "UPDATE review_queue SET status = 'pending' WHERE status = 'processing'",
                    "CREATE INDEX IF NOT EXISTS idx_user_alias_user_name ON user_alias_history (user_name)",
                    "CREATE INDEX IF NOT EXISTS idx_user_alias_tieba_uid ON user_alias_history (tieba_uid)",
                    "CREATE INDEX IF NOT EXISTS idx_read_history_viewed ON read_history(account_id, viewed_at DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_assistant_sessions_account ON assistant_sessions(account_id, updated_at DESC)",
                ];
                for stmt in extras {
                    sqlx::query(stmt)
                        .execute(pool)
                        .await
                        .with_context(|| format!("执行 PostgreSQL 增量建表失败：{stmt}"))?;
                }
            }
        }
        Ok(())
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn list_backup_files(db_path: &Path) -> Vec<std::path::PathBuf> {
        let prefix = backup_file_prefix(db_path).expect("prefix");
        let parent = db_path.parent().expect("parent");
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(parent)
            .expect("read_dir")
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let name = e.file_name().into_string().ok()?;
                if p.is_file() && name.starts_with(&prefix) {
                    Some(p)
                } else {
                    None
                }
            })
            .collect();
        files.sort();
        files
    }

    #[tokio::test]
    async fn pre_migration_backup_created_on_upgrade_and_skipped_when_current() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tp-mig-backup-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db_path = tmp_dir.join("test.db");
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

        // Seed an older-version non-empty SQLite database (user_version = 0, existing table).
        {
            let opts = SqliteConnectOptions::from_str(&db_url)
                .unwrap()
                .create_if_missing(true);
            let pool = SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(opts)
                .await
                .unwrap();
            for stmt in split_sql_statements(SQLITE_SCHEMA) {
                sqlx::query(stmt).execute(&pool).await.unwrap();
            }
            sqlx::query(
                "INSERT INTO accounts (id, label, role, user_id, tieba_uid, user_name, nick_name, portrait, avatar_url, is_svip, max_block_days, status, is_default, bduss_enc, stoken_enc, last_checked_at, created_at) \
                 VALUES ('old-1', 'Old', 'manager', 1, 1, 'old', 'Old', 'tb.1.old', '', 0, 10, 'active', 1, 'enc', NULL, NULL, '2026-01-01T00:00:00Z')",
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query("PRAGMA user_version = 0")
                .execute(&pool)
                .await
                .unwrap();
            pool.close().await;
        }

        // First Store::connect migrates from v0 -> v1 and must create a valid backup file.
        let store = Store::connect(&db_url, "test-master-key-0123456789abcdef")
            .await
            .unwrap();
        let backups_after_upgrade = list_backup_files(&db_path);
        assert_eq!(
            backups_after_upgrade.len(),
            1,
            "expected exactly 1 backup on upgrade, got {backups_after_upgrade:?}"
        );
        let backup_name = backups_after_upgrade[0]
            .file_name()
            .unwrap()
            .to_string_lossy();
        assert!(
            backup_name.starts_with("test.db.bak-v0-"),
            "unexpected backup filename: {backup_name}"
        );

        // Verify the backup file is a valid standalone SQLite snapshot containing the pre-migration row.
        let backup_url = format!("sqlite://{}?mode=ro", backups_after_upgrade[0].display());
        let backup_pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(SqliteConnectOptions::from_str(&backup_url).unwrap())
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE id = 'old-1'")
            .fetch_one(&backup_pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        backup_pool.close().await;
        store.close().await;

        // Re-opening an already-up-to-date DB must NOT create redundant backups.
        let store2 = Store::connect(&db_url, "test-master-key-0123456789abcdef")
            .await
            .unwrap();
        let backups_after_reopen = list_backup_files(&db_path);
        assert_eq!(backups_after_reopen.len(), 1);
        store2.close().await;

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn prune_old_db_backups_keeps_latest_three() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tp-mig-prune-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db_path = tmp_dir.join("prod.db");
        std::fs::write(&db_path, b"db").unwrap();

        for i in 1..=5 {
            let p = tmp_dir.join(format!("prod.db.bak-v0-170000000{i}"));
            std::fs::write(&p, format!("backup-{i}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }

        let removed = prune_old_db_backups(&db_path, MAX_PRE_MIGRATION_BACKUPS);
        assert_eq!(removed, 2);
        let remaining = list_backup_files(&db_path);
        assert_eq!(remaining.len(), 3);
        let names: Vec<String> = remaining
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            names,
            vec![
                "prod.db.bak-v0-1700000003",
                "prod.db.bak-v0-1700000004",
                "prod.db.bak-v0-1700000005",
            ]
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
