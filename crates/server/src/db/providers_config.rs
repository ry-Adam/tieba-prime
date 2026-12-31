use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 11. model_providers
    // -------------------------------------------------------------------------

    pub async fn list_model_providers(&self) -> Result<Vec<ModelProvider>> {
        let resolved = self.list_resolved_providers().await?;
        Ok(resolved
            .into_iter()
            .map(|r| sanitize_provider_for_api(r.provider))
            .collect())
    }

    pub async fn list_resolved_providers(&self) -> Result<Vec<ResolvedProvider>> {
        let rows: Vec<(String, Option<String>, String)> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "SELECT thinking_effort, api_key_enc, payload_json FROM model_providers ORDER BY updated_at DESC",
                )
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| {
                    (
                        r.get("thinking_effort"),
                        r.get("api_key_enc"),
                        r.get("payload_json"),
                    )
                })
                .collect()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "SELECT thinking_effort, api_key_enc, payload_json FROM model_providers ORDER BY updated_at DESC",
                )
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| {
                    (
                        r.get("thinking_effort"),
                        r.get("api_key_enc"),
                        r.get("payload_json"),
                    )
                })
                .collect()
            }
        };
        let mut out = Vec::with_capacity(rows.len());
        for (thinking_col, enc, payload) in rows {
            if let Ok(mut provider) = serde_json::from_str::<ModelProvider>(&payload) {
                let has_in_json = serde_json::from_str::<Value>(&payload)
                    .ok()
                    .and_then(|v| v.get("thinking_effort").cloned())
                    .is_some();
                if !has_in_json {
                    provider.thinking_effort = str_to_thinking_effort(&thinking_col);
                }
                let (secret_key, secret_headers) =
                    decode_provider_secrets(&self.cipher, enc.as_deref()).unwrap_or((None, Vec::new()));
                provider.has_api_key = secret_key.as_deref().is_some_and(|s| !s.is_empty());
                let merged_headers =
                    crate::crypto::merge_sensitive_headers(&provider.extra_headers, &secret_headers);
                let (public_headers, _) = crate::crypto::split_sensitive_headers(&merged_headers);
                provider.extra_headers = public_headers;
                let mut resolved = ResolvedProvider::new(provider, secret_key);
                resolved.provider.extra_headers = merged_headers;
                out.push(resolved);
            }
        }
        Ok(out)
    }

    pub async fn get_resolved_provider(&self, id: &str) -> Result<Option<ResolvedProvider>> {
        Ok(self
            .list_resolved_providers()
            .await?
            .into_iter()
            .find(|p| p.provider.id == id))
    }

    pub async fn upsert_model_provider(
        &self,
        provider: &ModelProvider,
        api_key: Option<&str>,
    ) -> Result<()> {
        let mut stored = provider.clone();
        let existing_row: Option<(Option<String>, String)> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "SELECT api_key_enc, payload_json FROM model_providers WHERE id = ?1",
            )
            .bind(&provider.id)
            .fetch_optional(pool)
            .await?
            .map(|r| {
                (
                    r.get::<Option<String>, _>("api_key_enc"),
                    r.get::<String, _>("payload_json"),
                )
            }),
            DbBackend::Postgres(pool) => sqlx::query(
                "SELECT api_key_enc, payload_json FROM model_providers WHERE id = $1",
            )
            .bind(&provider.id)
            .fetch_optional(pool)
            .await?
            .map(|r| {
                (
                    r.get::<Option<String>, _>("api_key_enc"),
                    r.get::<String, _>("payload_json"),
                )
            }),
        };
        let (existing_enc, existing_base_url) = match existing_row {
            Some((enc, payload_raw)) => {
                let old_url = serde_json::from_str::<ModelProvider>(&payload_raw)
                    .ok()
                    .map(|p| p.base_url);
                (enc, old_url)
            }
            None => (None, None),
        };
        let base_url_changed = existing_base_url.as_deref().is_some_and(|old_url| {
            let norm = |s: &str| s.trim().trim_end_matches('/').to_ascii_lowercase();
            norm(old_url) != norm(&provider.base_url)
        });
        let (existing_key, existing_secret_headers) = if base_url_changed {
            // D1-08: 切换提供商 base_url 时清空已存凭据，除非本次请求同时传入新凭据
            (None, Vec::new())
        } else {
            decode_provider_secrets(&self.cipher, existing_enc.as_deref())
                .unwrap_or((None, Vec::new()))
        };

        let final_key: Option<String> = match api_key {
            Some(k) if !k.is_empty() => Some(k.to_string()),
            Some(_) => None,
            None => existing_key,
        };
        let (public_headers, new_secret_headers) =
            crate::crypto::split_sensitive_headers(&provider.extra_headers);
        let mut final_secret_headers = Vec::new();
        for (k, _) in &public_headers {
            if !crate::crypto::is_sensitive_header_name(k) {
                continue;
            }
            if let Some(found) = new_secret_headers
                .iter()
                .find(|(sk, _)| sk.eq_ignore_ascii_case(k))
            {
                final_secret_headers.push(found.clone());
            } else if let Some(found) = existing_secret_headers
                .iter()
                .find(|(sk, _)| sk.eq_ignore_ascii_case(k))
            {
                final_secret_headers.push(found.clone());
            }
        }
        stored.extra_headers = public_headers;

        let api_key_enc =
            encode_provider_secrets(&self.cipher, final_key.as_deref(), &final_secret_headers)?;
        stored.has_api_key = final_key.as_deref().is_some_and(|s| !s.is_empty());

        let payload = serde_json::to_string(&stored)?;
        let proto_s = protocol_to_str(stored.protocol);
        let thinking_s = thinking_effort_to_str(stored.thinking_effort);
        let updated_s = stored.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO model_providers (id, name, protocol, thinking_effort, enabled, api_key_enc, payload_json, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET \
                     name=excluded.name, protocol=excluded.protocol, thinking_effort=excluded.thinking_effort, \
                     enabled=excluded.enabled, api_key_enc=excluded.api_key_enc, payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                )
                .bind(&stored.id)
                .bind(&stored.name)
                .bind(proto_s)
                .bind(thinking_s)
                .bind(i64::from(stored.enabled))
                .bind(&api_key_enc)
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO model_providers (id, name, protocol, thinking_effort, enabled, api_key_enc, payload_json, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(id) DO UPDATE SET \
                     name=EXCLUDED.name, protocol=EXCLUDED.protocol, thinking_effort=EXCLUDED.thinking_effort, \
                     enabled=EXCLUDED.enabled, api_key_enc=EXCLUDED.api_key_enc, payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                )
                .bind(&stored.id)
                .bind(&stored.name)
                .bind(proto_s)
                .bind(thinking_s)
                .bind(stored.enabled)
                .bind(&api_key_enc)
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn delete_model_provider(&self, id: &str) -> Result<bool> {
        self.delete_by_id("model_providers", id).await
    }

    // -------------------------------------------------------------------------
    // 12. assistant_config
    // -------------------------------------------------------------------------

    pub async fn get_assistant_config(&self) -> Result<AssistantConfig> {
        let payload: Option<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("SELECT payload_json FROM assistant_config WHERE id = 'default'")
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.get("payload_json"))
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("SELECT payload_json FROM assistant_config WHERE id = 'default'")
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.get("payload_json"))
            }
        };
        match payload {
            Some(raw) => serde_json::from_str::<AssistantConfig>(&raw)
                .context("助手配置数据已损坏，已拒绝回退默认配置以防只读锁意外解除"),
            None => Ok(AssistantConfig::default()),
        }
    }

    pub async fn save_assistant_config(&self, cfg: &AssistantConfig) -> Result<()> {
        let payload = serde_json::to_string(cfg)?;
        let updated_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO assistant_config (id, payload_json, updated_at) VALUES ('default', ?1, ?2) \
                     ON CONFLICT(id) DO UPDATE SET payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                )
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO assistant_config (id, payload_json, updated_at) VALUES ('default', $1, $2) \
                     ON CONFLICT(id) DO UPDATE SET payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                )
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }


}
