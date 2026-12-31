use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 7. rule_presets
    // -------------------------------------------------------------------------

    pub async fn list_rule_presets(&self) -> Result<Vec<RulePreset>> {
        let payloads = self.fetch_payloads("rule_presets", "updated_at DESC").await?;
        Ok(payloads
            .into_iter()
            .filter_map(|p| serde_json::from_str(&p).ok())
            .collect())
    }

    pub async fn get_rule_preset(&self, id: &str) -> Result<Option<RulePreset>> {
        Ok(self.list_rule_presets().await?.into_iter().find(|p| p.id == id))
    }

    pub async fn import_rules_atomic(
        &self,
        presets: &[RulePreset],
        lore: &[LoreEntry],
        cleaners: &[TextCleaner],
    ) -> Result<(usize, usize, usize)> {
        let now_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                for preset in presets {
                    let payload = serde_json::to_string(preset)?;
                    let scope_s = scope_to_str(preset.scope);
                    let updated_s = preset.updated_at.to_rfc3339();
                    sqlx::query(
                        "INSERT INTO rule_presets (id, scope, enabled, payload_json, updated_at) \
                         VALUES (?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET \
                         scope=excluded.scope, enabled=excluded.enabled, payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                    )
                    .bind(&preset.id)
                    .bind(scope_s)
                    .bind(i64::from(preset.enabled))
                    .bind(&payload)
                    .bind(&updated_s)
                    .execute(&mut *tx)
                    .await?;
                }
                for entry in lore {
                    let payload = serde_json::to_string(entry)?;
                    let updated_s = entry.updated_at.to_rfc3339();
                    sqlx::query(
                        "INSERT INTO lore_entries (id, category, enabled, shared_with_assistant, payload_json, updated_at) \
                         VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET \
                         category=excluded.category, enabled=excluded.enabled, \
                         shared_with_assistant=excluded.shared_with_assistant, \
                         payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                    )
                    .bind(&entry.id)
                    .bind(&entry.category)
                    .bind(i64::from(entry.enabled))
                    .bind(i64::from(entry.shared_with_assistant))
                    .bind(&payload)
                    .bind(&updated_s)
                    .execute(&mut *tx)
                    .await?;
                }
                for cleaner in cleaners {
                    let payload = serde_json::to_string(cleaner)?;
                    let stage_s = stage_to_str(cleaner.stage);
                    sqlx::query(
                        "INSERT INTO text_cleaners (id, stage, enabled, sort_order, payload_json, updated_at) \
                         VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET \
                         stage=excluded.stage, enabled=excluded.enabled, sort_order=excluded.sort_order, \
                         payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                    )
                    .bind(&cleaner.id)
                    .bind(stage_s)
                    .bind(i64::from(cleaner.enabled))
                    .bind(i64::from(cleaner.order))
                    .bind(&payload)
                    .bind(&now_s)
                    .execute(&mut *tx)
                    .await?;
                }
                tx.commit().await?;
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                for preset in presets {
                    let payload = serde_json::to_string(preset)?;
                    let scope_s = scope_to_str(preset.scope);
                    let updated_s = preset.updated_at.to_rfc3339();
                    sqlx::query(
                        "INSERT INTO rule_presets (id, scope, enabled, payload_json, updated_at) \
                         VALUES ($1,$2,$3,$4,$5) ON CONFLICT(id) DO UPDATE SET \
                         scope=EXCLUDED.scope, enabled=EXCLUDED.enabled, payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                    )
                    .bind(&preset.id)
                    .bind(scope_s)
                    .bind(i64::from(preset.enabled))
                    .bind(&payload)
                    .bind(&updated_s)
                    .execute(&mut *tx)
                    .await?;
                }
                for entry in lore {
                    let payload = serde_json::to_string(entry)?;
                    let updated_s = entry.updated_at.to_rfc3339();
                    sqlx::query(
                        "INSERT INTO lore_entries (id, category, enabled, shared_with_assistant, payload_json, updated_at) \
                         VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO UPDATE SET \
                         category=EXCLUDED.category, enabled=EXCLUDED.enabled, \
                         shared_with_assistant=EXCLUDED.shared_with_assistant, \
                         payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                    )
                    .bind(&entry.id)
                    .bind(&entry.category)
                    .bind(i64::from(entry.enabled))
                    .bind(i64::from(entry.shared_with_assistant))
                    .bind(&payload)
                    .bind(&updated_s)
                    .execute(&mut *tx)
                    .await?;
                }
                for cleaner in cleaners {
                    let payload = serde_json::to_string(cleaner)?;
                    let stage_s = stage_to_str(cleaner.stage);
                    sqlx::query(
                        "INSERT INTO text_cleaners (id, stage, enabled, sort_order, payload_json, updated_at) \
                         VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO UPDATE SET \
                         stage=EXCLUDED.stage, enabled=EXCLUDED.enabled, sort_order=EXCLUDED.sort_order, \
                         payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                    )
                    .bind(&cleaner.id)
                    .bind(stage_s)
                    .bind(i64::from(cleaner.enabled))
                    .bind(i64::from(cleaner.order))
                    .bind(&payload)
                    .bind(&now_s)
                    .execute(&mut *tx)
                    .await?;
                }
                tx.commit().await?;
            }
        }
        Ok((presets.len(), lore.len(), cleaners.len()))
    }

    pub async fn upsert_rule_preset(&self, preset: &RulePreset) -> Result<()> {
        let payload = serde_json::to_string(preset)?;
        let scope_s = scope_to_str(preset.scope);
        let updated_s = preset.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO rule_presets (id, scope, enabled, payload_json, updated_at) \
                     VALUES (?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET \
                     scope=excluded.scope, enabled=excluded.enabled, payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                )
                .bind(&preset.id)
                .bind(scope_s)
                .bind(i64::from(preset.enabled))
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO rule_presets (id, scope, enabled, payload_json, updated_at) \
                     VALUES ($1,$2,$3,$4,$5) ON CONFLICT(id) DO UPDATE SET \
                     scope=EXCLUDED.scope, enabled=EXCLUDED.enabled, payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                )
                .bind(&preset.id)
                .bind(scope_s)
                .bind(preset.enabled)
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        self.touch_browse_settings();
        Ok(())
    }

    pub async fn delete_rule_preset(&self, id: &str) -> Result<bool> {
        let deleted = self.delete_by_id("rule_presets", id).await?;
        self.touch_browse_settings();
        Ok(deleted)
    }

    // -------------------------------------------------------------------------
    // 8. lore_entries
    // -------------------------------------------------------------------------

    pub async fn list_lore_entries(&self) -> Result<Vec<LoreEntry>> {
        let payloads = self.fetch_payloads("lore_entries", "updated_at DESC").await?;
        let mut entries: Vec<LoreEntry> = payloads
            .into_iter()
            .filter_map(|p| serde_json::from_str(&p).ok())
            .collect();
        entries.sort_by_key(|a| std::cmp::Reverse(a.priority));
        Ok(entries)
    }

    pub async fn upsert_lore_entry(&self, entry: &LoreEntry) -> Result<()> {
        let payload = serde_json::to_string(entry)?;
        let updated_s = entry.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO lore_entries (id, category, enabled, shared_with_assistant, payload_json, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET \
                     category=excluded.category, enabled=excluded.enabled, \
                     shared_with_assistant=excluded.shared_with_assistant, \
                     payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                )
                .bind(&entry.id)
                .bind(&entry.category)
                .bind(i64::from(entry.enabled))
                .bind(i64::from(entry.shared_with_assistant))
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO lore_entries (id, category, enabled, shared_with_assistant, payload_json, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO UPDATE SET \
                     category=EXCLUDED.category, enabled=EXCLUDED.enabled, \
                     shared_with_assistant=EXCLUDED.shared_with_assistant, \
                     payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                )
                .bind(&entry.id)
                .bind(&entry.category)
                .bind(entry.enabled)
                .bind(entry.shared_with_assistant)
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn delete_lore_entry(&self, id: &str) -> Result<bool> {
        self.delete_by_id("lore_entries", id).await
    }

    // -------------------------------------------------------------------------
    // 9. text_cleaners
    // -------------------------------------------------------------------------

    pub async fn list_text_cleaners(&self) -> Result<Vec<TextCleaner>> {
        let payloads = self.fetch_payloads("text_cleaners", "sort_order ASC").await?;
        let mut items: Vec<TextCleaner> = payloads
            .into_iter()
            .filter_map(|p| serde_json::from_str(&p).ok())
            .collect();
        items.sort_by_key(|c| c.order);
        Ok(items)
    }

    pub async fn upsert_text_cleaner(&self, cleaner: &TextCleaner) -> Result<()> {
        let payload = serde_json::to_string(cleaner)?;
        let stage_s = stage_to_str(cleaner.stage);
        let updated_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO text_cleaners (id, stage, enabled, sort_order, payload_json, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET \
                     stage=excluded.stage, enabled=excluded.enabled, sort_order=excluded.sort_order, \
                     payload_json=excluded.payload_json, updated_at=excluded.updated_at",
                )
                .bind(&cleaner.id)
                .bind(stage_s)
                .bind(i64::from(cleaner.enabled))
                .bind(i64::from(cleaner.order))
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO text_cleaners (id, stage, enabled, sort_order, payload_json, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO UPDATE SET \
                     stage=EXCLUDED.stage, enabled=EXCLUDED.enabled, sort_order=EXCLUDED.sort_order, \
                     payload_json=EXCLUDED.payload_json, updated_at=EXCLUDED.updated_at",
                )
                .bind(&cleaner.id)
                .bind(stage_s)
                .bind(cleaner.enabled)
                .bind(cleaner.order)
                .bind(&payload)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        self.touch_browse_settings();
        Ok(())
    }

    pub async fn delete_text_cleaner(&self, id: &str) -> Result<bool> {
        let deleted = self.delete_by_id("text_cleaners", id).await?;
        self.touch_browse_settings();
        Ok(deleted)
    }


}
