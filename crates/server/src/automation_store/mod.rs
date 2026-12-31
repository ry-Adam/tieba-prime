//! Round 8 数据库读写扩展：
//! - 定时维护任务与执行日志（SQLite + PostgreSQL 双模，强制账号归属隔离与原子租约）
//! - 离线存档游标表 `archive_sync_state`
//! - 离线看帖本地重构 `load_offline_thread_detail`
//! - SQLite FTS5 全文检索（含短词自动降级安全 LIKE，严格防注入）与 PG `ILIKE` 双模检索


use chrono::{DateTime, Utc};

mod archive;
mod bump;

pub use archive::{build_fts5_match_expr, escape_like_pattern, sanitize_fts5_query};
pub use bump::{
    THREAD_BUMP_DAILY_CAP, THREAD_BUMP_DEFAULT_INTERVAL_HOURS, THREAD_BUMP_MAX_ACTIVE,
    THREAD_BUMP_MAX_MSG_CHARS, THREAD_BUMP_MIN_INTERVAL_HOURS, THREAD_BUMP_MIN_MSG_CHARS,
    bump_status_to_str, cst_date_str, normalize_bump_message, str_to_bump_status,
};

pub(super) fn parse_dt_opt(s: Option<String>) -> Option<DateTime<Utc>> {
    s.and_then(|v| DateTime::parse_from_rfc3339(&v).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

pub(super) fn parse_dt_or_now(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}
