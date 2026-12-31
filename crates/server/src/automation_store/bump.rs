use anyhow::Result;
use chrono::{DateTime, FixedOffset, Utc};
use sqlx::{ColumnIndex, Decode, Row, Type};
use tieba_prime_domain::{ThreadBumpLogEntry, ThreadBumpStatus, ThreadBumpTask};

use crate::db::{DbBackend, Store};

use super::{parse_dt_opt, parse_dt_or_now};

pub const THREAD_BUMP_DAILY_CAP: u32 = 5;
pub const THREAD_BUMP_MAX_ACTIVE: usize = 5;
pub const THREAD_BUMP_MIN_INTERVAL_HOURS: u32 = 6;
pub const THREAD_BUMP_DEFAULT_INTERVAL_HOURS: u32 = 24;
pub const THREAD_BUMP_MIN_MSG_CHARS: usize = 5;
pub const THREAD_BUMP_MAX_MSG_CHARS: usize = 500;

pub fn bump_status_to_str(status: ThreadBumpStatus) -> &'static str {
    match status {
        ThreadBumpStatus::Active => "active",
        ThreadBumpStatus::Paused => "paused",
        ThreadBumpStatus::Completed => "completed",
        ThreadBumpStatus::HaltedRisk => "halted_risk",
        ThreadBumpStatus::HaltedDeleted => "halted_deleted",
        ThreadBumpStatus::HaltedMuted => "halted_muted",
        ThreadBumpStatus::Failed => "failed",
    }
}

pub fn str_to_bump_status(s: &str) -> ThreadBumpStatus {
    match s {
        "active" => ThreadBumpStatus::Active,
        "paused" => ThreadBumpStatus::Paused,
        "completed" => ThreadBumpStatus::Completed,
        "halted_risk" => ThreadBumpStatus::HaltedRisk,
        "halted_deleted" => ThreadBumpStatus::HaltedDeleted,
        "halted_muted" => ThreadBumpStatus::HaltedMuted,
        _ => ThreadBumpStatus::Failed,
    }
}

/// 归一化维护正文，用于近 3 条防重复比对（忽略大小写与全部空白字符）。
pub fn normalize_bump_message(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// 按北京时间（UTC+8）计算自然日 YYYY-MM-DD。
pub fn cst_date_str(now: DateTime<Utc>) -> String {
    let cst = FixedOffset::east_opt(8 * 3600).expect("valid UTC+8 offset");
    now.with_timezone(&cst).format("%Y-%m-%d").to_string()
}


fn row_bump_task<R>(row: &R) -> Option<ThreadBumpTask>
where
    R: Row,
    for<'a> &'a str: ColumnIndex<R>,
    for<'a> i64: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> i32: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> String: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> Option<i64>: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> Option<i32>: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> Option<String>: Decode<'a, R::Database> + Type<R::Database>,
{
    let messages_json: String = row.try_get("messages_json").ok()?;
    let messages: Vec<String> = serde_json::from_str(&messages_json).unwrap_or_default();
    let status_s: String = row.try_get("status").ok()?;
    let max_rounds = row
        .try_get::<Option<i64>, _>("max_rounds")
        .ok()
        .flatten()
        .or_else(|| row.try_get::<Option<i32>, _>("max_rounds").ok().flatten().map(i64::from))
        .and_then(|v| u32::try_from(v).ok());
    let interval_hours = row
        .try_get::<i64, _>("interval_hours")
        .ok()
        .or_else(|| row.try_get::<i32, _>("interval_hours").ok().map(i64::from))
        .unwrap_or(i64::from(THREAD_BUMP_DEFAULT_INTERVAL_HOURS))
        .max(i64::from(THREAD_BUMP_MIN_INTERVAL_HOURS)) as u32;
    let executed_rounds = row
        .try_get::<i64, _>("executed_rounds")
        .ok()
        .or_else(|| row.try_get::<i32, _>("executed_rounds").ok().map(i64::from))
        .unwrap_or(0)
        .max(0) as u32;
    let next_msg_index = row
        .try_get::<i64, _>("next_msg_index")
        .ok()
        .or_else(|| row.try_get::<i32, _>("next_msg_index").ok().map(i64::from))
        .unwrap_or(0)
        .max(0) as u32;
    Some(ThreadBumpTask {
        id: row.try_get("id").ok()?,
        account_id: row.try_get("account_id").ok()?,
        fid: row.try_get("fid").ok()?,
        fname: row.try_get("fname").ok()?,
        tid: row.try_get("tid").ok()?,
        thread_title: row.try_get("thread_title").ok()?,
        interval_hours,
        // 服务端恒锁每日硬上限为 5
        daily_cap: THREAD_BUMP_DAILY_CAP,
        max_rounds,
        executed_rounds,
        today_executed: 0,
        messages,
        next_msg_index,
        status: str_to_bump_status(&status_s),
        last_run_at: parse_dt_opt(row.try_get("last_run_at").ok().flatten()),
        next_run_at: parse_dt_opt(row.try_get("next_run_at").ok().flatten()),
        last_error: row.try_get("last_error").ok().flatten(),
        created_at: parse_dt_or_now(&row.try_get::<String, _>("created_at").ok()?),
        updated_at: parse_dt_or_now(&row.try_get::<String, _>("updated_at").ok()?),
    })
}

fn row_bump_log<R>(row: &R) -> Option<ThreadBumpLogEntry>
where
    R: Row,
    for<'a> &'a str: ColumnIndex<R>,
    for<'a> i64: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> String: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> Option<i64>: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> Option<String>: Decode<'a, R::Database> + Type<R::Database>,
{
    Some(ThreadBumpLogEntry {
        id: row.try_get("id").ok()?,
        task_id: row.try_get("task_id").ok()?,
        account_id: row.try_get("account_id").ok()?,
        fid: row.try_get("fid").ok()?,
        tid: row.try_get("tid").ok()?,
        pid: row.try_get("pid").ok().flatten(),
        content_preview: row.try_get("content_preview").ok()?,
        status: row.try_get("status").ok()?,
        error: row.try_get("error").ok().flatten(),
        created_at: parse_dt_or_now(&row.try_get::<String, _>("created_at").ok()?),
    })
}

impl Store {
    pub async fn create_thread_bump_task(&self, task: &ThreadBumpTask) -> Result<()> {
        let messages_json = serde_json::to_string(&task.messages)?;
        let status_s = bump_status_to_str(task.status);
        let last_run = task.last_run_at.map(|d| d.to_rfc3339());
        let next_run = task.next_run_at.map(|d| d.to_rfc3339());
        let created_s = task.created_at.to_rfc3339();
        let updated_s = task.updated_at.to_rfc3339();
        let max_rounds = task.max_rounds.map(i64::from);
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO thread_bump_tasks \
                     (id, account_id, fid, fname, tid, thread_title, interval_hours, daily_cap, max_rounds, executed_rounds, messages_json, next_msg_index, status, lease_until, consecutive_errors, last_run_at, next_run_at, last_error, created_at, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,NULL,0,?14,?15,?16,?17,?18)",
                )
                .bind(&task.id)
                .bind(&task.account_id)
                .bind(task.fid)
                .bind(&task.fname)
                .bind(task.tid)
                .bind(&task.thread_title)
                .bind(i64::from(task.interval_hours))
                .bind(i64::from(THREAD_BUMP_DAILY_CAP))
                .bind(max_rounds)
                .bind(i64::from(task.executed_rounds))
                .bind(&messages_json)
                .bind(i64::from(task.next_msg_index))
                .bind(status_s)
                .bind(&last_run)
                .bind(&next_run)
                .bind(&task.last_error)
                .bind(&created_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO thread_bump_tasks \
                     (id, account_id, fid, fname, tid, thread_title, interval_hours, daily_cap, max_rounds, executed_rounds, messages_json, next_msg_index, status, lease_until, consecutive_errors, last_run_at, next_run_at, last_error, created_at, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,NULL,0,$14,$15,$16,$17,$18)",
                )
                .bind(&task.id)
                .bind(&task.account_id)
                .bind(task.fid)
                .bind(&task.fname)
                .bind(task.tid)
                .bind(&task.thread_title)
                .bind(task.interval_hours as i32)
                .bind(THREAD_BUMP_DAILY_CAP as i32)
                .bind(task.max_rounds.map(|v| v as i32))
                .bind(task.executed_rounds as i32)
                .bind(&messages_json)
                .bind(task.next_msg_index as i32)
                .bind(status_s)
                .bind(&last_run)
                .bind(&next_run)
                .bind(&task.last_error)
                .bind(&created_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn get_thread_bump_task(&self, id: &str) -> Result<Option<ThreadBumpTask>> {
        let task = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query("SELECT * FROM thread_bump_tasks WHERE id = ?1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?;
                row.as_ref().and_then(row_bump_task)
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query("SELECT * FROM thread_bump_tasks WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?;
                row.as_ref().and_then(row_bump_task)
            }
        };
        if let Some(mut t) = task {
            t.today_executed = self
                .count_thread_bump_attempts_today_cst(&t.account_id, Utc::now())
                .await
                .unwrap_or(0);
            return Ok(Some(t));
        }
        Ok(None)
    }

    pub async fn find_thread_bump_by_target(
        &self,
        account_id: &str,
        fid: i64,
        tid: i64,
    ) -> Result<Option<ThreadBumpTask>> {
        let task = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query(
                    "SELECT * FROM thread_bump_tasks WHERE account_id = ?1 AND fid = ?2 AND tid = ?3",
                )
                .bind(account_id)
                .bind(fid)
                .bind(tid)
                .fetch_optional(pool)
                .await?;
                row.as_ref().and_then(row_bump_task)
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query(
                    "SELECT * FROM thread_bump_tasks WHERE account_id = $1 AND fid = $2 AND tid = $3",
                )
                .bind(account_id)
                .bind(fid)
                .bind(tid)
                .fetch_optional(pool)
                .await?;
                row.as_ref().and_then(row_bump_task)
            }
        };
        Ok(task)
    }

    pub async fn list_thread_bump_tasks(
        &self,
        account_id: Option<&str>,
        fid: Option<i64>,
        tid: Option<i64>,
        status: Option<ThreadBumpStatus>,
    ) -> Result<Vec<ThreadBumpTask>> {
        let mut items: Vec<ThreadBumpTask> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query("SELECT * FROM thread_bump_tasks ORDER BY created_at DESC")
                    .fetch_all(pool)
                    .await?;
                rows.iter().filter_map(row_bump_task).collect()
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query("SELECT * FROM thread_bump_tasks ORDER BY created_at DESC")
                    .fetch_all(pool)
                    .await?;
                rows.iter().filter_map(row_bump_task).collect()
            }
        };
        items.retain(|t| {
            account_id.is_none_or(|a| t.account_id == a)
                && fid.is_none_or(|f| t.fid == f)
                && tid.is_none_or(|id| t.tid == id)
                && status.is_none_or(|s| t.status == s)
        });
        let now = Utc::now();
        let mut cache: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
        for t in &mut items {
            let count = match cache.get(&t.account_id) {
                Some(v) => *v,
                None => {
                    let v = self
                        .count_thread_bump_attempts_today_cst(&t.account_id, now)
                        .await
                        .unwrap_or(0);
                    cache.insert(t.account_id.clone(), v);
                    v
                }
            };
            t.today_executed = count;
        }
        Ok(items)
    }

    pub async fn count_active_thread_bumps(&self, account_id: &str) -> Result<usize> {
        let count: i64 = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar(
                    "SELECT COUNT(*) FROM thread_bump_tasks WHERE account_id = ?1 AND status = 'active'",
                )
                .bind(account_id)
                .fetch_one(pool)
                .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_scalar(
                    "SELECT COUNT(*) FROM thread_bump_tasks WHERE account_id = $1 AND status = 'active'",
                )
                .bind(account_id)
                .fetch_one(pool)
                .await?
            }
        };
        Ok(count.max(0) as usize)
    }

    pub async fn update_thread_bump_task(&self, task: &ThreadBumpTask) -> Result<()> {
        let messages_json = serde_json::to_string(&task.messages)?;
        let status_s = bump_status_to_str(task.status);
        let last_run = task.last_run_at.map(|d| d.to_rfc3339());
        let next_run = task.next_run_at.map(|d| d.to_rfc3339());
        let updated_s = task.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "UPDATE thread_bump_tasks SET \
                     thread_title = ?1, interval_hours = ?2, daily_cap = ?3, max_rounds = ?4, \
                     executed_rounds = ?5, messages_json = ?6, next_msg_index = ?7, status = ?8, \
                     last_run_at = ?9, next_run_at = ?10, last_error = ?11, updated_at = ?12 \
                     WHERE id = ?13 AND account_id = ?14",
                )
                .bind(&task.thread_title)
                .bind(i64::from(task.interval_hours))
                .bind(i64::from(THREAD_BUMP_DAILY_CAP))
                .bind(task.max_rounds.map(i64::from))
                .bind(i64::from(task.executed_rounds))
                .bind(&messages_json)
                .bind(i64::from(task.next_msg_index))
                .bind(status_s)
                .bind(&last_run)
                .bind(&next_run)
                .bind(&task.last_error)
                .bind(&updated_s)
                .bind(&task.id)
                .bind(&task.account_id)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "UPDATE thread_bump_tasks SET \
                     thread_title = $1, interval_hours = $2, daily_cap = $3, max_rounds = $4, \
                     executed_rounds = $5, messages_json = $6, next_msg_index = $7, status = $8, \
                     last_run_at = $9, next_run_at = $10, last_error = $11, updated_at = $12 \
                     WHERE id = $13 AND account_id = $14",
                )
                .bind(&task.thread_title)
                .bind(task.interval_hours as i32)
                .bind(THREAD_BUMP_DAILY_CAP as i32)
                .bind(task.max_rounds.map(|v| v as i32))
                .bind(task.executed_rounds as i32)
                .bind(&messages_json)
                .bind(task.next_msg_index as i32)
                .bind(status_s)
                .bind(&last_run)
                .bind(&next_run)
                .bind(&task.last_error)
                .bind(&updated_s)
                .bind(&task.id)
                .bind(&task.account_id)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn delete_thread_bump_task(&self, id: &str, account_id: &str) -> Result<bool> {
        // 保留 thread_bump_logs 历史记录，防止删除并重建任务绕过当日 5 次上限、近 3 条防重与冷却校验。
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("DELETE FROM thread_bump_tasks WHERE id = ?1 AND account_id = ?2")
                    .bind(id)
                    .bind(account_id)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("DELETE FROM thread_bump_tasks WHERE id = $1 AND account_id = $2")
                    .bind(id)
                    .bind(account_id)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected > 0)
    }

    /// 查询同一账号对同一帖子的最近一次执行尝试时间（含已删除任务的日志），用于防删建绕过 6h 冷却。
    pub async fn latest_bump_attempt_for_thread(
        &self,
        account_id: &str,
        fid: i64,
        tid: i64,
    ) -> Result<Option<DateTime<Utc>>> {
        let ts: Option<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar(
                    "SELECT created_at FROM thread_bump_logs \
                     WHERE account_id = ?1 AND fid = ?2 AND tid = ?3 \
                     ORDER BY created_at DESC LIMIT 1",
                )
                .bind(account_id)
                .bind(fid)
                .bind(tid)
                .fetch_optional(pool)
                .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_scalar(
                    "SELECT created_at FROM thread_bump_logs \
                     WHERE account_id = $1 AND fid = $2 AND tid = $3 \
                     ORDER BY created_at DESC LIMIT 1",
                )
                .bind(account_id)
                .bind(fid)
                .bind(tid)
                .fetch_optional(pool)
                .await?
            }
        };
        Ok(parse_dt_opt(ts))
    }

    #[doc(hidden)]
    pub async fn backdate_thread_bump_history(
        &self,
        task_id: &str,
        when: DateTime<Utc>,
    ) -> Result<()> {
        let ts = when.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("UPDATE thread_bump_tasks SET last_run_at = ?1 WHERE id = ?2")
                    .bind(&ts)
                    .bind(task_id)
                    .execute(pool)
                    .await?;
                sqlx::query("UPDATE thread_bump_logs SET created_at = ?1 WHERE task_id = ?2")
                    .bind(&ts)
                    .bind(task_id)
                    .execute(pool)
                    .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("UPDATE thread_bump_tasks SET last_run_at = $1 WHERE id = $2")
                    .bind(&ts)
                    .bind(task_id)
                    .execute(pool)
                    .await?;
                sqlx::query("UPDATE thread_bump_logs SET created_at = $1 WHERE task_id = $2")
                    .bind(&ts)
                    .bind(task_id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// 原子租约领取：防止多协程/重入并发执行同一条定时维护任务。
    pub async fn claim_thread_bump_lease(
        &self,
        id: &str,
        now: DateTime<Utc>,
        lease_until: DateTime<Utc>,
        force_now: bool,
    ) -> Result<bool> {
        let now_s = now.to_rfc3339();
        let lease_s = lease_until.to_rfc3339();
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let sql = if force_now {
                    "UPDATE thread_bump_tasks SET lease_until = ?1 \
                     WHERE id = ?2 AND status NOT IN ('completed', 'halted_deleted', 'halted_risk', 'halted_muted') \
                     AND (lease_until IS NULL OR lease_until <= ?3)"
                } else {
                    "UPDATE thread_bump_tasks SET lease_until = ?1 \
                     WHERE id = ?2 AND status = 'active' AND (lease_until IS NULL OR lease_until <= ?3)"
                };
                sqlx::query(sql)
                    .bind(&lease_s)
                    .bind(id)
                    .bind(&now_s)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                let sql = if force_now {
                    "UPDATE thread_bump_tasks SET lease_until = $1 \
                     WHERE id = $2 AND status NOT IN ('completed', 'halted_deleted', 'halted_risk', 'halted_muted') \
                     AND (lease_until IS NULL OR lease_until <= $3)"
                } else {
                    "UPDATE thread_bump_tasks SET lease_until = $1 \
                     WHERE id = $2 AND status = 'active' AND (lease_until IS NULL OR lease_until <= $3)"
                };
                sqlx::query(sql)
                    .bind(&lease_s)
                    .bind(id)
                    .bind(&now_s)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected > 0)
    }

    pub async fn release_thread_bump_lease(&self, id: &str) -> Result<()> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("UPDATE thread_bump_tasks SET lease_until = NULL WHERE id = ?1")
                    .bind(id)
                    .execute(pool)
                    .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("UPDATE thread_bump_tasks SET lease_until = NULL WHERE id = $1")
                    .bind(id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn list_due_thread_bumps(&self, now: DateTime<Utc>) -> Result<Vec<ThreadBumpTask>> {
        let active = self
            .list_thread_bump_tasks(None, None, None, Some(ThreadBumpStatus::Active))
            .await?;
        Ok(active
            .into_iter()
            .filter(|t| t.next_run_at.is_none_or(|due| due <= now))
            .collect())
    }

    pub async fn bump_consecutive_errors(&self, id: &str) -> Result<u32> {
        let v: Option<i64> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar("SELECT consecutive_errors FROM thread_bump_tasks WHERE id = ?1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query("SELECT consecutive_errors FROM thread_bump_tasks WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?;
                row.and_then(|r| r.try_get::<i32, _>("consecutive_errors").ok().map(i64::from))
            }
        };
        Ok(v.unwrap_or(0).max(0) as u32)
    }

    pub async fn set_bump_consecutive_errors(&self, id: &str, count: u32) -> Result<()> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("UPDATE thread_bump_tasks SET consecutive_errors = ?1 WHERE id = ?2")
                    .bind(i64::from(count))
                    .bind(id)
                    .execute(pool)
                    .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("UPDATE thread_bump_tasks SET consecutive_errors = $1 WHERE id = $2")
                    .bind(count as i32)
                    .bind(id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn insert_thread_bump_log(
        &self,
        log: &ThreadBumpLogEntry,
        content_norm: &str,
    ) -> Result<()> {
        let created_s = log.created_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO thread_bump_logs \
                     (id, task_id, account_id, fid, tid, pid, content_preview, content_norm, status, error, created_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                )
                .bind(&log.id)
                .bind(&log.task_id)
                .bind(&log.account_id)
                .bind(log.fid)
                .bind(log.tid)
                .bind(log.pid)
                .bind(&log.content_preview)
                .bind(content_norm)
                .bind(&log.status)
                .bind(&log.error)
                .bind(&created_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO thread_bump_logs \
                     (id, task_id, account_id, fid, tid, pid, content_preview, content_norm, status, error, created_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
                )
                .bind(&log.id)
                .bind(&log.task_id)
                .bind(&log.account_id)
                .bind(log.fid)
                .bind(log.tid)
                .bind(log.pid)
                .bind(&log.content_preview)
                .bind(content_norm)
                .bind(&log.status)
                .bind(&log.error)
                .bind(&created_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_thread_bump_logs(
        &self,
        task_id: &str,
        account_id: &str,
        limit: i64,
    ) -> Result<Vec<ThreadBumpLogEntry>> {
        let lim = limit.clamp(1, 200);
        let out = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT * FROM thread_bump_logs WHERE task_id = ?1 AND account_id = ?2 ORDER BY created_at DESC LIMIT ?3",
                )
                .bind(task_id)
                .bind(account_id)
                .bind(lim)
                .fetch_all(pool)
                .await?;
                rows.iter().filter_map(row_bump_log).collect()
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT * FROM thread_bump_logs WHERE task_id = $1 AND account_id = $2 ORDER BY created_at DESC LIMIT $3",
                )
                .bind(task_id)
                .bind(account_id)
                .bind(lim)
                .fetch_all(pool)
                .await?;
                rows.iter().filter_map(row_bump_log).collect()
            }
        };
        Ok(out)
    }

    /// 返回该任务最近 N 条已成功发送的归一化正文，用于防连续复读硬墙。
    pub async fn recent_bump_success_norms(&self, task_id: &str, limit: i64) -> Result<Vec<String>> {
        let lim = limit.clamp(1, 20);
        let norms: Vec<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT content_norm, content_preview FROM thread_bump_logs \
                     WHERE task_id = ?1 AND status = 'executed' ORDER BY created_at DESC LIMIT ?2",
                )
                .bind(task_id)
                .bind(lim)
                .fetch_all(pool)
                .await?;
                rows.iter()
                    .map(|r| {
                        let norm: String = r.try_get("content_norm").unwrap_or_default();
                        if !norm.is_empty() {
                            norm
                        } else {
                            normalize_bump_message(&r.try_get::<String, _>("content_preview").unwrap_or_default())
                        }
                    })
                    .collect()
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT content_norm, content_preview FROM thread_bump_logs \
                     WHERE task_id = $1 AND status = 'executed' ORDER BY created_at DESC LIMIT $2",
                )
                .bind(task_id)
                .bind(lim)
                .fetch_all(pool)
                .await?;
                rows.iter()
                    .map(|r| {
                        let norm: String = r.try_get("content_norm").unwrap_or_default();
                        if !norm.is_empty() {
                            norm
                        } else {
                            normalize_bump_message(&r.try_get::<String, _>("content_preview").unwrap_or_default())
                        }
                    })
                    .collect()
            }
        };
        Ok(norms)
    }

    /// 统计指定账号在北京时间自然日内的全部维护执行次数（含失败尝试！）。
    pub async fn count_thread_bump_attempts_today_cst(
        &self,
        account_id: &str,
        now: DateTime<Utc>,
    ) -> Result<u32> {
        let today = cst_date_str(now);
        // 拉取最近 36 小时内的时间戳在 Rust 侧按 UTC+8 精确计日，消除 RFC3339 Z/+00:00 排序差异
        let since_s = (now - chrono::Duration::hours(36)).to_rfc3339();
        let timestamps: Vec<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar(
                    "SELECT created_at FROM thread_bump_logs WHERE account_id = ?1 AND created_at >= ?2",
                )
                .bind(account_id)
                .bind(&since_s)
                .fetch_all(pool)
                .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_scalar(
                    "SELECT created_at FROM thread_bump_logs WHERE account_id = $1 AND created_at >= $2",
                )
                .bind(account_id)
                .bind(&since_s)
                .fetch_all(pool)
                .await?
            }
        };
        let count = timestamps
            .into_iter()
            .filter_map(|s| DateTime::parse_from_rfc3339(&s).ok())
            .filter(|dt| cst_date_str(dt.with_timezone(&Utc)) == today)
            .count();
        Ok(count as u32)
    }
}
