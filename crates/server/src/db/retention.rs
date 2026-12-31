use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 23. 7x24 retention maintenance
    // -------------------------------------------------------------------------

    pub async fn run_retention_maintenance(&self, now: DateTime<Utc>) -> Result<RetentionReport> {
        let cutoff_30d = (now - Duration::days(30)).to_rfc3339();
        let cutoff_90d = (now - Duration::days(90)).to_rfc3339();
        let cutoff_180d = (now - Duration::days(180)).to_rfc3339();
        let cutoff_180d_ts = (now - Duration::days(180)).timestamp();
        let cutoff_365d_date = (now - Duration::days(365)).format("%Y-%m-%d").to_string();
        let now_rfc3339 = now.to_rfc3339();
        let mut report = RetentionReport::default();

        match &self.backend {
            DbBackend::Sqlite(pool) => {
                report.deleted_seen_items = sqlx::query(
                    "DELETE FROM patrol_seen_items WHERE seen_at < ?1",
                )
                .bind(&cutoff_30d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_patrol_runs = sqlx::query(
                    "DELETE FROM patrol_runs WHERE started_at < ?1",
                )
                .bind(&cutoff_30d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_deliveries = sqlx::query(
                    "DELETE FROM notification_deliveries WHERE created_at < ?1",
                )
                .bind(&cutoff_30d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_audit_events = sqlx::query(
                    "DELETE FROM audit_events WHERE created_at < ?1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_sign_logs = sqlx::query(
                    "DELETE FROM sign_logs WHERE created_at < ?1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_thread_bump_logs = sqlx::query(
                    "DELETE FROM thread_bump_logs WHERE created_at < ?1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_batch_ban_jobs = sqlx::query(
                    "DELETE FROM batch_ban_jobs WHERE status NOT IN ('pending', 'running') AND updated_at < ?1",
                )
                .bind(&cutoff_30d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_message_snapshots = sqlx::query(
                    "DELETE FROM message_snapshots WHERE last_seen_at < ?1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_patrol_watermarks = sqlx::query(
                    "DELETE FROM patrol_thread_watermarks WHERE updated_at < ?1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_daily_usage_stats = sqlx::query(
                    "DELETE FROM daily_usage_stats WHERE usage_date < ?1",
                )
                .bind(&cutoff_365d_date)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_user_post_archive = sqlx::query(
                    "DELETE FROM user_post_archive WHERE create_time > 0 AND create_time < ?1 AND tid NOT IN (SELECT tid FROM archive_sync_state)",
                )
                .bind(cutoff_180d_ts)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_confirm_cards = sqlx::query(
                    "DELETE FROM confirm_cards WHERE expires_at < ?1",
                )
                .bind(&now_rfc3339)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_reviews = sqlx::query(
                    "DELETE FROM review_queue WHERE status != 'pending' AND created_at < ?1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_assistant_messages = sqlx::query(
                    "DELETE FROM assistant_messages WHERE created_at < ?1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_assistant_sessions = sqlx::query(
                    "DELETE FROM assistant_sessions WHERE updated_at < ?1 AND session_id NOT IN (SELECT DISTINCT session_id FROM assistant_messages)",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_user_forum_snapshots = sqlx::query(
                    "DELETE FROM user_forum_snapshots WHERE last_seen_at < ?1",
                )
                .bind(&cutoff_180d)
                .execute(pool)
                .await?
                .rows_affected();
                report.wal_checkpointed = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
                    .execute(pool)
                    .await
                    .is_ok();
            }
            DbBackend::Postgres(pool) => {
                report.deleted_seen_items = sqlx::query(
                    "DELETE FROM patrol_seen_items WHERE seen_at < $1",
                )
                .bind(&cutoff_30d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_patrol_runs = sqlx::query(
                    "DELETE FROM patrol_runs WHERE started_at < $1",
                )
                .bind(&cutoff_30d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_deliveries = sqlx::query(
                    "DELETE FROM notification_deliveries WHERE created_at < $1",
                )
                .bind(&cutoff_30d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_audit_events = sqlx::query(
                    "DELETE FROM audit_events WHERE created_at < $1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_sign_logs = sqlx::query(
                    "DELETE FROM sign_logs WHERE created_at < $1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_thread_bump_logs = sqlx::query(
                    "DELETE FROM thread_bump_logs WHERE created_at < $1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_batch_ban_jobs = sqlx::query(
                    "DELETE FROM batch_ban_jobs WHERE status NOT IN ('pending', 'running') AND updated_at < $1",
                )
                .bind(&cutoff_30d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_message_snapshots = sqlx::query(
                    "DELETE FROM message_snapshots WHERE last_seen_at < $1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_patrol_watermarks = sqlx::query(
                    "DELETE FROM patrol_thread_watermarks WHERE updated_at < $1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_daily_usage_stats = sqlx::query(
                    "DELETE FROM daily_usage_stats WHERE usage_date < $1",
                )
                .bind(&cutoff_365d_date)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_user_post_archive = sqlx::query(
                    "DELETE FROM user_post_archive WHERE create_time > 0 AND create_time < $1 AND tid NOT IN (SELECT tid FROM archive_sync_state)",
                )
                .bind(cutoff_180d_ts)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_confirm_cards = sqlx::query(
                    "DELETE FROM confirm_cards WHERE expires_at < $1",
                )
                .bind(&now_rfc3339)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_reviews = sqlx::query(
                    "DELETE FROM review_queue WHERE status != 'pending' AND created_at < $1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_assistant_messages = sqlx::query(
                    "DELETE FROM assistant_messages WHERE created_at < $1",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_assistant_sessions = sqlx::query(
                    "DELETE FROM assistant_sessions WHERE updated_at < $1 AND session_id NOT IN (SELECT DISTINCT session_id FROM assistant_messages)",
                )
                .bind(&cutoff_90d)
                .execute(pool)
                .await?
                .rows_affected();
                report.deleted_user_forum_snapshots = sqlx::query(
                    "DELETE FROM user_forum_snapshots WHERE last_seen_at < $1",
                )
                .bind(&cutoff_180d)
                .execute(pool)
                .await?
                .rows_affected();
            }
        }
        report.deleted_history_analysis_cache =
            self.purge_expired_history_analysis_cache().await.unwrap_or(0);
        Ok(report)
    }

    /// D4-02: 删除指定用户（portrait）在本地存储的档案、备注、曾用名、发言快照与分析缓存
    pub async fn erase_user_data(&self, portrait: &str) -> Result<serde_json::Value> {
        let raw = portrait.trim();
        let norm = crate::state::normalize_portrait(raw);
        let p_alt = if norm.is_empty() { raw } else { norm.as_str() };
        let (
            user_local_notes,
            user_alias_history,
            user_forum_snapshots,
            user_history_analysis_cache,
            user_post_archive,
            message_snapshots,
            bookmarks,
        ) = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                let n = sqlx::query(
                    "DELETE FROM user_local_notes WHERE portrait = ?1 OR portrait = ?2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let a = sqlx::query(
                    "DELETE FROM user_alias_history WHERE portrait = ?1 OR portrait = ?2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let s = sqlx::query(
                    "DELETE FROM user_forum_snapshots WHERE portrait = ?1 OR portrait = ?2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let c = sqlx::query(
                    "DELETE FROM user_history_analysis_cache WHERE portrait = ?1 OR portrait = ?2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let p = sqlx::query(
                    "DELETE FROM user_post_archive WHERE portrait = ?1 OR portrait = ?2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let m = sqlx::query(
                    "DELETE FROM message_snapshots WHERE author_portrait = ?1 OR author_portrait = ?2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let b = sqlx::query(
                    "DELETE FROM bookmarks WHERE author_portrait = ?1 OR author_portrait = ?2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                tx.commit().await?;
                (n, a, s, c, p, m, b)
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                let n = sqlx::query(
                    "DELETE FROM user_local_notes WHERE portrait = $1 OR portrait = $2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let a = sqlx::query(
                    "DELETE FROM user_alias_history WHERE portrait = $1 OR portrait = $2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let s = sqlx::query(
                    "DELETE FROM user_forum_snapshots WHERE portrait = $1 OR portrait = $2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let c = sqlx::query(
                    "DELETE FROM user_history_analysis_cache WHERE portrait = $1 OR portrait = $2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let p = sqlx::query(
                    "DELETE FROM user_post_archive WHERE portrait = $1 OR portrait = $2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let m = sqlx::query(
                    "DELETE FROM message_snapshots WHERE author_portrait = $1 OR author_portrait = $2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                let b = sqlx::query(
                    "DELETE FROM bookmarks WHERE author_portrait = $1 OR author_portrait = $2",
                )
                .bind(raw)
                .bind(p_alt)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                tx.commit().await?;
                (n, a, s, c, p, m, b)
            }
        };
        Ok(serde_json::json!({
            "portrait": p_alt,
            "deleted": {
                "user_local_notes": user_local_notes,
                "user_alias_history": user_alias_history,
                "user_forum_snapshots": user_forum_snapshots,
                "user_history_analysis_cache": user_history_analysis_cache,
                "user_post_archive": user_post_archive,
                "message_snapshots": message_snapshots,
                "bookmarks": bookmarks,
            }
        }))
    }

    // -------------------------------------------------------------------------
    // 每日模型用量 / 循封任务领取 / 收尾
    // -------------------------------------------------------------------------

    pub async fn get_daily_usage(&self, date: &str) -> Result<Option<DailyUsageSnapshot>> {
        const COLS: &str = "usage_date, used_tokens, prompt_tokens, cached_input_tokens, \
                            cache_creation_tokens, completion_tokens";
        Ok(match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(&format!("SELECT {COLS} FROM daily_usage_stats WHERE usage_date = ?1"))
                    .bind(date)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| usage_from_row(&r))
                    .transpose()?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(&format!("SELECT {COLS} FROM daily_usage_stats WHERE usage_date = $1"))
                    .bind(date)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| usage_from_row(&r))
                    .transpose()?
            }
        })
    }

    /// 按 UTC 日期原子累加用量并返回累加后的总数；多个进程同时写入也不会互相覆盖
    pub async fn accumulate_daily_usage(
        &self,
        delta: &DailyUsageSnapshot,
    ) -> Result<DailyUsageSnapshot> {
        let sql = |p: &str| {
            let sets: Vec<String> = [
                "used_tokens",
                "prompt_tokens",
                "cached_input_tokens",
                "cache_creation_tokens",
                "completion_tokens",
            ]
            .iter()
            .map(|c| format!("{c} = daily_usage_stats.{c} + excluded.{c}"))
            .collect();
            format!(
                "INSERT INTO daily_usage_stats (usage_date, used_tokens, prompt_tokens, \
                 cached_input_tokens, cache_creation_tokens, completion_tokens, updated_at) \
                 VALUES ({p}1,{p}2,{p}3,{p}4,{p}5,{p}6,{p}7) \
                 ON CONFLICT(usage_date) DO UPDATE SET {}, updated_at = excluded.updated_at \
                 RETURNING usage_date, used_tokens, prompt_tokens, cached_input_tokens, \
                 cache_creation_tokens, completion_tokens",
                sets.join(", ")
            )
        };
        let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
        let now = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => usage_from_row(
                &sqlx::query(&sql("?"))
                    .bind(&delta.date)
                    .bind(n(delta.used_tokens))
                    .bind(n(delta.prompt_tokens))
                    .bind(n(delta.cached_input_tokens))
                    .bind(n(delta.cache_creation_tokens))
                    .bind(n(delta.completion_tokens))
                    .bind(&now)
                    .fetch_one(pool)
                    .await?,
            ),
            DbBackend::Postgres(pool) => usage_from_row(
                &sqlx::query(&sql("$"))
                    .bind(&delta.date)
                    .bind(n(delta.used_tokens))
                    .bind(n(delta.prompt_tokens))
                    .bind(n(delta.cached_input_tokens))
                    .bind(n(delta.cache_creation_tokens))
                    .bind(n(delta.completion_tokens))
                    .bind(&now)
                    .fetch_one(pool)
                    .await?,
            ),
        }
    }


    // -------------------------------------------------------------------------
    // Round 9: 贴吧专属历史分析画像与分析结果缓存 CRUD
    // -------------------------------------------------------------------------

    pub async fn list_forum_analysis_profiles(&self) -> Result<Vec<ForumAnalysisProfile>> {
        let rows: Vec<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar(
                    "SELECT profile_json FROM forum_analysis_profiles ORDER BY fid ASC",
                )
                .fetch_all(pool)
                .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_scalar(
                    "SELECT profile_json FROM forum_analysis_profiles ORDER BY fid ASC",
                )
                .fetch_all(pool)
                .await?
            }
        };
        let mut out = Vec::with_capacity(rows.len());
        for raw in rows {
            if let Ok(profile) = serde_json::from_str::<ForumAnalysisProfile>(&raw) {
                out.push(profile);
            }
        }
        Ok(out)
    }

    pub async fn get_forum_analysis_profile(
        &self,
        fid: i64,
    ) -> Result<Option<ForumAnalysisProfile>> {
        let raw: Option<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar(
                    "SELECT profile_json FROM forum_analysis_profiles WHERE fid = ?1",
                )
                .bind(fid)
                .fetch_optional(pool)
                .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_scalar(
                    "SELECT profile_json FROM forum_analysis_profiles WHERE fid = $1",
                )
                .bind(fid)
                .fetch_optional(pool)
                .await?
            }
        };
        match raw {
            Some(s) => Ok(Some(
                serde_json::from_str::<ForumAnalysisProfile>(&s)
                    .context("反序列化吧历史分析画像失败")?,
            )),
            None => Ok(None),
        }
    }

    pub async fn upsert_forum_analysis_profile(
        &self,
        profile: &ForumAnalysisProfile,
    ) -> Result<()> {
        let profile_json = serde_json::to_string(profile)?;
        let profile_hash = profile.compute_hash();
        let updated_s = profile.updated_at.to_rfc3339();
        let version = i32::try_from(profile.version).unwrap_or(i32::MAX);
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO forum_analysis_profiles (fid, fname, profile_json, profile_hash, enabled, version, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7) \
                     ON CONFLICT(fid) DO UPDATE SET \
                     fname=excluded.fname, profile_json=excluded.profile_json, \
                     profile_hash=excluded.profile_hash, enabled=excluded.enabled, \
                     version=excluded.version, updated_at=excluded.updated_at",
                )
                .bind(profile.fid)
                .bind(&profile.fname)
                .bind(&profile_json)
                .bind(&profile_hash)
                .bind(i64::from(profile.enabled))
                .bind(i64::from(version))
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO forum_analysis_profiles (fid, fname, profile_json, profile_hash, enabled, version, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7) \
                     ON CONFLICT(fid) DO UPDATE SET \
                     fname=EXCLUDED.fname, profile_json=EXCLUDED.profile_json, \
                     profile_hash=EXCLUDED.profile_hash, enabled=EXCLUDED.enabled, \
                     version=EXCLUDED.version, updated_at=EXCLUDED.updated_at",
                )
                .bind(profile.fid)
                .bind(&profile.fname)
                .bind(&profile_json)
                .bind(&profile_hash)
                .bind(profile.enabled)
                .bind(version)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn delete_forum_analysis_profile(&self, fid: i64) -> Result<bool> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("DELETE FROM forum_analysis_profiles WHERE fid = ?1")
                    .bind(fid)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("DELETE FROM forum_analysis_profiles WHERE fid = $1")
                    .bind(fid)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected > 0)
    }

    pub async fn get_history_analysis_cache(
        &self,
        portrait: &str,
        fid: i64,
        profile_hash: &str,
    ) -> Result<Option<HistoryAnalysisResult>> {
        let row: Option<(String, String)> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_as(
                    "SELECT result_json, expires_at FROM user_history_analysis_cache \
                     WHERE portrait = ?1 AND fid = ?2 AND profile_hash = ?3",
                )
                .bind(portrait)
                .bind(fid)
                .bind(profile_hash)
                .fetch_optional(pool)
                .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_as(
                    "SELECT result_json, expires_at FROM user_history_analysis_cache \
                     WHERE portrait = $1 AND fid = $2 AND profile_hash = $3",
                )
                .bind(portrait)
                .bind(fid)
                .bind(profile_hash)
                .fetch_optional(pool)
                .await?
            }
        };
        let Some((result_json, expires_at_s)) = row else {
            return Ok(None);
        };
        let expires_at = parse_dt(&expires_at_s);
        if expires_at <= Utc::now() {
            return Ok(None);
        }
        let mut parsed: HistoryAnalysisResult =
            serde_json::from_str(&result_json).context("反序列化历史分析缓存失败")?;
        parsed.cached = true;
        Ok(Some(parsed))
    }

    pub async fn upsert_history_analysis_cache(
        &self,
        result: &HistoryAnalysisResult,
    ) -> Result<()> {
        let result_json = serde_json::to_string(result)?;
        let expires_s = result.expires_at.to_rfc3339();
        let updated_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO user_history_analysis_cache (portrait, fid, profile_hash, result_json, expires_at, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6) \
                     ON CONFLICT(portrait, fid, profile_hash) DO UPDATE SET \
                     result_json=excluded.result_json, expires_at=excluded.expires_at, updated_at=excluded.updated_at",
                )
                .bind(&result.portrait)
                .bind(result.fid)
                .bind(&result.profile_hash)
                .bind(&result_json)
                .bind(&expires_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO user_history_analysis_cache (portrait, fid, profile_hash, result_json, expires_at, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6) \
                     ON CONFLICT(portrait, fid, profile_hash) DO UPDATE SET \
                     result_json=EXCLUDED.result_json, expires_at=EXCLUDED.expires_at, updated_at=EXCLUDED.updated_at",
                )
                .bind(&result.portrait)
                .bind(result.fid)
                .bind(&result.profile_hash)
                .bind(&result_json)
                .bind(&expires_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn purge_expired_history_analysis_cache(&self) -> Result<u64> {
        let now_s = Utc::now().to_rfc3339();
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("DELETE FROM user_history_analysis_cache WHERE expires_at <= ?1")
                    .bind(&now_s)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("DELETE FROM user_history_analysis_cache WHERE expires_at <= $1")
                    .bind(&now_s)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected)
    }


}
