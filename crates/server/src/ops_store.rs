//! Round 7 数据库读写扩展：签到配置/幂等日志、本地收藏夹、浏览足迹（上限 2000）、本地归档搜索。

use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::{ColumnIndex, Decode, Row, Type};
use tieba_prime_domain::{
    BookmarkItem, ReadHistoryItem, SignConfig, SignForumStatus, SignLogEntry,
    ThreadSearchResultItem,
};

use crate::db::{DbBackend, Store};

/// 兼容 SQLite `INTEGER`(i64) 与 PostgreSQL `INTEGER`(INT4/i32) 的统一整数解码，避免 PG INT4 列解码必败回落默认值。
fn get_int_compat<R>(row: &R, col: &str) -> Option<i64>
where
    R: Row,
    for<'a> &'a str: ColumnIndex<R>,
    for<'a> i64: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> i32: Decode<'a, R::Database> + Type<R::Database>,
{
    if let Ok(v) = row.try_get::<i64, _>(col) {
        return Some(v);
    }
    row.try_get::<i32, _>(col).ok().map(i64::from)
}

fn row_sign_log<R>(row: &R) -> Option<SignLogEntry>
where
    R: Row,
    for<'a> &'a str: ColumnIndex<R>,
    for<'a> i64: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> i32: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> String: Decode<'a, R::Database> + Type<R::Database>,
{
    let status_s: String = row.try_get("status").ok()?;
    let status = match status_s.as_str() {
        "success" => SignForumStatus::Success,
        "already_signed" => SignForumStatus::AlreadySigned,
        "risk_control" => SignForumStatus::RiskControl,
        "auth_expired" => SignForumStatus::AuthExpired,
        "skipped" => SignForumStatus::Skipped,
        _ => SignForumStatus::Failed,
    };
    let created_s: String = row.try_get("created_at").ok()?;
    let created_at = DateTime::parse_from_rfc3339(&created_s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);
    let attempt_i64 = get_int_compat(row, "attempt").unwrap_or(1);
    Some(SignLogEntry {
        id: row.try_get("id").ok()?,
        account_id: row.try_get("account_id").ok()?,
        sign_date_cst: row.try_get("sign_date_cst").ok()?,
        fid: get_int_compat(row, "fid")?,
        fname: row.try_get("fname").unwrap_or_default(),
        status,
        exp_gain: get_int_compat(row, "exp_gain").unwrap_or(0),
        continuous_days: get_int_compat(row, "continuous_days").unwrap_or(0),
        rank: get_int_compat(row, "rank_num").unwrap_or(0),
        attempt: attempt_i64.max(1) as u32,
        message: row.try_get("message").unwrap_or_default(),
        created_at,
    })
}

fn row_bookmark<R>(row: &R) -> Option<BookmarkItem>
where
    R: Row,
    for<'a> &'a str: ColumnIndex<R>,
    for<'a> i64: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> i32: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> String: Decode<'a, R::Database> + Type<R::Database>,
{
    let created_s: String = row.try_get("created_at").ok()?;
    let updated_s: String = row.try_get("updated_at").ok()?;
    let created_at = DateTime::parse_from_rfc3339(&created_s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);
    let updated_at = DateTime::parse_from_rfc3339(&updated_s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);
    let last_page_i64 = get_int_compat(row, "last_page").unwrap_or(1);
    Some(BookmarkItem {
        tid: get_int_compat(row, "tid")?,
        fid: get_int_compat(row, "fid").unwrap_or(0),
        fname: row.try_get("fname").unwrap_or_default(),
        title: row.try_get("title").unwrap_or_default(),
        author_name: row.try_get("author_name").unwrap_or_default(),
        author_portrait: row.try_get("author_portrait").unwrap_or_default(),
        last_floor: get_int_compat(row, "last_floor").unwrap_or(1),
        last_page: last_page_i64.max(1) as u32,
        note: row.try_get("note").unwrap_or_default(),
        created_at,
        updated_at,
    })
}

fn row_read_history<R>(row: &R) -> Option<ReadHistoryItem>
where
    R: Row,
    for<'a> &'a str: ColumnIndex<R>,
    for<'a> i64: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> i32: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> String: Decode<'a, R::Database> + Type<R::Database>,
{
    let viewed_s: String = row.try_get("viewed_at").ok()?;
    let viewed_at = DateTime::parse_from_rfc3339(&viewed_s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);
    let last_page_i64 = get_int_compat(row, "last_page").unwrap_or(1);
    Some(ReadHistoryItem {
        tid: get_int_compat(row, "tid")?,
        fid: get_int_compat(row, "fid").unwrap_or(0),
        fname: row.try_get("fname").unwrap_or_default(),
        title: row.try_get("title").unwrap_or_default(),
        author_name: row.try_get("author_name").unwrap_or_default(),
        last_page: last_page_i64.max(1) as u32,
        last_floor: get_int_compat(row, "last_floor").unwrap_or(1),
        viewed_at,
    })
}

/// 取当前北京时间（UTC+8）日期字符串 `YYYY-MM-DD`。
pub fn today_cst_date() -> String {
    let offset = chrono::FixedOffset::east_opt(8 * 3600).expect("valid UTC+8 offset");
    Utc::now().with_timezone(&offset).format("%Y-%m-%d").to_string()
}

impl Store {
    pub async fn get_sign_config(&self, account_id: &str) -> Result<SignConfig> {
        let raw_opt: Option<String> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query("SELECT payload_json FROM sign_configs WHERE account_id = ?1")
                .bind(account_id)
                .fetch_optional(pool)
                .await?
                .and_then(|r| r.try_get("payload_json").ok()),
            DbBackend::Postgres(pool) => sqlx::query("SELECT payload_json FROM sign_configs WHERE account_id = $1")
                .bind(account_id)
                .fetch_optional(pool)
                .await?
                .and_then(|r| r.try_get("payload_json").ok()),
        };
        if let Some(raw) = raw_opt
            && let Ok(cfg) = serde_json::from_str::<SignConfig>(&raw)
        {
            return Ok(cfg);
        }
        Ok(SignConfig::default_for(account_id.to_string()))
    }

    pub async fn upsert_sign_config(&self, cfg: &SignConfig) -> Result<()> {
        let payload = serde_json::to_string(cfg)?;
        let updated = cfg.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO sign_configs (account_id, payload_json, updated_at) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(account_id) DO UPDATE SET payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                )
                .bind(&cfg.account_id)
                .bind(&payload)
                .bind(&updated)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO sign_configs (account_id, payload_json, updated_at) VALUES ($1, $2, $3) \
                     ON CONFLICT(account_id) DO UPDATE SET payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                )
                .bind(&cfg.account_id)
                .bind(&payload)
                .bind(&updated)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn upsert_sign_log(&self, entry: &SignLogEntry) -> Result<()> {
        let status_s = match entry.status {
            SignForumStatus::Success => "success",
            SignForumStatus::AlreadySigned => "already_signed",
            SignForumStatus::RiskControl => "risk_control",
            SignForumStatus::AuthExpired => "auth_expired",
            SignForumStatus::Failed => "failed",
            SignForumStatus::Skipped => "skipped",
        };
        let created = entry.created_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO sign_logs \
                     (id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) \
                     ON CONFLICT(account_id, sign_date_cst, fid) DO UPDATE SET \
                     fname=excluded.fname, status=excluded.status, exp_gain=excluded.exp_gain, \
                     continuous_days=excluded.continuous_days, rank_num=excluded.rank_num, \
                     attempt=excluded.attempt, message=excluded.message, created_at=excluded.created_at",
                )
                .bind(&entry.id)
                .bind(&entry.account_id)
                .bind(&entry.sign_date_cst)
                .bind(entry.fid)
                .bind(&entry.fname)
                .bind(status_s)
                .bind(entry.exp_gain)
                .bind(entry.continuous_days)
                .bind(entry.rank)
                .bind(entry.attempt as i64)
                .bind(&entry.message)
                .bind(&created)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO sign_logs \
                     (id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) \
                     ON CONFLICT(account_id, sign_date_cst, fid) DO UPDATE SET \
                     fname=EXCLUDED.fname, status=EXCLUDED.status, exp_gain=EXCLUDED.exp_gain, \
                     continuous_days=EXCLUDED.continuous_days, rank_num=EXCLUDED.rank_num, \
                     attempt=EXCLUDED.attempt, message=EXCLUDED.message, created_at=EXCLUDED.created_at",
                )
                .bind(&entry.id)
                .bind(&entry.account_id)
                .bind(&entry.sign_date_cst)
                .bind(entry.fid)
                .bind(&entry.fname)
                .bind(status_s)
                .bind(entry.exp_gain)
                .bind(entry.continuous_days)
                .bind(entry.rank)
                .bind(entry.attempt as i64)
                .bind(&entry.message)
                .bind(&created)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_sign_logs_for_date(
        &self,
        account_id: &str,
        sign_date_cst: &str,
    ) -> Result<Vec<SignLogEntry>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs WHERE account_id = ?1 AND sign_date_cst = ?2 ORDER BY created_at DESC",
                )
                .bind(account_id)
                .bind(sign_date_cst)
                .fetch_all(pool)
                .await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs WHERE account_id = $1 AND sign_date_cst = $2 ORDER BY created_at DESC",
                )
                .bind(account_id)
                .bind(sign_date_cst)
                .fetch_all(pool)
                .await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
        }
    }

    pub async fn list_sign_logs(
        &self,
        account_id: Option<&str>,
        sign_date_cst: Option<&str>,
        limit: i64,
    ) -> Result<Vec<SignLogEntry>> {
        let lim = limit.clamp(1, 500);
        match (&self.backend, account_id, sign_date_cst) {
            (DbBackend::Sqlite(pool), Some(aid), Some(d)) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs WHERE account_id = ?1 AND sign_date_cst = ?2 ORDER BY created_at DESC LIMIT ?3",
                )
                .bind(aid).bind(d).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
            (DbBackend::Sqlite(pool), Some(aid), None) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs WHERE account_id = ?1 ORDER BY created_at DESC LIMIT ?2",
                )
                .bind(aid).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
            (DbBackend::Sqlite(pool), None, Some(d)) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs WHERE sign_date_cst = ?1 ORDER BY created_at DESC LIMIT ?2",
                )
                .bind(d).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
            (DbBackend::Sqlite(pool), None, None) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs ORDER BY created_at DESC LIMIT ?1",
                )
                .bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
            (DbBackend::Postgres(pool), Some(aid), Some(d)) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs WHERE account_id = $1 AND sign_date_cst = $2 ORDER BY created_at DESC LIMIT $3",
                )
                .bind(aid).bind(d).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
            (DbBackend::Postgres(pool), Some(aid), None) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs WHERE account_id = $1 ORDER BY created_at DESC LIMIT $2",
                )
                .bind(aid).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
            (DbBackend::Postgres(pool), None, Some(d)) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs WHERE sign_date_cst = $1 ORDER BY created_at DESC LIMIT $2",
                )
                .bind(d).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
            (DbBackend::Postgres(pool), None, None) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, sign_date_cst, fid, fname, status, exp_gain, continuous_days, rank_num, attempt, message, created_at \
                     FROM sign_logs ORDER BY created_at DESC LIMIT $1",
                )
                .bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_sign_log).collect())
            }
        }
    }

    pub async fn list_bookmarks(&self) -> Result<Vec<BookmarkItem>> {
        self.list_bookmarks_for_account("").await
    }

    pub async fn list_bookmarks_for_account(&self, account_id: &str) -> Result<Vec<BookmarkItem>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at \
                     FROM bookmarks WHERE account_id = ?1 ORDER BY updated_at DESC",
                ).bind(account_id).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_bookmark).collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at \
                     FROM bookmarks WHERE account_id = $1 ORDER BY updated_at DESC",
                ).bind(account_id).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_bookmark).collect())
            }
        }
    }

    pub async fn get_bookmark(&self, tid: i64) -> Result<Option<BookmarkItem>> {
        self.get_bookmark_for_account("", tid).await
    }

    pub async fn get_bookmark_for_account(&self, account_id: &str, tid: i64) -> Result<Option<BookmarkItem>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query(
                    "SELECT tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at \
                     FROM bookmarks WHERE account_id = ?1 AND tid = ?2",
                ).bind(account_id).bind(tid).fetch_optional(pool).await?;
                Ok(row.as_ref().and_then(row_bookmark))
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query(
                    "SELECT tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at \
                     FROM bookmarks WHERE account_id = $1 AND tid = $2",
                ).bind(account_id).bind(tid).fetch_optional(pool).await?;
                Ok(row.as_ref().and_then(row_bookmark))
            }
        }
    }

    pub async fn upsert_bookmark(&self, item: &BookmarkItem) -> Result<()> {
        self.upsert_bookmark_for_account("", item).await
    }

    pub async fn upsert_bookmark_for_account(&self, account_id: &str, item: &BookmarkItem) -> Result<()> {
        let created = item.created_at.to_rfc3339();
        let updated = item.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO bookmarks \
                     (account_id, tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) \
                     ON CONFLICT(account_id, tid) DO UPDATE SET \
                     fid=excluded.fid, fname=excluded.fname, title=excluded.title, \
                     author_name=excluded.author_name, author_portrait=excluded.author_portrait, \
                     last_floor=excluded.last_floor, last_page=excluded.last_page, \
                     note=excluded.note, updated_at=excluded.updated_at",
                )
                .bind(account_id).bind(item.tid).bind(item.fid).bind(&item.fname).bind(&item.title)
                .bind(&item.author_name).bind(&item.author_portrait).bind(item.last_floor)
                .bind(item.last_page as i64).bind(&item.note).bind(&created).bind(&updated)
                .execute(pool).await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO bookmarks \
                     (account_id, tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) \
                     ON CONFLICT(account_id, tid) DO UPDATE SET \
                     fid=EXCLUDED.fid, fname=EXCLUDED.fname, title=EXCLUDED.title, \
                     author_name=EXCLUDED.author_name, author_portrait=EXCLUDED.author_portrait, \
                     last_floor=EXCLUDED.last_floor, last_page=EXCLUDED.last_page, \
                     note=EXCLUDED.note, updated_at=EXCLUDED.updated_at",
                )
                .bind(account_id).bind(item.tid).bind(item.fid).bind(&item.fname).bind(&item.title)
                .bind(&item.author_name).bind(&item.author_portrait).bind(item.last_floor)
                .bind(item.last_page as i64).bind(&item.note).bind(&created).bind(&updated)
                .execute(pool).await?;
            }
        }
        Ok(())
    }

    pub async fn delete_bookmark(&self, tid: i64) -> Result<bool> {
        self.delete_bookmark_for_account("", tid).await
    }

    pub async fn delete_bookmark_for_account(&self, account_id: &str, tid: i64) -> Result<bool> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query("DELETE FROM bookmarks WHERE account_id = ?1 AND tid = ?2")
                .bind(account_id).bind(tid).execute(pool).await?.rows_affected(),
            DbBackend::Postgres(pool) => sqlx::query("DELETE FROM bookmarks WHERE account_id = $1 AND tid = $2")
                .bind(account_id).bind(tid).execute(pool).await?.rows_affected(),
        };
        Ok(affected > 0)
    }

    pub async fn record_read_history(&self, item: &ReadHistoryItem) -> Result<()> {
        self.record_read_history_for_account("", item).await
    }

    pub async fn record_read_history_for_account(&self, account_id: &str, item: &ReadHistoryItem) -> Result<()> {
        let viewed = item.viewed_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO read_history (account_id, tid, fid, fname, title, author_name, last_page, last_floor, viewed_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) \
                     ON CONFLICT(account_id, tid) DO UPDATE SET \
                     fid=excluded.fid, fname=excluded.fname, title=excluded.title, \
                     author_name=excluded.author_name, last_page=excluded.last_page, \
                     last_floor=excluded.last_floor, viewed_at=excluded.viewed_at",
                )
                .bind(account_id).bind(item.tid).bind(item.fid).bind(&item.fname).bind(&item.title)
                .bind(&item.author_name).bind(item.last_page as i64).bind(item.last_floor)
                .bind(&viewed).execute(pool).await?;
                sqlx::query(
                    "DELETE FROM read_history WHERE account_id = ?1 AND tid NOT IN (SELECT tid FROM read_history WHERE account_id = ?1 ORDER BY viewed_at DESC LIMIT 2000)",
                ).bind(account_id).execute(pool).await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO read_history (account_id, tid, fid, fname, title, author_name, last_page, last_floor, viewed_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) \
                     ON CONFLICT(account_id, tid) DO UPDATE SET \
                     fid=EXCLUDED.fid, fname=EXCLUDED.fname, title=EXCLUDED.title, \
                     author_name=EXCLUDED.author_name, last_page=EXCLUDED.last_page, \
                     last_floor=EXCLUDED.last_floor, viewed_at=EXCLUDED.viewed_at",
                )
                .bind(account_id).bind(item.tid).bind(item.fid).bind(&item.fname).bind(&item.title)
                .bind(&item.author_name).bind(item.last_page as i64).bind(item.last_floor)
                .bind(&viewed).execute(pool).await?;
                sqlx::query(
                    "DELETE FROM read_history WHERE account_id = $1 AND tid NOT IN (SELECT tid FROM read_history WHERE account_id = $1 ORDER BY viewed_at DESC LIMIT 2000)",
                ).bind(account_id).execute(pool).await?;
            }
        }
        Ok(())
    }

    pub async fn list_read_history(&self, limit: i64) -> Result<Vec<ReadHistoryItem>> {
        let lim = limit.clamp(1, 2000);
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, author_name, last_page, last_floor, viewed_at \
                     FROM read_history ORDER BY viewed_at DESC LIMIT ?1",
                ).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_read_history).collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, author_name, last_page, last_floor, viewed_at \
                     FROM read_history ORDER BY viewed_at DESC LIMIT $1",
                ).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_read_history).collect())
            }
        }
    }

    pub async fn list_read_history_for_account(&self, account_id: &str, limit: i64) -> Result<Vec<ReadHistoryItem>> {
        let lim = limit.clamp(1, 2000);
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, author_name, last_page, last_floor, viewed_at \
                     FROM read_history WHERE account_id = ?1 ORDER BY viewed_at DESC LIMIT ?2",
                ).bind(account_id).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_read_history).collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, author_name, last_page, last_floor, viewed_at \
                     FROM read_history WHERE account_id = $1 ORDER BY viewed_at DESC LIMIT $2",
                ).bind(account_id).bind(lim).fetch_all(pool).await?;
                Ok(rows.iter().filter_map(row_read_history).collect())
            }
        }
    }

    pub async fn clear_read_history(&self) -> Result<()> {
        self.clear_read_history_for_account("").await
    }

    pub async fn clear_read_history_for_account(&self, account_id: &str) -> Result<()> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("DELETE FROM read_history WHERE account_id = ?1").bind(account_id).execute(pool).await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("DELETE FROM read_history WHERE account_id = $1").bind(account_id).execute(pool).await?;
            }
        }
        Ok(())
    }

    pub async fn search_local_archived_threads(
        &self,
        query: &str,
        fid: Option<i64>,
        limit: i64,
    ) -> Result<Vec<ThreadSearchResultItem>> {
        let escaped = crate::automation_store::escape_like_pattern(&query.trim().to_lowercase());
        let q = format!("%{escaped}%");
        let lim = limit.clamp(1, 50);
        let mut out = Vec::new();
        match (&self.backend, fid.filter(|id| *id > 0)) {
            (DbBackend::Sqlite(pool), Some(fid_val)) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, content, nick_name, portrait, create_time \
                     FROM user_post_archive WHERE fid = ?1 AND (LOWER(title) LIKE ?2 ESCAPE '\\' OR LOWER(content) LIKE ?2 ESCAPE '\\') \
                     GROUP BY tid ORDER BY create_time DESC LIMIT ?3",
                ).bind(fid_val).bind(&q).bind(lim).fetch_all(pool).await?;
                for row in rows {
                    out.push(ThreadSearchResultItem {
                        tid: row.try_get("tid").unwrap_or(0),
                        fid: row.try_get("fid").unwrap_or(0),
                        fname: row.try_get("fname").unwrap_or_default(),
                        title: row.try_get("title").unwrap_or_default(),
                        snippet: row.try_get("content").unwrap_or_default(),
                        author_name: row.try_get("nick_name").unwrap_or_default(),
                        author_portrait: row.try_get("portrait").unwrap_or_default(),
                        reply_num: 0,
                        created_at: row.try_get("create_time").unwrap_or(0),
                        source: "local".to_string(),
                    });
                }
            }
            (DbBackend::Sqlite(pool), None) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, content, nick_name, portrait, create_time \
                     FROM user_post_archive WHERE LOWER(title) LIKE ?1 ESCAPE '\\' OR LOWER(content) LIKE ?1 ESCAPE '\\' \
                     GROUP BY tid ORDER BY create_time DESC LIMIT ?2",
                ).bind(&q).bind(lim).fetch_all(pool).await?;
                for row in rows {
                    out.push(ThreadSearchResultItem {
                        tid: row.try_get("tid").unwrap_or(0),
                        fid: row.try_get("fid").unwrap_or(0),
                        fname: row.try_get("fname").unwrap_or_default(),
                        title: row.try_get("title").unwrap_or_default(),
                        snippet: row.try_get("content").unwrap_or_default(),
                        author_name: row.try_get("nick_name").unwrap_or_default(),
                        author_portrait: row.try_get("portrait").unwrap_or_default(),
                        reply_num: 0,
                        created_at: row.try_get("create_time").unwrap_or(0),
                        source: "local".to_string(),
                    });
                }
            }
            (DbBackend::Postgres(pool), Some(fid_val)) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, content, nick_name, portrait, create_time FROM ( \
                       SELECT DISTINCT ON (tid) tid, fid, fname, title, content, nick_name, portrait, create_time \
                       FROM user_post_archive WHERE fid = $1 AND (LOWER(title) LIKE $2 ESCAPE '\\' OR LOWER(content) LIKE $2 ESCAPE '\\') \
                       ORDER BY tid, create_time DESC \
                     ) t ORDER BY create_time DESC LIMIT $3",
                ).bind(fid_val).bind(&q).bind(lim).fetch_all(pool).await?;
                for row in rows {
                    out.push(ThreadSearchResultItem {
                        tid: row.try_get("tid").unwrap_or(0),
                        fid: row.try_get("fid").unwrap_or(0),
                        fname: row.try_get("fname").unwrap_or_default(),
                        title: row.try_get("title").unwrap_or_default(),
                        snippet: row.try_get("content").unwrap_or_default(),
                        author_name: row.try_get("nick_name").unwrap_or_default(),
                        author_portrait: row.try_get("portrait").unwrap_or_default(),
                        reply_num: 0,
                        created_at: row.try_get("create_time").unwrap_or(0),
                        source: "local".to_string(),
                    });
                }
            }
            (DbBackend::Postgres(pool), None) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, content, nick_name, portrait, create_time FROM ( \
                       SELECT DISTINCT ON (tid) tid, fid, fname, title, content, nick_name, portrait, create_time \
                       FROM user_post_archive WHERE LOWER(title) LIKE $1 ESCAPE '\\' OR LOWER(content) LIKE $1 ESCAPE '\\' \
                       ORDER BY tid, create_time DESC \
                     ) t ORDER BY create_time DESC LIMIT $2",
                ).bind(&q).bind(lim).fetch_all(pool).await?;
                for row in rows {
                    out.push(ThreadSearchResultItem {
                        tid: row.try_get("tid").unwrap_or(0),
                        fid: row.try_get("fid").unwrap_or(0),
                        fname: row.try_get("fname").unwrap_or_default(),
                        title: row.try_get("title").unwrap_or_default(),
                        snippet: row.try_get("content").unwrap_or_default(),
                        author_name: row.try_get("nick_name").unwrap_or_default(),
                        author_portrait: row.try_get("portrait").unwrap_or_default(),
                        reply_num: 0,
                        created_at: row.try_get("create_time").unwrap_or(0),
                        source: "local".to_string(),
                    });
                }
            }
        }
        Ok(out)
    }
}
