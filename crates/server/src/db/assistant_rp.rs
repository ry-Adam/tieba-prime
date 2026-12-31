//! 统一 SillyTavern 兼容 RP 数据表持久化（角色卡、用户人设、预设、世界书包元信息、会话 RP 状态与消息编辑/Swipe/删除）

use super::*;

impl Store {
    async fn list_rp_json_table(&self, table: &str) -> Result<Vec<String>> {
        let rows: Vec<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let sql = format!("SELECT json FROM {table} ORDER BY updated_at DESC");
                sqlx::query(&sql)
                    .fetch_all(pool)
                    .await?
                    .into_iter()
                    .map(|r| r.get("json"))
                    .collect()
            }
            DbBackend::Postgres(pool) => {
                let sql = format!("SELECT json FROM {table} ORDER BY updated_at DESC");
                sqlx::query(&sql)
                    .fetch_all(pool)
                    .await?
                    .into_iter()
                    .map(|r| r.get("json"))
                    .collect()
            }
        };
        Ok(rows)
    }

    async fn get_rp_json_row(&self, table: &str, key_col: &str, key: &str) -> Result<Option<String>> {
        let val = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let sql = format!("SELECT json FROM {table} WHERE {key_col} = ?1");
                sqlx::query(&sql)
                    .bind(key)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.get("json"))
            }
            DbBackend::Postgres(pool) => {
                let sql = format!("SELECT json FROM {table} WHERE {key_col} = $1");
                sqlx::query(&sql)
                    .bind(key)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.get("json"))
            }
        };
        Ok(val)
    }

    async fn upsert_rp_json_row(
        &self,
        table: &str,
        key_col: &str,
        key: &str,
        json_str: &str,
        updated_at: i64,
    ) -> Result<()> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let sql = format!(
                    "INSERT INTO {table} ({key_col}, json, updated_at) VALUES (?1, ?2, ?3) \
                     ON CONFLICT({key_col}) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at"
                );
                sqlx::query(&sql)
                    .bind(key)
                    .bind(json_str)
                    .bind(updated_at)
                    .execute(pool)
                    .await?;
            }
            DbBackend::Postgres(pool) => {
                let sql = format!(
                    "INSERT INTO {table} ({key_col}, json, updated_at) VALUES ($1, $2, $3) \
                     ON CONFLICT({key_col}) DO UPDATE SET json = EXCLUDED.json, updated_at = EXCLUDED.updated_at"
                );
                sqlx::query(&sql)
                    .bind(key)
                    .bind(json_str)
                    .bind(updated_at)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    async fn delete_rp_json_row(&self, table: &str, key_col: &str, key: &str) -> Result<bool> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let sql = format!("DELETE FROM {table} WHERE {key_col} = ?1");
                sqlx::query(&sql)
                    .bind(key)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                let sql = format!("DELETE FROM {table} WHERE {key_col} = $1");
                sqlx::query(&sql)
                    .bind(key)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected > 0)
    }

    // -------------------------------------------------------------------------
    // rp_characters
    // -------------------------------------------------------------------------

    pub async fn list_rp_characters(&self) -> Result<Vec<RpCharacterCard>> {
        let raw = self.list_rp_json_table("rp_characters").await?;
        Ok(raw
            .into_iter()
            .filter_map(|j| serde_json::from_str(&j).ok())
            .collect())
    }

    pub async fn get_rp_character(&self, id: &str) -> Result<Option<RpCharacterCard>> {
        let Some(raw) = self.get_rp_json_row("rp_characters", "id", id).await? else {
            return Ok(None);
        };
        Ok(serde_json::from_str(&raw).ok())
    }

    pub async fn upsert_rp_character(&self, card: &RpCharacterCard) -> Result<()> {
        let json_str = serde_json::to_string(card)?;
        self.upsert_rp_json_row("rp_characters", "id", &card.id, &json_str, card.updated_at)
            .await
    }

    pub async fn delete_rp_character(&self, id: &str) -> Result<bool> {
        self.delete_rp_json_row("rp_characters", "id", id).await
    }

    // -------------------------------------------------------------------------
    // rp_personas
    // -------------------------------------------------------------------------

    pub async fn list_rp_personas(&self) -> Result<Vec<RpUserPersona>> {
        let raw = self.list_rp_json_table("rp_personas").await?;
        Ok(raw
            .into_iter()
            .filter_map(|j| serde_json::from_str(&j).ok())
            .collect())
    }

    pub async fn get_rp_persona(&self, id: &str) -> Result<Option<RpUserPersona>> {
        let Some(raw) = self.get_rp_json_row("rp_personas", "id", id).await? else {
            return Ok(None);
        };
        Ok(serde_json::from_str(&raw).ok())
    }

    pub async fn upsert_rp_persona(&self, persona: &RpUserPersona) -> Result<()> {
        let json_str = serde_json::to_string(persona)?;
        self.upsert_rp_json_row("rp_personas", "id", &persona.id, &json_str, persona.updated_at)
            .await
    }

    pub async fn delete_rp_persona(&self, id: &str) -> Result<bool> {
        self.delete_rp_json_row("rp_personas", "id", id).await
    }

    // -------------------------------------------------------------------------
    // rp_presets
    // -------------------------------------------------------------------------

    pub async fn list_rp_presets(&self) -> Result<Vec<RpPreset>> {
        let raw = self.list_rp_json_table("rp_presets").await?;
        Ok(raw
            .into_iter()
            .filter_map(|j| serde_json::from_str(&j).ok())
            .collect())
    }

    pub async fn get_rp_preset(&self, id: &str) -> Result<Option<RpPreset>> {
        let Some(raw) = self.get_rp_json_row("rp_presets", "id", id).await? else {
            return Ok(None);
        };
        Ok(serde_json::from_str(&raw).ok())
    }

    pub async fn upsert_rp_preset(&self, preset: &RpPreset) -> Result<()> {
        let json_str = serde_json::to_string(preset)?;
        self.upsert_rp_json_row("rp_presets", "id", &preset.id, &json_str, preset.updated_at)
            .await
    }

    pub async fn delete_rp_preset(&self, id: &str) -> Result<bool> {
        self.delete_rp_json_row("rp_presets", "id", id).await
    }

    // -------------------------------------------------------------------------
    // rp_lore_packs
    // -------------------------------------------------------------------------

    pub async fn list_rp_lore_packs(&self) -> Result<Vec<RpLorePackMeta>> {
        let raw = self.list_rp_json_table("rp_lore_packs").await?;
        Ok(raw
            .into_iter()
            .filter_map(|j| serde_json::from_str(&j).ok())
            .collect())
    }

    pub async fn get_rp_lore_pack(&self, pack_id: &str) -> Result<Option<RpLorePackMeta>> {
        let Some(raw) = self.get_rp_json_row("rp_lore_packs", "pack_id", pack_id).await? else {
            return Ok(None);
        };
        Ok(serde_json::from_str(&raw).ok())
    }

    pub async fn upsert_rp_lore_pack(&self, meta: &RpLorePackMeta) -> Result<()> {
        let json_str = serde_json::to_string(meta)?;
        self.upsert_rp_json_row(
            "rp_lore_packs",
            "pack_id",
            &meta.pack_id,
            &json_str,
            meta.updated_at,
        )
        .await
    }

    pub async fn delete_rp_lore_pack(&self, pack_id: &str) -> Result<bool> {
        self.delete_rp_json_row("rp_lore_packs", "pack_id", pack_id)
            .await
    }

    /// 批量删除归属指定 `pack_id` 的统一 `LoreEntry` 词条，返回删除条数
    pub async fn delete_lore_entries_by_pack(&self, pack_id: &str) -> Result<usize> {
        let entries = self.list_lore_entries().await?;
        let mut deleted = 0usize;
        for entry in entries {
            if entry.pack_id.as_deref() == Some(pack_id) && self.delete_lore_entry(&entry.id).await?
            {
                deleted += 1;
            }
        }
        Ok(deleted)
    }

    // -------------------------------------------------------------------------
    // assistant_session_rp
    // -------------------------------------------------------------------------

    pub async fn get_assistant_session_rp(
        &self,
        session_id: &str,
    ) -> Result<AssistantSessionRpState> {
        let Some(raw) = self
            .get_rp_json_row("assistant_session_rp", "session_id", session_id)
            .await?
        else {
            return Ok(AssistantSessionRpState::default());
        };
        Ok(serde_json::from_str(&raw).unwrap_or_default())
    }

    pub async fn save_assistant_session_rp(
        &self,
        session_id: &str,
        state: &AssistantSessionRpState,
    ) -> Result<()> {
        let json_str = serde_json::to_string(state)?;
        let now_ts = Utc::now().timestamp();
        self.upsert_rp_json_row("assistant_session_rp", "session_id", session_id, &json_str, now_ts)
            .await
    }

    // -------------------------------------------------------------------------
    // assistant_messages edit / swipe / delete helpers
    // -------------------------------------------------------------------------

    pub async fn update_assistant_message(
        &self,
        msg: &AssistantChatMessage,
    ) -> Result<bool> {
        let payload = serde_json::to_string(msg)?;
        let steps_json = if msg.tool_steps.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&msg.tool_steps)?)
        };
        let swipes_json = if msg.swipes.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&msg.swipes)?)
        };
        let triggered_lore_json = if msg.triggered_lore.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&msg.triggered_lore)?)
        };
        let swipe_index = msg.swipe_index as i32;

        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "UPDATE assistant_messages SET payload_json = ?1, tool_steps_json = ?2, \
                     swipes_json = ?3, swipe_index = ?4, triggered_lore_json = ?5 \
                     WHERE session_id = ?6 AND id = ?7",
                )
                .bind(&payload)
                .bind(&steps_json)
                .bind(&swipes_json)
                .bind(swipe_index)
                .bind(&triggered_lore_json)
                .bind(&msg.session_id)
                .bind(&msg.id)
                .execute(pool)
                .await?
                .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "UPDATE assistant_messages SET payload_json = $1, tool_steps_json = $2, \
                     swipes_json = $3, swipe_index = $4, triggered_lore_json = $5 \
                     WHERE session_id = $6 AND id = $7",
                )
                .bind(&payload)
                .bind(&steps_json)
                .bind(&swipes_json)
                .bind(swipe_index)
                .bind(&triggered_lore_json)
                .bind(&msg.session_id)
                .bind(&msg.id)
                .execute(pool)
                .await?
                .rows_affected()
            }
        };
        Ok(affected > 0)
    }

    pub async fn delete_assistant_message_ids(
        &self,
        session_id: &str,
        message_ids: &[String],
    ) -> Result<usize> {
        let mut deleted = 0usize;
        for id in message_ids {
            let affected = match &self.backend {
                DbBackend::Sqlite(pool) => sqlx::query(
                    "DELETE FROM assistant_messages WHERE session_id = ?1 AND id = ?2",
                )
                .bind(session_id)
                .bind(id)
                .execute(pool)
                .await?
                .rows_affected(),
                DbBackend::Postgres(pool) => sqlx::query(
                    "DELETE FROM assistant_messages WHERE session_id = $1 AND id = $2",
                )
                .bind(session_id)
                .bind(id)
                .execute(pool)
                .await?
                .rows_affected(),
            };
            deleted += affected as usize;
        }
        Ok(deleted)
    }
}
