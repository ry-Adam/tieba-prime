use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 5. batch_ban_jobs
    // -------------------------------------------------------------------------

    pub async fn list_batch_jobs(&self) -> Result<Vec<BatchBanJob>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, fid, fname, day, reason, total, succeeded, failed, status, items_json, created_at, updated_at \
                     FROM batch_ban_jobs ORDER BY created_at DESC LIMIT 100",
                )
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| {
                        let items_json: String = r.get("items_json");
                        BatchBanJob {
                            id: r.get("id"),
                            account_id: r.get("account_id"),
                            fid: r.get("fid"),
                            fname: r.get("fname"),
                            day: r.get::<i64, _>("day") as u32,
                            reason: r.get("reason"),
                            status: str_to_batch_status(&r.get::<String, _>("status")),
                            total: r.get::<i64, _>("total") as u32,
                            completed: r.get::<i64, _>("succeeded") as u32,
                            failed: r.get::<i64, _>("failed") as u32,
                            items: serde_json::from_str(&items_json).unwrap_or_default(),
                            created_at: parse_dt(&r.get::<String, _>("created_at")),
                            updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                        }
                    })
                    .collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, fid, fname, day, reason, total, succeeded, failed, status, items_json, created_at, updated_at \
                     FROM batch_ban_jobs ORDER BY created_at DESC LIMIT 100",
                )
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| {
                        let items_json: String = r.get("items_json");
                        BatchBanJob {
                            id: r.get("id"),
                            account_id: r.get("account_id"),
                            fid: r.get("fid"),
                            fname: r.get("fname"),
                            day: r.get::<i32, _>("day") as u32,
                            reason: r.get("reason"),
                            status: str_to_batch_status(&r.get::<String, _>("status")),
                            total: r.get::<i32, _>("total") as u32,
                            completed: r.get::<i32, _>("succeeded") as u32,
                            failed: r.get::<i32, _>("failed") as u32,
                            items: serde_json::from_str(&items_json).unwrap_or_default(),
                            created_at: parse_dt(&r.get::<String, _>("created_at")),
                            updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                        }
                    })
                    .collect())
            }
        }
    }

    pub async fn get_batch_job(&self, id: &str) -> Result<Option<BatchBanJob>> {
        Ok(self.list_batch_jobs().await?.into_iter().find(|j| j.id == id))
    }

    pub async fn upsert_batch_job(&self, job: &BatchBanJob) -> Result<()> {
        let items_json = serde_json::to_string(&job.items)?;
        let status_s = batch_status_to_str(job.status);
        let created_s = job.created_at.to_rfc3339();
        let updated_s = job.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO batch_ban_jobs \
                     (id, account_id, fid, fname, day, reason, total, succeeded, failed, status, items_json, created_at, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) \
                     ON CONFLICT(id) DO UPDATE SET \
                     account_id=excluded.account_id, fid=excluded.fid, fname=excluded.fname, day=excluded.day, \
                     reason=excluded.reason, total=excluded.total, succeeded=excluded.succeeded, \
                     failed=excluded.failed, status=excluded.status, items_json=excluded.items_json, \
                     updated_at=excluded.updated_at",
                )
                .bind(&job.id)
                .bind(&job.account_id)
                .bind(job.fid)
                .bind(&job.fname)
                .bind(i64::from(job.day))
                .bind(&job.reason)
                .bind(i64::from(job.total))
                .bind(i64::from(job.completed))
                .bind(i64::from(job.failed))
                .bind(status_s)
                .bind(&items_json)
                .bind(&created_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO batch_ban_jobs \
                     (id, account_id, fid, fname, day, reason, total, succeeded, failed, status, items_json, created_at, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) \
                     ON CONFLICT(id) DO UPDATE SET \
                     account_id=EXCLUDED.account_id, fid=EXCLUDED.fid, fname=EXCLUDED.fname, day=EXCLUDED.day, \
                     reason=EXCLUDED.reason, total=EXCLUDED.total, succeeded=EXCLUDED.succeeded, \
                     failed=EXCLUDED.failed, status=EXCLUDED.status, items_json=EXCLUDED.items_json, \
                     updated_at=EXCLUDED.updated_at",
                )
                .bind(&job.id)
                .bind(&job.account_id)
                .bind(job.fid)
                .bind(&job.fname)
                .bind(job.day as i32)
                .bind(&job.reason)
                .bind(job.total as i32)
                .bind(job.completed as i32)
                .bind(job.failed as i32)
                .bind(status_s)
                .bind(&items_json)
                .bind(&created_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // 6. loop_ban_tasks
    // -------------------------------------------------------------------------

    pub async fn list_loop_bans(&self, fid: Option<i64>) -> Result<Vec<LoopBanTask>> {
        let mut all = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, fid, fname, portrait, user_id, nick_name, day, interval_hours, \
                     reason, status, executed_rounds, total_rounds, last_run_at, next_run_at, last_error, \
                     consecutive_failures, created_at, updated_at FROM loop_ban_tasks ORDER BY created_at DESC",
                )
                .fetch_all(pool)
                .await?;
                let mut parsed = Vec::with_capacity(rows.len());
                for r in &rows {
                    let id: String = r.get("id");
                    let status_s: String = r.get("status");
                    let next_s: String = r.get("next_run_at");
                    let created_s: String = r.get("created_at");
                    let updated_s: String = r.get("updated_at");
                    let (Ok(status), Ok(next_run_at), Ok(created_at), Ok(updated_at)) = (
                        try_str_to_loop_status(&status_s),
                        parse_dt_strict(&next_s),
                        parse_dt_strict(&created_s),
                        parse_dt_strict(&updated_s),
                    ) else {
                        tracing::warn!(task_id = %id, status = %status_s, next_run_at = %next_s, "跳过损坏的循环封禁记录");
                        continue;
                    };
                    parsed.push(LoopBanTask {
                        id,
                        account_id: r.get("account_id"),
                        fid: r.get("fid"),
                        fname: r.get("fname"),
                        portrait: r.get("portrait"),
                        user_id: r.get("user_id"),
                        nick_name: r.get("nick_name"),
                        day: r.get::<i64, _>("day") as u32,
                        interval_hours: r.get::<i64, _>("interval_hours") as u32,
                        reason: r.get("reason"),
                        total_rounds: r.get::<Option<i64>, _>("total_rounds").map(|v| v as u32),
                        executed_rounds: r.get::<i64, _>("executed_rounds") as u32,
                        status,
                        last_run_at: parse_opt_dt(r.get("last_run_at")),
                        next_run_at,
                        last_error: r.get("last_error"),
                        consecutive_failures: r.get::<i64, _>("consecutive_failures") as u32,
                        created_at,
                        updated_at,
                    });
                }
                parsed
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT id, account_id, fid, fname, portrait, user_id, nick_name, day, interval_hours, \
                     reason, status, executed_rounds, total_rounds, last_run_at, next_run_at, last_error, \
                     consecutive_failures, created_at, updated_at FROM loop_ban_tasks ORDER BY created_at DESC",
                )
                .fetch_all(pool)
                .await?;
                let mut parsed = Vec::with_capacity(rows.len());
                for r in &rows {
                    let id: String = r.get("id");
                    let status_s: String = r.get("status");
                    let next_s: String = r.get("next_run_at");
                    let created_s: String = r.get("created_at");
                    let updated_s: String = r.get("updated_at");
                    let (Ok(status), Ok(next_run_at), Ok(created_at), Ok(updated_at)) = (
                        try_str_to_loop_status(&status_s),
                        parse_dt_strict(&next_s),
                        parse_dt_strict(&created_s),
                        parse_dt_strict(&updated_s),
                    ) else {
                        tracing::warn!(task_id = %id, status = %status_s, next_run_at = %next_s, "跳过损坏的循环封禁记录");
                        continue;
                    };
                    parsed.push(LoopBanTask {
                        id,
                        account_id: r.get("account_id"),
                        fid: r.get("fid"),
                        fname: r.get("fname"),
                        portrait: r.get("portrait"),
                        user_id: r.get("user_id"),
                        nick_name: r.get("nick_name"),
                        day: r.get::<i32, _>("day") as u32,
                        interval_hours: r.get::<i32, _>("interval_hours") as u32,
                        reason: r.get("reason"),
                        total_rounds: r.get::<Option<i32>, _>("total_rounds").map(|v| v as u32),
                        executed_rounds: r.get::<i32, _>("executed_rounds") as u32,
                        status,
                        last_run_at: parse_opt_dt(r.get("last_run_at")),
                        next_run_at,
                        last_error: r.get("last_error"),
                        consecutive_failures: r.get::<i32, _>("consecutive_failures") as u32,
                        created_at,
                        updated_at,
                    });
                }
                parsed
            }
        };
        if let Some(target_fid) = fid {
            all.retain(|t| t.fid == target_fid);
        }
        Ok(all)
    }

    pub async fn get_loop_ban(&self, id: &str) -> Result<Option<LoopBanTask>> {
        Ok(self.list_loop_bans(None).await?.into_iter().find(|t| t.id == id))
    }

    pub async fn list_due_loop_bans(&self, now: DateTime<Utc>) -> Result<Vec<LoopBanTask>> {
        Ok(self
            .list_loop_bans(None)
            .await?
            .into_iter()
            .filter(|t| t.status == LoopBanStatus::Active && t.next_run_at <= now)
            .collect())
    }

    pub async fn upsert_loop_ban(&self, task: &LoopBanTask) -> Result<()> {
        let status_s = loop_status_to_str(task.status);
        let last_run_s = task.last_run_at.map(|d| d.to_rfc3339());
        let next_run_s = task.next_run_at.to_rfc3339();
        let created_s = task.created_at.to_rfc3339();
        let updated_s = task.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO loop_ban_tasks \
                     (id, account_id, fid, fname, portrait, user_id, user_name, nick_name, day, interval_hours, \
                      reason, status, executed_rounds, total_rounds, last_run_at, next_run_at, last_error, \
                      consecutive_failures, created_at, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20) \
                     ON CONFLICT(id) DO UPDATE SET \
                     account_id=excluded.account_id, fid=excluded.fid, fname=excluded.fname, \
                     portrait=excluded.portrait, user_id=excluded.user_id, nick_name=excluded.nick_name, \
                     day=excluded.day, interval_hours=excluded.interval_hours, reason=excluded.reason, \
                     status=excluded.status, executed_rounds=excluded.executed_rounds, \
                     total_rounds=excluded.total_rounds, last_run_at=excluded.last_run_at, \
                     next_run_at=excluded.next_run_at, last_error=excluded.last_error, \
                     consecutive_failures=excluded.consecutive_failures, updated_at=excluded.updated_at",
                )
                .bind(&task.id)
                .bind(&task.account_id)
                .bind(task.fid)
                .bind(&task.fname)
                .bind(&task.portrait)
                .bind(task.user_id)
                .bind("")
                .bind(&task.nick_name)
                .bind(i64::from(task.day))
                .bind(i64::from(task.interval_hours))
                .bind(&task.reason)
                .bind(status_s)
                .bind(i64::from(task.executed_rounds))
                .bind(task.total_rounds.map(i64::from))
                .bind(&last_run_s)
                .bind(&next_run_s)
                .bind(&task.last_error)
                .bind(i64::from(task.consecutive_failures))
                .bind(&created_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO loop_ban_tasks \
                     (id, account_id, fid, fname, portrait, user_id, user_name, nick_name, day, interval_hours, \
                      reason, status, executed_rounds, total_rounds, last_run_at, next_run_at, last_error, \
                      consecutive_failures, created_at, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20) \
                     ON CONFLICT(id) DO UPDATE SET \
                     account_id=EXCLUDED.account_id, fid=EXCLUDED.fid, fname=EXCLUDED.fname, \
                     portrait=EXCLUDED.portrait, user_id=EXCLUDED.user_id, nick_name=EXCLUDED.nick_name, \
                     day=EXCLUDED.day, interval_hours=EXCLUDED.interval_hours, reason=EXCLUDED.reason, \
                     status=EXCLUDED.status, executed_rounds=EXCLUDED.executed_rounds, \
                     total_rounds=EXCLUDED.total_rounds, last_run_at=EXCLUDED.last_run_at, \
                     next_run_at=EXCLUDED.next_run_at, last_error=EXCLUDED.last_error, \
                     consecutive_failures=EXCLUDED.consecutive_failures, updated_at=EXCLUDED.updated_at",
                )
                .bind(&task.id)
                .bind(&task.account_id)
                .bind(task.fid)
                .bind(&task.fname)
                .bind(&task.portrait)
                .bind(task.user_id)
                .bind("")
                .bind(&task.nick_name)
                .bind(task.day as i32)
                .bind(task.interval_hours as i32)
                .bind(&task.reason)
                .bind(status_s)
                .bind(task.executed_rounds as i32)
                .bind(task.total_rounds.map(|v| v as i32))
                .bind(&last_run_s)
                .bind(&next_run_s)
                .bind(&task.last_error)
                .bind(task.consecutive_failures as i32)
                .bind(&created_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    /// 仅局部更新循封任务的用户可编辑字段，避免整行覆盖后台执行器刚推进的 `executed_rounds`/`next_run_at`/`last_error`。
    #[allow(clippy::too_many_arguments)]
    pub async fn patch_loop_ban_fields(
        &self,
        id: &str,
        status: Option<LoopBanStatus>,
        reset_consecutive_failures: bool,
        day: Option<u32>,
        interval_hours: Option<u32>,
        reason: Option<&str>,
        total_rounds: Option<Option<u32>>,
        next_run_at: Option<DateTime<Utc>>,
    ) -> Result<Option<LoopBanTask>> {
        let now_s = Utc::now().to_rfc3339();
        let next_s = next_run_at.map(|d| d.to_rfc3339());
        let status_s = status.map(loop_status_to_str);
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
                    "UPDATE loop_ban_tasks SET updated_at = ",
                );
                qb.push_bind(&now_s);
                if let Some(s) = status_s {
                    qb.push(", status = ").push_bind(s);
                }
                if reset_consecutive_failures {
                    qb.push(", consecutive_failures = 0");
                }
                if let Some(d) = day {
                    qb.push(", day = ").push_bind(i64::from(d));
                }
                if let Some(h) = interval_hours {
                    qb.push(", interval_hours = ").push_bind(i64::from(h));
                }
                if let Some(r) = reason {
                    qb.push(", reason = ").push_bind(r);
                }
                if let Some(tr) = total_rounds {
                    qb.push(", total_rounds = ").push_bind(tr.map(i64::from));
                }
                if let Some(ref ns) = next_s {
                    qb.push(", next_run_at = ").push_bind(ns);
                }
                qb.push(" WHERE id = ").push_bind(id);
                let res = qb.build().execute(pool).await?;
                if res.rows_affected() == 0 {
                    return Ok(None);
                }
            }
            DbBackend::Postgres(pool) => {
                let mut qb = sqlx::QueryBuilder::<sqlx::Postgres>::new(
                    "UPDATE loop_ban_tasks SET updated_at = ",
                );
                qb.push_bind(&now_s);
                if let Some(s) = status_s {
                    qb.push(", status = ").push_bind(s);
                }
                if reset_consecutive_failures {
                    qb.push(", consecutive_failures = 0");
                }
                if let Some(d) = day {
                    qb.push(", day = ").push_bind(d as i32);
                }
                if let Some(h) = interval_hours {
                    qb.push(", interval_hours = ").push_bind(h as i32);
                }
                if let Some(r) = reason {
                    qb.push(", reason = ").push_bind(r);
                }
                if let Some(tr) = total_rounds {
                    qb.push(", total_rounds = ").push_bind(tr.map(|v| v as i32));
                }
                if let Some(ref ns) = next_s {
                    qb.push(", next_run_at = ").push_bind(ns);
                }
                qb.push(" WHERE id = ").push_bind(id);
                let res = qb.build().execute(pool).await?;
                if res.rows_affected() == 0 {
                    return Ok(None);
                }
            }
        }
        self.get_loop_ban(id).await
    }

    pub async fn delete_loop_ban(&self, id: &str) -> Result<bool> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("DELETE FROM loop_ban_tasks WHERE id = ?1")
                    .bind(id)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("DELETE FROM loop_ban_tasks WHERE id = $1")
                    .bind(id)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected > 0)
    }


    // -------------------------------------------------------------------------
    // 10. review_queue
    // -------------------------------------------------------------------------

    pub async fn list_reviews(
        &self,
        status: Option<&str>,
        fid: Option<i64>,
    ) -> Result<Vec<ReviewQueueItem>> {
        let payloads = self.fetch_payloads("review_queue", "created_at DESC").await?;
        let mut items: Vec<ReviewQueueItem> = payloads
            .into_iter()
            .filter_map(|p| serde_json::from_str(&p).ok())
            .collect();
        if let Some(st) = status.filter(|s| !s.is_empty() && *s != "all") {
            items.retain(|i| review_status_to_str(i.status) == st);
        }
        if let Some(target_fid) = fid {
            items.retain(|i| i.fid == target_fid);
        }
        Ok(items)
    }

    pub async fn get_review(&self, id: &str) -> Result<Option<ReviewQueueItem>> {
        let row: Option<(String, Option<String>)> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_as("SELECT payload_json, account_id FROM review_queue WHERE id = ?1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_as("SELECT payload_json, account_id FROM review_queue WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?
            }
        };
        let Some((payload, col_account_id)) = row else {
            return Ok(None);
        };
        let mut item: ReviewQueueItem = serde_json::from_str(&payload)?;
        if item.account_id.as_deref().is_none_or(|s| s.trim().is_empty()) {
            item.account_id = col_account_id.filter(|s| !s.trim().is_empty());
        }
        Ok(Some(item))
    }

    /// 原子认领一条 `pending` 状态的待审记录，将数据库状态转为 `processing`。
    /// 若已被其他请求认领或非 `pending`（或不存在），返回 `Ok(None)`。
    pub async fn claim_review_for_decision(&self, id: &str) -> Result<Option<ReviewQueueItem>> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "UPDATE review_queue SET status = 'processing' WHERE id = ?1 AND status = 'pending'",
                )
                .bind(id)
                .execute(pool)
                .await?
                .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "UPDATE review_queue SET status = 'processing' WHERE id = $1 AND status = 'pending'",
                )
                .bind(id)
                .execute(pool)
                .await?
                .rows_affected()
            }
        };
        if affected == 0 {
            return Ok(None);
        }
        self.get_review(id).await
    }

    /// 外部操作失败或取消时，将 `processing` 状态安全回退为 `pending` 以便重试。
    pub async fn release_review_claim(&self, id: &str) -> Result<()> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "UPDATE review_queue SET status = 'pending' WHERE id = ?1 AND status = 'processing'",
                )
                .bind(id)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "UPDATE review_queue SET status = 'pending' WHERE id = $1 AND status = 'processing'",
                )
                .bind(id)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn upsert_review(&self, item: &ReviewQueueItem) -> Result<()> {
        self.upsert_review_enriched(item, None).await
    }

    pub async fn upsert_review_enriched(
        &self,
        item: &ReviewQueueItem,
        enrichment: Option<&ReviewEnrichment>,
    ) -> Result<()> {
        let mut val = serde_json::to_value(item)?;
        if let (Some(obj), Some(enr)) = (val.as_object_mut(), enrichment) {
            if let Some(p) = &enr.parent_content {
                obj.insert("parent_content".to_string(), Value::String(p.clone()));
            }
            if let Some(c) = &enr.cleaned_content {
                obj.insert("cleaned_content".to_string(), Value::String(c.clone()));
            }
            if !enr.image_urls.is_empty() {
                obj.insert(
                    "image_urls".to_string(),
                    serde_json::to_value(&enr.image_urls)?,
                );
            }
        }
        let payload = serde_json::to_string(&val)?;
        let status_s = review_status_to_str(item.status);
        let account_id_opt = item
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let created_s = item.created_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO review_queue (id, fid, status, account_id, payload_json, created_at) \
                     VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET \
                     fid=excluded.fid, status=excluded.status, \
                     account_id=COALESCE(excluded.account_id, review_queue.account_id), \
                     payload_json=excluded.payload_json",
                )
                .bind(&item.id)
                .bind(item.fid)
                .bind(status_s)
                .bind(account_id_opt)
                .bind(&payload)
                .bind(&created_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO review_queue (id, fid, status, account_id, payload_json, created_at) \
                     VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO UPDATE SET \
                     fid=EXCLUDED.fid, status=EXCLUDED.status, \
                     account_id=COALESCE(EXCLUDED.account_id, review_queue.account_id), \
                     payload_json=EXCLUDED.payload_json",
                )
                .bind(&item.id)
                .bind(item.fid)
                .bind(status_s)
                .bind(account_id_opt)
                .bind(&payload)
                .bind(&created_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_reviews_json(
        &self,
        status: Option<&str>,
        fid: Option<i64>,
    ) -> Result<Vec<Value>> {
        let payloads = self.fetch_payloads("review_queue", "created_at DESC").await?;
        let mut items: Vec<Value> = payloads
            .into_iter()
            .filter_map(|p| serde_json::from_str::<Value>(&p).ok())
            .collect();
        if let Some(st) = status.filter(|s| !s.is_empty() && *s != "all") {
            items.retain(|i| i.get("status").and_then(Value::as_str) == Some(st));
        }
        if let Some(target_fid) = fid {
            items.retain(|i| i.get("fid").and_then(Value::as_i64) == Some(target_fid));
        }
        Ok(items)
    }


    pub async fn pause_active_loop_ban(
        &self,
        id: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<bool> {
        let updated_at = now.to_rfc3339();
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "UPDATE loop_ban_tasks SET status = 'paused', last_error = ?1, updated_at = ?2 \
                 WHERE id = ?3 AND status = 'active'",
            )
            .bind(reason)
            .bind(&updated_at)
            .bind(id)
            .execute(pool)
            .await?
            .rows_affected(),
            DbBackend::Postgres(pool) => sqlx::query(
                "UPDATE loop_ban_tasks SET status = 'paused', last_error = $1, updated_at = $2 \
                 WHERE id = $3 AND status = 'active'",
            )
            .bind(reason)
            .bind(&updated_at)
            .bind(id)
            .execute(pool)
            .await?
            .rows_affected(),
        };
        Ok(affected > 0)
    }

    pub async fn loop_ban_claim_is_active(
        &self,
        id: &str,
        lease_until: DateTime<Utc>,
    ) -> Result<bool> {
        let lease = lease_until.to_rfc3339();
        let matching: Option<i32> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query_scalar(
                "SELECT 1 FROM loop_ban_tasks WHERE id = ?1 AND status = 'active' AND next_run_at = ?2",
            )
            .bind(id)
            .bind(&lease)
            .fetch_optional(pool)
            .await?,
            DbBackend::Postgres(pool) => sqlx::query_scalar(
                "SELECT 1 FROM loop_ban_tasks WHERE id = $1 AND status = 'active' AND next_run_at = $2",
            )
            .bind(id)
            .bind(&lease)
            .fetch_optional(pool)
            .await?,
        };
        Ok(matching.is_some())
    }

    /// 领取一条循封任务：仅当状态和下次执行时间未被别的进程改过时，
    /// 原子地把下次执行时间推到 `lease_until`，并按用户的立即续封操作恢复已暂停的任务。
    pub async fn claim_loop_ban(
        &self,
        task: &LoopBanTask,
        lease_until: DateTime<Utc>,
    ) -> Result<bool> {
        let lease_s = lease_until.to_rfc3339();
        let now_s = Utc::now().to_rfc3339();
        let status = loop_status_to_str(task.status);
        let updated_at = task.updated_at.to_rfc3339();
        // 以库中原始文本做条件，避免不同时间格式导致永远领取不到
        let raw: Option<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar("SELECT next_run_at FROM loop_ban_tasks WHERE id = ?1")
                    .bind(&task.id)
                    .fetch_optional(pool)
                    .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_scalar("SELECT next_run_at FROM loop_ban_tasks WHERE id = $1")
                    .bind(&task.id)
                    .fetch_optional(pool)
                    .await?
            }
        };
        let unchanged =
            |r: &String| DateTime::parse_from_rfc3339(r).map_or(true, |d| d == task.next_run_at);
        let Some(raw) = raw.filter(unchanged) else {
            return Ok(false);
        };
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "UPDATE loop_ban_tasks SET next_run_at = ?1, updated_at = ?2, status = 'active', \
                    consecutive_failures = CASE WHEN status = 'paused' THEN 0 ELSE consecutive_failures END \
                 WHERE id = ?3 AND status = ?4 AND next_run_at = ?5 \
                    AND (status = 'active' OR updated_at = ?6)",
            )
            .bind(&lease_s)
            .bind(&now_s)
            .bind(&task.id)
            .bind(status)
            .bind(&raw)
            .bind(&updated_at)
            .execute(pool)
            .await?
            .rows_affected(),
            DbBackend::Postgres(pool) => sqlx::query(
                "UPDATE loop_ban_tasks SET next_run_at = $1, updated_at = $2, status = 'active', \
                    consecutive_failures = CASE WHEN status = 'paused' THEN 0 ELSE consecutive_failures END \
                 WHERE id = $3 AND status = $4 AND next_run_at = $5 \
                    AND (status = 'active' OR updated_at = $6)",
            )
            .bind(&lease_s)
            .bind(&now_s)
            .bind(&task.id)
            .bind(status)
            .bind(&raw)
            .bind(&updated_at)
            .execute(pool)
            .await?
            .rows_affected(),
        };
        Ok(affected > 0)
    }
}
