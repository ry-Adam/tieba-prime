use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 14. audit_events
    // -------------------------------------------------------------------------

    pub async fn append_audit_event(&self, event: &AuditEvent) -> Result<()> {
        let payload = serde_json::to_string(event)?;
        let created_s = event.created_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO audit_events (id, actor, action, ok, payload_json, created_at) \
                     VALUES (?1,?2,?3,?4,?5,?6)",
                )
                .bind(&event.id)
                .bind(&event.actor)
                .bind(&event.action)
                .bind(i64::from(event.ok))
                .bind(&payload)
                .bind(&created_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO audit_events (id, actor, action, ok, payload_json, created_at) \
                     VALUES ($1,$2,$3,$4,$5,$6)",
                )
                .bind(&event.id)
                .bind(&event.actor)
                .bind(&event.action)
                .bind(event.ok)
                .bind(&payload)
                .bind(&created_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_audit_events(&self, limit: u32) -> Result<Vec<AuditEvent>> {
        let lim = i64::from(limit.clamp(1, 500));
        let payloads: Vec<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("SELECT payload_json FROM audit_events ORDER BY created_at DESC LIMIT ?1")
                    .bind(lim)
                    .fetch_all(pool)
                    .await?
                    .into_iter()
                    .map(|r| r.get("payload_json"))
                    .collect()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("SELECT payload_json FROM audit_events ORDER BY created_at DESC LIMIT $1")
                    .bind(lim)
                    .fetch_all(pool)
                    .await?
                    .into_iter()
                    .map(|r| r.get("payload_json"))
                    .collect()
            }
        };
        Ok(payloads
            .into_iter()
            .filter_map(|p| serde_json::from_str(&p).ok())
            .collect())
    }

    // -------------------------------------------------------------------------
    // 15. notification_channels
    // -------------------------------------------------------------------------

    pub async fn list_notification_channels(&self) -> Result<Vec<NotificationChannel>> {
        let resolved = self.list_resolved_channels().await?;
        Ok(resolved.into_iter().map(|r| r.channel).collect())
    }

    pub async fn list_resolved_channels(&self) -> Result<Vec<ResolvedNotificationChannel>> {
        let rows: Vec<(Option<String>, String)> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "SELECT secrets_enc, payload_json FROM notification_channels ORDER BY updated_at DESC",
            )
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| (r.get("secrets_enc"), r.get("payload_json")))
            .collect(),
            DbBackend::Postgres(pool) => sqlx::query(
                "SELECT secrets_enc, payload_json FROM notification_channels ORDER BY updated_at DESC",
            )
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| (r.get("secrets_enc"), r.get("payload_json")))
            .collect(),
        };
        let mut out = Vec::with_capacity(rows.len());
        for (enc, payload) in rows {
            if let Ok(public_ch) = serde_json::from_str::<NotificationChannel>(&payload) {
                let decrypted_cfg = self
                    .cipher
                    .decrypt_opt(enc.as_deref())
                    .unwrap_or(None)
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .unwrap_or_else(|| public_ch.config.clone());
                let mut full_ch = public_ch.clone();
                full_ch.config = decrypted_cfg;
                let mut resolved = ResolvedNotificationChannel::from_channel(full_ch);
                resolved.channel = public_ch;
                out.push(resolved);
            }
        }
        Ok(out)
    }

    pub async fn get_resolved_channel(
        &self,
        id: &str,
    ) -> Result<Option<ResolvedNotificationChannel>> {
        Ok(self
            .list_resolved_channels()
            .await?
            .into_iter()
            .find(|c| c.channel.id == id))
    }

    pub async fn upsert_notification_channel(
        &self,
        channel: &NotificationChannel,
    ) -> Result<NotificationChannel> {
        let mut merged_config = channel.config.clone();
        // 从数据库密文读取已有真实配置，避免误合并已脱敏的公开摘要（CR-51）
        let existing_enc: Option<Option<String>> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("SELECT secrets_enc FROM notification_channels WHERE id = ?1")
                    .bind(&channel.id)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.try_get::<Option<String>, _>("secrets_enc").ok().flatten())
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("SELECT secrets_enc FROM notification_channels WHERE id = $1")
                    .bind(&channel.id)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.try_get::<Option<String>, _>("secrets_enc").ok().flatten())
            }
        };
        if let Some(Some(enc)) = existing_enc
            && let Ok(decrypted) = self.cipher.decrypt(&enc)
            && let Ok(old_val) = serde_json::from_str::<Value>(&decrypted)
            && let (Some(new_map), Some(old_map)) =
                (merged_config.as_object_mut(), old_val.as_object())
        {
            let endpoint_keys = [
                "url",
                "webhook",
                "webhook_url",
                "endpoint",
                "base_url",
                "server",
                "server_url",
                "api_url",
                "host",
            ];
            let norm_url = |v: &Value| {
                v.as_str()
                    .map(|s| s.trim().trim_end_matches('/').to_ascii_lowercase())
            };
            let endpoint_changed = endpoint_keys.iter().any(|k| {
                let old_u = old_map.get(*k).and_then(norm_url);
                let new_u = new_map.get(*k).and_then(norm_url);
                match (old_u, new_u) {
                    (Some(o), Some(n)) => !o.is_empty() && !n.is_empty() && o != n,
                    _ => false,
                }
            });
            // D1-08: 通知渠道目标地址变更时不得沿用旧密钥，防止凭据被重放/外泄到新端点
            if !endpoint_changed {
                for (k, old_v) in old_map {
                    let is_missing_or_redacted = match new_map.get(k) {
                        None | Some(Value::Null) => true,
                        Some(Value::String(s)) => {
                            s.trim().is_empty() || crate::crypto::is_redacted_placeholder(s)
                        }
                        _ => false,
                    };
                    if is_missing_or_redacted {
                        new_map.insert(k.clone(), old_v.clone());
                    }
                }
            }
        }
        let full_config_json = serde_json::to_string(&merged_config)?;
        let secrets_enc = Some(self.cipher.encrypt(&full_config_json)?);
        let mut public_ch = channel.clone();
        public_ch.config = redact_channel_config(&merged_config);
        public_ch.updated_at = Utc::now();
        let payload = serde_json::to_string(&public_ch)?;
        let ch_type = channel_type_to_str(public_ch.channel_type);
        let updated_s = public_ch.updated_at.to_rfc3339();

        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO notification_channels (id, channel_type, enabled, secrets_enc, payload_json, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET \
                     channel_type=excluded.channel_type, enabled=excluded.enabled, \
                     secrets_enc=excluded.secrets_enc, payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                )
                .bind(&public_ch.id)
                .bind(ch_type)
                .bind(i64::from(public_ch.enabled))
                .bind(&secrets_enc)
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO notification_channels (id, channel_type, enabled, secrets_enc, payload_json, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO UPDATE SET \
                     channel_type=EXCLUDED.channel_type, enabled=EXCLUDED.enabled, \
                     secrets_enc=EXCLUDED.secrets_enc, payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                )
                .bind(&public_ch.id)
                .bind(ch_type)
                .bind(public_ch.enabled)
                .bind(&secrets_enc)
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(public_ch)
    }

    pub async fn delete_notification_channel(&self, id: &str) -> Result<bool> {
        self.delete_by_id("notification_channels", id).await
    }

    // -------------------------------------------------------------------------
    // 16. notification_routes
    // -------------------------------------------------------------------------

    pub async fn list_notification_routes(&self) -> Result<Vec<NotificationRoute>> {
        let payloads = self
            .fetch_payloads("notification_routes", "updated_at DESC")
            .await?;
        Ok(payloads
            .into_iter()
            .filter_map(|p| serde_json::from_str(&p).ok())
            .collect())
    }

    pub async fn upsert_notification_route(&self, route: &NotificationRoute) -> Result<()> {
        let payload = serde_json::to_string(route)?;
        let updated_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO notification_routes (id, enabled, payload_json, updated_at) \
                     VALUES (?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET \
                     enabled=excluded.enabled, payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                )
                .bind(&route.id)
                .bind(i64::from(route.enabled))
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO notification_routes (id, enabled, payload_json, updated_at) \
                     VALUES ($1,$2,$3,$4) ON CONFLICT(id) DO UPDATE SET \
                     enabled=EXCLUDED.enabled, payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                )
                .bind(&route.id)
                .bind(route.enabled)
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn delete_notification_route(&self, id: &str) -> Result<bool> {
        self.delete_by_id("notification_routes", id).await
    }

    // -------------------------------------------------------------------------
    // 17. patrol_seen_items
    // -------------------------------------------------------------------------

    pub async fn is_patrol_seen(&self, item_key: &str) -> Result<bool> {
        let found: bool = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query("SELECT 1 FROM patrol_seen_items WHERE item_key = ?1")
                .bind(item_key)
                .fetch_optional(pool)
                .await?
                .is_some(),
            DbBackend::Postgres(pool) => sqlx::query("SELECT 1 FROM patrol_seen_items WHERE item_key = $1")
                .bind(item_key)
                .fetch_optional(pool)
                .await?
                .is_some(),
        };
        Ok(found)
    }

    pub async fn mark_patrol_seen(&self, item_key: &str, fid: i64) -> Result<bool> {
        let now_s = Utc::now().to_rfc3339();
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO patrol_seen_items (item_key, fid, seen_at) VALUES (?1,?2,?3) \
                     ON CONFLICT(item_key) DO NOTHING",
                )
                .bind(item_key)
                .bind(fid)
                .bind(&now_s)
                .execute(pool)
                .await?
                .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO patrol_seen_items (item_key, fid, seen_at) VALUES ($1,$2,$3) \
                     ON CONFLICT(item_key) DO NOTHING",
                )
                .bind(item_key)
                .bind(fid)
                .bind(&now_s)
                .execute(pool)
                .await?
                .rows_affected()
            }
        };
        Ok(affected > 0)
    }


    // -------------------------------------------------------------------------
    // 20. notification_deliveries
    // -------------------------------------------------------------------------

    pub async fn insert_notification_delivery(
        &self,
        rec: &NotificationDeliveryRecord,
    ) -> Result<()> {
        let created_s = rec.created_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO notification_deliveries \
                     (id, channel_id, channel_name, title, body, status, error, attempts, created_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                )
                .bind(&rec.id)
                .bind(&rec.channel_id)
                .bind(&rec.channel_name)
                .bind(&rec.title)
                .bind(&rec.body)
                .bind(&rec.status)
                .bind(&rec.error)
                .bind(rec.attempts as i64)
                .bind(&created_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO notification_deliveries \
                     (id, channel_id, channel_name, title, body, status, error, attempts, created_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
                )
                .bind(&rec.id)
                .bind(&rec.channel_id)
                .bind(&rec.channel_name)
                .bind(&rec.title)
                .bind(&rec.body)
                .bind(&rec.status)
                .bind(&rec.error)
                .bind(rec.attempts as i32)
                .bind(&created_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_notification_deliveries(
        &self,
        limit: u32,
    ) -> Result<Vec<NotificationDeliveryRecord>> {
        let lim = limit.clamp(1, 200) as i64;
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT id, channel_id, channel_name, title, body, status, error, attempts, created_at \
                     FROM notification_deliveries ORDER BY created_at DESC LIMIT ?1",
                )
                .bind(lim)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| NotificationDeliveryRecord {
                        id: r.get("id"),
                        channel_id: r.get("channel_id"),
                        channel_name: r.get("channel_name"),
                        title: r.get("title"),
                        body: r.get("body"),
                        status: r.get("status"),
                        error: r.get("error"),
                        attempts: r.get::<i64, _>("attempts").max(0) as u32,
                        created_at: parse_dt(&r.get::<String, _>("created_at")),
                    })
                    .collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT id, channel_id, channel_name, title, body, status, error, attempts, created_at \
                     FROM notification_deliveries ORDER BY created_at DESC LIMIT $1",
                )
                .bind(lim)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| NotificationDeliveryRecord {
                        id: r.get("id"),
                        channel_id: r.get("channel_id"),
                        channel_name: r.get("channel_name"),
                        title: r.get("title"),
                        body: r.get("body"),
                        status: r.get("status"),
                        error: r.get("error"),
                        attempts: r.get::<i32, _>("attempts").max(0) as u32,
                        created_at: parse_dt(&r.get::<String, _>("created_at")),
                    })
                    .collect())
            }
        }
    }

    pub async fn get_notification_delivery(
        &self,
        id: &str,
    ) -> Result<Option<NotificationDeliveryRecord>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query(
                    "SELECT id, channel_id, channel_name, title, body, status, error, attempts, created_at \
                     FROM notification_deliveries WHERE id = ?1",
                )
                .bind(id)
                .fetch_optional(pool)
                .await?;
                Ok(row.map(|r| NotificationDeliveryRecord {
                    id: r.get("id"),
                    channel_id: r.get("channel_id"),
                    channel_name: r.get("channel_name"),
                    title: r.get("title"),
                    body: r.get("body"),
                    status: r.get("status"),
                    error: r.get("error"),
                    attempts: r.get::<i64, _>("attempts").max(0) as u32,
                    created_at: parse_dt(&r.get::<String, _>("created_at")),
                }))
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query(
                    "SELECT id, channel_id, channel_name, title, body, status, error, attempts, created_at \
                     FROM notification_deliveries WHERE id = $1",
                )
                .bind(id)
                .fetch_optional(pool)
                .await?;
                Ok(row.map(|r| NotificationDeliveryRecord {
                    id: r.get("id"),
                    channel_id: r.get("channel_id"),
                    channel_name: r.get("channel_name"),
                    title: r.get("title"),
                    body: r.get("body"),
                    status: r.get("status"),
                    error: r.get("error"),
                    attempts: r.get::<i32, _>("attempts").max(0) as u32,
                    created_at: parse_dt(&r.get::<String, _>("created_at")),
                }))
            }
        }
    }

    pub async fn update_notification_delivery(
        &self,
        id: &str,
        status: &str,
        error: Option<&str>,
        attempts: u32,
    ) -> Result<Option<NotificationDeliveryRecord>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "UPDATE notification_deliveries SET status = ?1, error = ?2, attempts = ?3 WHERE id = ?4",
                )
                .bind(status)
                .bind(error)
                .bind(attempts as i64)
                .bind(id)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "UPDATE notification_deliveries SET status = $1, error = $2, attempts = $3 WHERE id = $4",
                )
                .bind(status)
                .bind(error)
                .bind(attempts as i32)
                .bind(id)
                .execute(pool)
                .await?;
            }
        }
        self.get_notification_delivery(id).await
    }

    // -------------------------------------------------------------------------
    // 21. patrol_thread_watermarks
    // -------------------------------------------------------------------------

    pub async fn get_patrol_watermark(&self, fid: i64, tid: i64) -> Result<Option<i64>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query(
                    "SELECT last_reply_count FROM patrol_thread_watermarks WHERE fid = ?1 AND tid = ?2",
                )
                .bind(fid)
                .bind(tid)
                .fetch_optional(pool)
                .await?;
                Ok(row.map(|r| r.get("last_reply_count")))
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query(
                    "SELECT last_reply_count FROM patrol_thread_watermarks WHERE fid = $1 AND tid = $2",
                )
                .bind(fid)
                .bind(tid)
                .fetch_optional(pool)
                .await?;
                Ok(row.map(|r| r.get("last_reply_count")))
            }
        }
    }

    pub async fn upsert_patrol_watermark(
        &self,
        fid: i64,
        tid: i64,
        last_reply_count: i64,
    ) -> Result<()> {
        let now_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO patrol_thread_watermarks (fid, tid, last_reply_count, updated_at) \
                     VALUES (?1,?2,?3,?4) \
                     ON CONFLICT(fid, tid) DO UPDATE SET \
                     last_reply_count=excluded.last_reply_count, updated_at=excluded.updated_at",
                )
                .bind(fid)
                .bind(tid)
                .bind(last_reply_count)
                .bind(&now_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO patrol_thread_watermarks (fid, tid, last_reply_count, updated_at) \
                     VALUES ($1,$2,$3,$4) \
                     ON CONFLICT(fid, tid) DO UPDATE SET \
                     last_reply_count=EXCLUDED.last_reply_count, updated_at=EXCLUDED.updated_at",
                )
                .bind(fid)
                .bind(tid)
                .bind(last_reply_count)
                .bind(&now_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // 22. patrol_runs
    // -------------------------------------------------------------------------

    pub async fn insert_patrol_run(&self, rec: &PatrolRunRecord) -> Result<()> {
        let started_s = rec.started_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO patrol_runs \
                     (id, fid, forum_name, started_at, scanned_threads, scanned_replies, scanned_images, \
                      cache_hits, llm_calls, queued_reviews, auto_executed, radar_alerts, duration_ms, status) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
                )
                .bind(&rec.id)
                .bind(rec.fid)
                .bind(&rec.forum_name)
                .bind(&started_s)
                .bind(rec.scanned_threads as i64)
                .bind(rec.scanned_replies as i64)
                .bind(rec.scanned_images as i64)
                .bind(rec.cache_hits as i64)
                .bind(rec.llm_calls as i64)
                .bind(rec.queued_reviews as i64)
                .bind(rec.auto_executed as i64)
                .bind(rec.radar_alerts as i64)
                .bind(rec.duration_ms as i64)
                .bind(&rec.status)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO patrol_runs \
                     (id, fid, forum_name, started_at, scanned_threads, scanned_replies, scanned_images, \
                      cache_hits, llm_calls, queued_reviews, auto_executed, radar_alerts, duration_ms, status) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
                )
                .bind(&rec.id)
                .bind(rec.fid)
                .bind(&rec.forum_name)
                .bind(&started_s)
                .bind(rec.scanned_threads as i32)
                .bind(rec.scanned_replies as i32)
                .bind(rec.scanned_images as i32)
                .bind(rec.cache_hits as i32)
                .bind(rec.llm_calls as i32)
                .bind(rec.queued_reviews as i32)
                .bind(rec.auto_executed as i32)
                .bind(rec.radar_alerts as i32)
                .bind(rec.duration_ms as i64)
                .bind(&rec.status)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_patrol_runs(&self, limit: u32) -> Result<Vec<PatrolRunRecord>> {
        let lim = limit.clamp(1, 200) as i64;
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT id, fid, forum_name, started_at, scanned_threads, scanned_replies, scanned_images, \
                     cache_hits, llm_calls, queued_reviews, auto_executed, radar_alerts, duration_ms, status \
                     FROM patrol_runs ORDER BY started_at DESC LIMIT ?1",
                )
                .bind(lim)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| PatrolRunRecord {
                        id: r.get("id"),
                        fid: r.get("fid"),
                        forum_name: r.get("forum_name"),
                        started_at: parse_dt(&r.get::<String, _>("started_at")),
                        scanned_threads: r.get::<i64, _>("scanned_threads").max(0) as u32,
                        scanned_replies: r.get::<i64, _>("scanned_replies").max(0) as u32,
                        scanned_images: r.get::<i64, _>("scanned_images").max(0) as u32,
                        cache_hits: r.get::<i64, _>("cache_hits").max(0) as u32,
                        llm_calls: r.get::<i64, _>("llm_calls").max(0) as u32,
                        queued_reviews: r.get::<i64, _>("queued_reviews").max(0) as u32,
                        auto_executed: r.get::<i64, _>("auto_executed").max(0) as u32,
                        radar_alerts: r.get::<i64, _>("radar_alerts").max(0) as u32,
                        duration_ms: r.get::<i64, _>("duration_ms").max(0) as u64,
                        status: r.get("status"),
                    })
                    .collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT id, fid, forum_name, started_at, scanned_threads, scanned_replies, scanned_images, \
                     cache_hits, llm_calls, queued_reviews, auto_executed, radar_alerts, duration_ms, status \
                     FROM patrol_runs ORDER BY started_at DESC LIMIT $1",
                )
                .bind(lim)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| PatrolRunRecord {
                        id: r.get("id"),
                        fid: r.get("fid"),
                        forum_name: r.get("forum_name"),
                        started_at: parse_dt(&r.get::<String, _>("started_at")),
                        scanned_threads: r.get::<i32, _>("scanned_threads").max(0) as u32,
                        scanned_replies: r.get::<i32, _>("scanned_replies").max(0) as u32,
                        scanned_images: r.get::<i32, _>("scanned_images").max(0) as u32,
                        cache_hits: r.get::<i32, _>("cache_hits").max(0) as u32,
                        llm_calls: r.get::<i32, _>("llm_calls").max(0) as u32,
                        queued_reviews: r.get::<i32, _>("queued_reviews").max(0) as u32,
                        auto_executed: r.get::<i32, _>("auto_executed").max(0) as u32,
                        radar_alerts: r.get::<i32, _>("radar_alerts").max(0) as u32,
                        duration_ms: r.get::<i64, _>("duration_ms").max(0) as u64,
                        status: r.get("status"),
                    })
                    .collect())
            }
        }
    }


}
