use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 新增：原子更新循封状态 / 确认卡持久化 / 全局设置 KV / 密钥轮换
    // -------------------------------------------------------------------------

    /// 仅当任务仍处于 active 状态时写回执行结果，防止并发删除或暂停后被旧任务复活（CR-21）
    pub async fn update_loop_ban_if_active(&self, task: &LoopBanTask) -> Result<bool> {
        let status_s = loop_status_to_str(task.status);
        let last_s = task.last_run_at.map(|d| d.to_rfc3339());
        let next_s = task.next_run_at.to_rfc3339();
        let updated_s = task.updated_at.to_rfc3339();
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "UPDATE loop_ban_tasks SET status = ?1, executed_rounds = ?2, last_run_at = ?3, \
                 next_run_at = ?4, last_error = ?5, consecutive_failures = ?6, updated_at = ?7 \
                 WHERE id = ?8 AND status = 'active'",
            )
            .bind(status_s)
            .bind(i64::from(task.executed_rounds))
            .bind(&last_s)
            .bind(&next_s)
            .bind(&task.last_error)
            .bind(i64::from(task.consecutive_failures))
            .bind(&updated_s)
            .bind(&task.id)
            .execute(pool)
            .await?
            .rows_affected(),
            DbBackend::Postgres(pool) => sqlx::query(
                "UPDATE loop_ban_tasks SET status = $1, executed_rounds = $2, last_run_at = $3, \
                 next_run_at = $4, last_error = $5, consecutive_failures = $6, updated_at = $7 \
                 WHERE id = $8 AND status = 'active'",
            )
            .bind(status_s)
            .bind(task.executed_rounds as i32)
            .bind(&last_s)
            .bind(&next_s)
            .bind(&task.last_error)
            .bind(task.consecutive_failures as i32)
            .bind(&updated_s)
            .bind(&task.id)
            .execute(pool)
            .await?
            .rows_affected(),
        };
        Ok(affected > 0)
    }

    pub async fn upsert_confirm_card(&self, card: &ActionConfirmCard) -> Result<()> {
        let payload = serde_json::to_string(card)?;
        let expires_s = card.expires_at.to_rfc3339();
        let updated_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO confirm_cards (token, status, payload_json, expires_at, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5) \
                     ON CONFLICT(token) DO UPDATE SET \
                     status = excluded.status, payload_json = excluded.payload_json, \
                     expires_at = excluded.expires_at, updated_at = excluded.updated_at",
                )
                .bind(&card.token)
                .bind(&card.status)
                .bind(&payload)
                .bind(&expires_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO confirm_cards (token, status, payload_json, expires_at, updated_at) \
                     VALUES ($1, $2, $3, $4, $5) \
                     ON CONFLICT(token) DO UPDATE SET \
                     status = EXCLUDED.status, payload_json = EXCLUDED.payload_json, \
                     expires_at = EXCLUDED.expires_at, updated_at = EXCLUDED.updated_at",
                )
                .bind(&card.token)
                .bind(&card.status)
                .bind(&payload)
                .bind(&expires_s)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_confirm_cards(&self, limit: usize) -> Result<Vec<ActionConfirmCard>> {
        let lim = limit.clamp(1, 500) as i64;
        let payloads: Vec<String> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "SELECT payload_json FROM confirm_cards ORDER BY updated_at DESC LIMIT ?1",
            )
            .bind(lim)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| r.get("payload_json"))
            .collect(),
            DbBackend::Postgres(pool) => sqlx::query(
                "SELECT payload_json FROM confirm_cards ORDER BY updated_at DESC LIMIT $1",
            )
            .bind(lim)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| r.get("payload_json"))
            .collect(),
        };
        let mut out = Vec::with_capacity(payloads.len());
        for raw in payloads {
            if let Ok(card) = serde_json::from_str::<ActionConfirmCard>(&raw) {
                out.push(card);
            }
        }
        Ok(out)
    }

    pub async fn get_provider_catalog(&self) -> Result<Option<ProviderCatalog>> {
        let Some(val) = self.get_system_setting("provider_catalog").await? else {
            return Ok(None);
        };
        Ok(serde_json::from_value::<ProviderCatalog>(val).ok())
    }

    pub async fn save_provider_catalog(&self, catalog: &ProviderCatalog) -> Result<()> {
        let val = serde_json::to_value(catalog)?;
        self.set_system_setting("provider_catalog", &val).await
    }

    pub async fn get_system_setting(&self, key: &str) -> Result<Option<Value>> {
        let raw: Option<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("SELECT value_json FROM app_settings WHERE key = ?1")
                    .bind(key)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.get("value_json"))
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("SELECT value_json FROM app_settings WHERE key = $1")
                    .bind(key)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.get("value_json"))
            }
        };
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub async fn set_system_setting(&self, key: &str, value: &Value) -> Result<()> {
        let raw = serde_json::to_string(value)?;
        let updated_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO app_settings (key, value_json, updated_at) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                )
                .bind(key)
                .bind(&raw)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO app_settings (key, value_json, updated_at) VALUES ($1, $2, $3) \
                     ON CONFLICT(key) DO UPDATE SET value_json = EXCLUDED.value_json, updated_at = EXCLUDED.updated_at",
                )
                .bind(key)
                .bind(&raw)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    /// 原子轮换加密主密钥：将账号、模型供应商与通知渠道密文重加密到新密钥（CR-07）
    pub async fn rekey_secrets(&self, new_master_key: &str) -> Result<usize> {
        let new_cipher = SecretCipher::from_master_key(new_master_key);
        let mut rotated = 0usize;
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                let acc_rows = sqlx::query("SELECT id, bduss_enc, stoken_enc FROM accounts")
                    .fetch_all(&mut *tx)
                    .await?;
                for r in acc_rows {
                    let id: String = r.get("id");
                    let bduss_enc: String = r.get("bduss_enc");
                    let stoken_enc: Option<String> = r.try_get("stoken_enc").ok().flatten();
                    let new_bduss = new_cipher.reencrypt(&self.cipher, &bduss_enc)?;
                    let new_stoken = match stoken_enc.as_deref() {
                        Some(s) if !s.is_empty() => Some(new_cipher.reencrypt(&self.cipher, s)?),
                        _ => None,
                    };
                    sqlx::query("UPDATE accounts SET bduss_enc = ?1, stoken_enc = ?2 WHERE id = ?3")
                        .bind(&new_bduss)
                        .bind(&new_stoken)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await?;
                    rotated += 1;
                }
                let prov_rows = sqlx::query(
                    "SELECT id, api_key_enc FROM model_providers WHERE api_key_enc IS NOT NULL AND api_key_enc != ''",
                )
                .fetch_all(&mut *tx)
                .await?;
                for r in prov_rows {
                    let id: String = r.get("id");
                    let enc: String = r.get("api_key_enc");
                    let new_enc = new_cipher.reencrypt(&self.cipher, &enc)?;
                    sqlx::query("UPDATE model_providers SET api_key_enc = ?1 WHERE id = ?2")
                        .bind(&new_enc)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await?;
                    rotated += 1;
                }
                let ch_rows = sqlx::query(
                    "SELECT id, secrets_enc FROM notification_channels WHERE secrets_enc IS NOT NULL AND secrets_enc != ''",
                )
                .fetch_all(&mut *tx)
                .await?;
                for r in ch_rows {
                    let id: String = r.get("id");
                    let enc: String = r.get("secrets_enc");
                    let new_enc = new_cipher.reencrypt(&self.cipher, &enc)?;
                    sqlx::query("UPDATE notification_channels SET secrets_enc = ?1 WHERE id = ?2")
                        .bind(&new_enc)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await?;
                    rotated += 1;
                }
                tx.commit().await?;
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                let acc_rows = sqlx::query("SELECT id, bduss_enc, stoken_enc FROM accounts")
                    .fetch_all(&mut *tx)
                    .await?;
                for r in acc_rows {
                    let id: String = r.get("id");
                    let bduss_enc: String = r.get("bduss_enc");
                    let stoken_enc: Option<String> = r.try_get("stoken_enc").ok().flatten();
                    let new_bduss = new_cipher.reencrypt(&self.cipher, &bduss_enc)?;
                    let new_stoken = match stoken_enc.as_deref() {
                        Some(s) if !s.is_empty() => Some(new_cipher.reencrypt(&self.cipher, s)?),
                        _ => None,
                    };
                    sqlx::query("UPDATE accounts SET bduss_enc = $1, stoken_enc = $2 WHERE id = $3")
                        .bind(&new_bduss)
                        .bind(&new_stoken)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await?;
                    rotated += 1;
                }
                let prov_rows = sqlx::query(
                    "SELECT id, api_key_enc FROM model_providers WHERE api_key_enc IS NOT NULL AND api_key_enc != ''",
                )
                .fetch_all(&mut *tx)
                .await?;
                for r in prov_rows {
                    let id: String = r.get("id");
                    let enc: String = r.get("api_key_enc");
                    let new_enc = new_cipher.reencrypt(&self.cipher, &enc)?;
                    sqlx::query("UPDATE model_providers SET api_key_enc = $1 WHERE id = $2")
                        .bind(&new_enc)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await?;
                    rotated += 1;
                }
                let ch_rows = sqlx::query(
                    "SELECT id, secrets_enc FROM notification_channels WHERE secrets_enc IS NOT NULL AND secrets_enc != ''",
                )
                .fetch_all(&mut *tx)
                .await?;
                for r in ch_rows {
                    let id: String = r.get("id");
                    let enc: String = r.get("secrets_enc");
                    let new_enc = new_cipher.reencrypt(&self.cipher, &enc)?;
                    sqlx::query("UPDATE notification_channels SET secrets_enc = $1 WHERE id = $2")
                        .bind(&new_enc)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await?;
                    rotated += 1;
                }
                tx.commit().await?;
            }
        }
        Ok(rotated)
    }

    /// D1-01: 启动时若发现仍使用历史默认密钥加密的记录，则自动重加密至当前 `self.cipher`
    pub async fn migrate_legacy_default_key(&self, legacy_master_key: &str) -> Result<usize> {
        let legacy_cipher = SecretCipher::from_master_key(legacy_master_key);
        let try_migrate = |enc: &str| -> Option<String> {
            if self.cipher.decrypt(enc).is_ok() {
                return None;
            }
            self.cipher.reencrypt(&legacy_cipher, enc).ok()
        };
        let mut rotated = 0usize;
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                for r in sqlx::query("SELECT id, bduss_enc, stoken_enc FROM accounts")
                    .fetch_all(&mut *tx)
                    .await?
                {
                    let id: String = r.get("id");
                    let bduss_enc: String = r.get("bduss_enc");
                    let stoken_enc: Option<String> = r.try_get("stoken_enc").ok().flatten();
                    let new_bduss = try_migrate(&bduss_enc);
                    let new_stoken = stoken_enc.as_deref().filter(|s| !s.is_empty()).and_then(try_migrate);
                    if new_bduss.is_some() || new_stoken.is_some() {
                        sqlx::query("UPDATE accounts SET bduss_enc = ?1, stoken_enc = ?2 WHERE id = ?3")
                            .bind(new_bduss.as_deref().unwrap_or(&bduss_enc))
                            .bind(new_stoken.as_deref().or(stoken_enc.as_deref()))
                            .bind(&id)
                            .execute(&mut *tx)
                            .await?;
                        rotated += 1;
                    }
                }
                for r in sqlx::query(
                    "SELECT id, api_key_enc FROM model_providers WHERE api_key_enc IS NOT NULL AND api_key_enc != ''",
                )
                .fetch_all(&mut *tx)
                .await?
                {
                    let id: String = r.get("id");
                    let enc: String = r.get("api_key_enc");
                    if let Some(new_enc) = try_migrate(&enc) {
                        sqlx::query("UPDATE model_providers SET api_key_enc = ?1 WHERE id = ?2")
                            .bind(&new_enc)
                            .bind(&id)
                            .execute(&mut *tx)
                            .await?;
                        rotated += 1;
                    }
                }
                for r in sqlx::query(
                    "SELECT id, secrets_enc FROM notification_channels WHERE secrets_enc IS NOT NULL AND secrets_enc != ''",
                )
                .fetch_all(&mut *tx)
                .await?
                {
                    let id: String = r.get("id");
                    let enc: String = r.get("secrets_enc");
                    if let Some(new_enc) = try_migrate(&enc) {
                        sqlx::query("UPDATE notification_channels SET secrets_enc = ?1 WHERE id = ?2")
                            .bind(&new_enc)
                            .bind(&id)
                            .execute(&mut *tx)
                            .await?;
                        rotated += 1;
                    }
                }
                tx.commit().await?;
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                for r in sqlx::query("SELECT id, bduss_enc, stoken_enc FROM accounts")
                    .fetch_all(&mut *tx)
                    .await?
                {
                    let id: String = r.get("id");
                    let bduss_enc: String = r.get("bduss_enc");
                    let stoken_enc: Option<String> = r.try_get("stoken_enc").ok().flatten();
                    let new_bduss = try_migrate(&bduss_enc);
                    let new_stoken = stoken_enc.as_deref().filter(|s| !s.is_empty()).and_then(try_migrate);
                    if new_bduss.is_some() || new_stoken.is_some() {
                        sqlx::query("UPDATE accounts SET bduss_enc = $1, stoken_enc = $2 WHERE id = $3")
                            .bind(new_bduss.as_deref().unwrap_or(&bduss_enc))
                            .bind(new_stoken.as_deref().or(stoken_enc.as_deref()))
                            .bind(&id)
                            .execute(&mut *tx)
                            .await?;
                        rotated += 1;
                    }
                }
                for r in sqlx::query(
                    "SELECT id, api_key_enc FROM model_providers WHERE api_key_enc IS NOT NULL AND api_key_enc != ''",
                )
                .fetch_all(&mut *tx)
                .await?
                {
                    let id: String = r.get("id");
                    let enc: String = r.get("api_key_enc");
                    if let Some(new_enc) = try_migrate(&enc) {
                        sqlx::query("UPDATE model_providers SET api_key_enc = $1 WHERE id = $2")
                            .bind(&new_enc)
                            .bind(&id)
                            .execute(&mut *tx)
                            .await?;
                        rotated += 1;
                    }
                }
                for r in sqlx::query(
                    "SELECT id, secrets_enc FROM notification_channels WHERE secrets_enc IS NOT NULL AND secrets_enc != ''",
                )
                .fetch_all(&mut *tx)
                .await?
                {
                    let id: String = r.get("id");
                    let enc: String = r.get("secrets_enc");
                    if let Some(new_enc) = try_migrate(&enc) {
                        sqlx::query("UPDATE notification_channels SET secrets_enc = $1 WHERE id = $2")
                            .bind(&new_enc)
                            .bind(&id)
                            .execute(&mut *tx)
                            .await?;
                        rotated += 1;
                    }
                }
                tx.commit().await?;
            }
        }
        Ok(rotated)
    }


}
