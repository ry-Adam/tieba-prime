use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 13. assistant_messages, sessions, memories & user profiles
    // -------------------------------------------------------------------------

    pub async fn list_assistant_messages(
        &self,
        session_id: &str,
    ) -> Result<Vec<AssistantChatMessage>> {
        let rows: Vec<(String, Option<String>)> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "SELECT payload_json, tool_steps_json FROM assistant_messages WHERE session_id = ?1 ORDER BY created_at ASC",
            )
            .bind(session_id)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| (r.get("payload_json"), r.try_get("tool_steps_json").ok().flatten()))
            .collect(),
            DbBackend::Postgres(pool) => sqlx::query(
                "SELECT payload_json, tool_steps_json FROM assistant_messages WHERE session_id = $1 ORDER BY created_at ASC",
            )
            .bind(session_id)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| (r.get("payload_json"), r.try_get("tool_steps_json").ok().flatten()))
            .collect(),
        };
        Ok(rows
            .into_iter()
            .filter_map(|(payload, steps_json)| {
                let mut msg: AssistantChatMessage = serde_json::from_str(&payload).ok()?;
                if msg.tool_steps.is_empty()
                    && let Some(raw) = steps_json.filter(|s| !s.trim().is_empty())
                    && let Ok(steps) = serde_json::from_str::<Vec<AssistantToolStep>>(&raw)
                {
                    msg.tool_steps = steps;
                }
                Some(msg)
            })
            .collect())
    }

    pub async fn append_assistant_message(&self, msg: &AssistantChatMessage) -> Result<()> {
        self.append_assistant_message_for_account("", msg).await
    }

    pub async fn append_assistant_message_for_account(
        &self,
        account_id: &str,
        msg: &AssistantChatMessage,
    ) -> Result<()> {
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
        let created_s = msg.created_at.to_rfc3339();
        let auto_title = if msg.role == "user" {
            derive_session_title(&msg.content)
        } else {
            "新对话".to_string()
        };
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO assistant_messages (id, session_id, role, payload_json, tool_steps_json, swipes_json, swipe_index, triggered_lore_json, created_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                )
                .bind(&msg.id)
                .bind(&msg.session_id)
                .bind(&msg.role)
                .bind(&payload)
                .bind(&steps_json)
                .bind(&swipes_json)
                .bind(swipe_index)
                .bind(&triggered_lore_json)
                .bind(&created_s)
                .execute(pool)
                .await?;
                sqlx::query(
                    "INSERT INTO assistant_sessions (session_id, account_id, title, created_at, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?4) \
                     ON CONFLICT(session_id) DO UPDATE SET updated_at = excluded.updated_at",
                )
                .bind(&msg.session_id)
                .bind(account_id)
                .bind(&auto_title)
                .bind(&created_s)
                .execute(pool)
                .await?;
                if msg.role == "user" {
                    let _ = sqlx::query(
                        "UPDATE assistant_sessions SET title = ?2 WHERE session_id = ?1 AND (title = '' OR title = '新对话')",
                    )
                    .bind(&msg.session_id)
                    .bind(&auto_title)
                    .execute(pool)
                    .await;
                }
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO assistant_messages (id, session_id, role, payload_json, tool_steps_json, swipes_json, swipe_index, triggered_lore_json, created_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
                )
                .bind(&msg.id)
                .bind(&msg.session_id)
                .bind(&msg.role)
                .bind(&payload)
                .bind(&steps_json)
                .bind(&swipes_json)
                .bind(swipe_index)
                .bind(&triggered_lore_json)
                .bind(&created_s)
                .execute(pool)
                .await?;
                sqlx::query(
                    "INSERT INTO assistant_sessions (session_id, account_id, title, created_at, updated_at) \
                     VALUES ($1, $2, $3, $4, $4) \
                     ON CONFLICT(session_id) DO UPDATE SET updated_at = EXCLUDED.updated_at",
                )
                .bind(&msg.session_id)
                .bind(account_id)
                .bind(&auto_title)
                .bind(&created_s)
                .execute(pool)
                .await?;
                if msg.role == "user" {
                    let _ = sqlx::query(
                        "UPDATE assistant_sessions SET title = $2 WHERE session_id = $1 AND (title = '' OR title = '新对话')",
                    )
                    .bind(&msg.session_id)
                    .bind(&auto_title)
                    .execute(pool)
                    .await;
                }
            }
        }
        Ok(())
    }

    pub async fn list_assistant_sessions(
        &self,
        limit: usize,
    ) -> Result<Vec<AssistantSessionSummary>> {
        self.list_assistant_sessions_scoped(None, limit).await
    }

    pub async fn list_assistant_sessions_for_account(
        &self,
        account_id: &str,
        limit: usize,
    ) -> Result<Vec<AssistantSessionSummary>> {
        self.list_assistant_sessions_scoped(Some(account_id), limit)
            .await
    }

    async fn list_assistant_sessions_scoped(
        &self,
        account_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AssistantSessionSummary>> {
        let cap = limit.clamp(1, 200);
        let msg_rows: Vec<(String, String, String, String)> = match (&self.backend, account_id) {
            (DbBackend::Sqlite(pool), None) => sqlx::query(
                "SELECT session_id, role, payload_json, created_at FROM assistant_messages ORDER BY created_at ASC",
            )
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("role"),
                    r.get("payload_json"),
                    r.get("created_at"),
                )
            })
            .collect(),
            (DbBackend::Sqlite(pool), Some(acct)) => sqlx::query(
                "SELECT m.session_id, m.role, m.payload_json, m.created_at \
                 FROM assistant_messages m \
                 JOIN assistant_sessions s ON s.session_id = m.session_id \
                 WHERE s.account_id = ?1 \
                 ORDER BY m.created_at ASC",
            )
            .bind(acct)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("role"),
                    r.get("payload_json"),
                    r.get("created_at"),
                )
            })
            .collect(),
            (DbBackend::Postgres(pool), None) => sqlx::query(
                "SELECT session_id, role, payload_json, created_at FROM assistant_messages ORDER BY created_at ASC",
            )
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("role"),
                    r.get("payload_json"),
                    r.get("created_at"),
                )
            })
            .collect(),
            (DbBackend::Postgres(pool), Some(acct)) => sqlx::query(
                "SELECT m.session_id, m.role, m.payload_json, m.created_at \
                 FROM assistant_messages m \
                 JOIN assistant_sessions s ON s.session_id = m.session_id \
                 WHERE s.account_id = $1 \
                 ORDER BY m.created_at ASC",
            )
            .bind(acct)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("role"),
                    r.get("payload_json"),
                    r.get("created_at"),
                )
            })
            .collect(),
        };

        let meta_rows: Vec<(String, String, String, String)> = match (&self.backend, account_id) {
            (DbBackend::Sqlite(pool), None) => sqlx::query(
                "SELECT session_id, title, created_at, updated_at FROM assistant_sessions",
            )
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("title"),
                    r.get("created_at"),
                    r.get("updated_at"),
                )
            })
            .collect(),
            (DbBackend::Sqlite(pool), Some(acct)) => sqlx::query(
                "SELECT session_id, title, created_at, updated_at FROM assistant_sessions WHERE account_id = ?1",
            )
            .bind(acct)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("title"),
                    r.get("created_at"),
                    r.get("updated_at"),
                )
            })
            .collect(),
            (DbBackend::Postgres(pool), None) => sqlx::query(
                "SELECT session_id, title, created_at, updated_at FROM assistant_sessions",
            )
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("title"),
                    r.get("created_at"),
                    r.get("updated_at"),
                )
            })
            .collect(),
            (DbBackend::Postgres(pool), Some(acct)) => sqlx::query(
                "SELECT session_id, title, created_at, updated_at FROM assistant_sessions WHERE account_id = $1",
            )
            .bind(acct)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("title"),
                    r.get("created_at"),
                    r.get("updated_at"),
                )
            })
            .collect(),
        };

        let mut meta_map: HashMap<String, (String, DateTime<Utc>, DateTime<Utc>)> = HashMap::new();
        for (sid, title, c, u) in meta_rows {
            meta_map.insert(sid, (title, parse_dt(&c), parse_dt(&u)));
        }

        let mut grouped: HashMap<String, AssistantSessionSummary> = HashMap::new();
        for (sid, role, payload, created_s) in msg_rows {
            let dt = parse_dt(&created_s);
            let content = serde_json::from_str::<AssistantChatMessage>(&payload)
                .map(|m| m.content)
                .unwrap_or_default();
            let entry = grouped.entry(sid.clone()).or_insert_with(|| {
                let (title, created_at, updated_at) = meta_map
                    .get(&sid)
                    .cloned()
                    .unwrap_or_else(|| (String::new(), dt, dt));
                AssistantSessionSummary {
                    session_id: sid.clone(),
                    title,
                    preview: String::new(),
                    message_count: 0,
                    updated_at,
                    created_at,
                }
            });
            entry.message_count = entry.message_count.saturating_add(1);
            if dt < entry.created_at {
                entry.created_at = dt;
            }
            if dt > entry.updated_at {
                entry.updated_at = dt;
            }
            if role == "user" && (entry.title.trim().is_empty() || entry.title == "新对话") {
                entry.title = derive_session_title(&content);
            }
            let cleaned = content.replace('\n', " ");
            let trimmed = cleaned.trim();
            if !trimmed.is_empty() {
                entry.preview = trimmed.chars().take(60).collect();
            }
        }

        let mut out: Vec<AssistantSessionSummary> = grouped
            .into_values()
            .map(|mut s| {
                if s.title.trim().is_empty() {
                    s.title = if !s.preview.is_empty() {
                        derive_session_title(&s.preview)
                    } else {
                        "历史对话".to_string()
                    };
                }
                s
            })
            .collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
        out.truncate(cap);
        Ok(out)
    }

    pub async fn rename_assistant_session(&self, session_id: &str, title: &str) -> Result<bool> {
        let cleaned: String = title.trim().chars().take(60).collect();
        if cleaned.is_empty() {
            return Ok(false);
        }
        let now_s = Utc::now().to_rfc3339();
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let res = sqlx::query(
                    "UPDATE assistant_sessions SET title = ?2, updated_at = ?3 WHERE session_id = ?1",
                )
                .bind(session_id)
                .bind(&cleaned)
                .bind(&now_s)
                .execute(pool)
                .await?;
                if res.rows_affected() == 0 {
                    let exists: Option<(i64,)> = sqlx::query_as(
                        "SELECT 1 FROM assistant_messages WHERE session_id = ?1 LIMIT 1",
                    )
                    .bind(session_id)
                    .fetch_optional(pool)
                    .await?;
                    if exists.is_some() {
                        sqlx::query(
                            "INSERT INTO assistant_sessions (session_id, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
                        )
                        .bind(session_id)
                        .bind(&cleaned)
                        .bind(&now_s)
                        .execute(pool)
                        .await?;
                        1
                    } else {
                        0
                    }
                } else {
                    res.rows_affected()
                }
            }
            DbBackend::Postgres(pool) => {
                let res = sqlx::query(
                    "UPDATE assistant_sessions SET title = $2, updated_at = $3 WHERE session_id = $1",
                )
                .bind(session_id)
                .bind(&cleaned)
                .bind(&now_s)
                .execute(pool)
                .await?;
                if res.rows_affected() == 0 {
                    let exists: Option<(i64,)> = sqlx::query_as(
                        "SELECT 1::BIGINT FROM assistant_messages WHERE session_id = $1 LIMIT 1",
                    )
                    .bind(session_id)
                    .fetch_optional(pool)
                    .await?;
                    if exists.is_some() {
                        sqlx::query(
                            "INSERT INTO assistant_sessions (session_id, title, created_at, updated_at) VALUES ($1, $2, $3, $3)",
                        )
                        .bind(session_id)
                        .bind(&cleaned)
                        .bind(&now_s)
                        .execute(pool)
                        .await?;
                        1
                    } else {
                        0
                    }
                } else {
                    res.rows_affected()
                }
            }
        };
        Ok(affected > 0)
    }

    pub async fn assistant_session_owner(&self, session_id: &str) -> Result<Option<String>> {
        let found: Option<(String,)> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query_as(
                "SELECT account_id FROM assistant_sessions WHERE session_id = ?1 LIMIT 1",
            )
            .bind(session_id)
            .fetch_optional(pool)
            .await?,
            DbBackend::Postgres(pool) => sqlx::query_as(
                "SELECT account_id FROM assistant_sessions WHERE session_id = $1 LIMIT 1",
            )
            .bind(session_id)
            .fetch_optional(pool)
            .await?,
        };
        Ok(found.map(|(owner,)| owner))
    }

    pub async fn assistant_session_belongs_to(
        &self,
        account_id: &str,
        session_id: &str,
    ) -> Result<bool> {
        Ok(self.assistant_session_owner(session_id).await?.as_deref() == Some(account_id))
    }

    pub async fn delete_assistant_session(&self, session_id: &str) -> Result<bool> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let r1 = sqlx::query("DELETE FROM assistant_messages WHERE session_id = ?1")
                    .bind(session_id)
                    .execute(pool)
                    .await?;
                let r2 = sqlx::query("DELETE FROM assistant_sessions WHERE session_id = ?1")
                    .bind(session_id)
                    .execute(pool)
                    .await?;
                sqlx::query("DELETE FROM assistant_session_rp WHERE session_id = ?1")
                    .bind(session_id)
                    .execute(pool)
                    .await?;
                r1.rows_affected() + r2.rows_affected()
            }
            DbBackend::Postgres(pool) => {
                let r1 = sqlx::query("DELETE FROM assistant_messages WHERE session_id = $1")
                    .bind(session_id)
                    .execute(pool)
                    .await?;
                let r2 = sqlx::query("DELETE FROM assistant_sessions WHERE session_id = $1")
                    .bind(session_id)
                    .execute(pool)
                    .await?;
                sqlx::query("DELETE FROM assistant_session_rp WHERE session_id = $1")
                    .bind(session_id)
                    .execute(pool)
                    .await?;
                r1.rows_affected() + r2.rows_affected()
            }
        };
        Ok(affected > 0)
    }

    pub async fn search_assistant_messages(
        &self,
        query: &str,
        exclude_session_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AssistantMessageSearchHit>> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let tokens: Vec<String> = q
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        let cap = limit.clamp(1, 20);
        let title_map: HashMap<String, String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("SELECT session_id, title FROM assistant_sessions")
                    .fetch_all(pool)
                    .await?
                    .into_iter()
                    .map(|r| (r.get("session_id"), r.get("title")))
                    .collect()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("SELECT session_id, title FROM assistant_sessions")
                    .fetch_all(pool)
                    .await?
                    .into_iter()
                    .map(|r| (r.get("session_id"), r.get("title")))
                    .collect()
            }
        };
        let rows: Vec<(String, String, String, String)> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "SELECT session_id, role, payload_json, created_at FROM assistant_messages ORDER BY created_at DESC LIMIT 600",
            )
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("role"),
                    r.get("payload_json"),
                    r.get("created_at"),
                )
            })
            .collect(),
            DbBackend::Postgres(pool) => sqlx::query(
                "SELECT session_id, role, payload_json, created_at FROM assistant_messages ORDER BY created_at DESC LIMIT 600",
            )
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("session_id"),
                    r.get("role"),
                    r.get("payload_json"),
                    r.get("created_at"),
                )
            })
            .collect(),
        };

        let mut hits = Vec::new();
        for (sid, role, payload, created_s) in rows {
            if let Some(ex) = exclude_session_id
                && sid == ex
            {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<AssistantChatMessage>(&payload) else {
                continue;
            };
            let title = title_map
                .get(&sid)
                .cloned()
                .unwrap_or_else(|| "历史对话".to_string());
            let haystack = format!("{} {}", title, msg.content).to_lowercase();
            let matched = if tokens.len() <= 1 {
                haystack.contains(&q)
            } else {
                tokens.iter().any(|t| haystack.contains(t))
            };
            if !matched {
                continue;
            }
            hits.push(AssistantMessageSearchHit {
                session_id: sid,
                session_title: title,
                role,
                content: msg.content.chars().take(400).collect(),
                created_at: parse_dt(&created_s),
            });
            if hits.len() >= cap {
                break;
            }
        }
        Ok(hits)
    }

    pub async fn list_assistant_memories(&self) -> Result<Vec<AssistantMemoryItem>> {
        type MemoryRow = (String, String, String, Option<String>, bool, String, String);
        let rows: Vec<MemoryRow> = match &self.backend {
                DbBackend::Sqlite(pool) => sqlx::query(
                    "SELECT id, category, content, source_session_id, enabled, created_at, updated_at \
                     FROM assistant_memories ORDER BY updated_at DESC",
                )
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| {
                    (
                        r.get("id"),
                        r.get("category"),
                        r.get("content"),
                        r.get("source_session_id"),
                        r.get::<i64, _>("enabled") != 0,
                        r.get("created_at"),
                        r.get("updated_at"),
                    )
                })
                .collect(),
                DbBackend::Postgres(pool) => sqlx::query(
                    "SELECT id, category, content, source_session_id, enabled, created_at, updated_at \
                     FROM assistant_memories ORDER BY updated_at DESC",
                )
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| {
                    (
                        r.get("id"),
                        r.get("category"),
                        r.get("content"),
                        r.get("source_session_id"),
                        r.get::<bool, _>("enabled"),
                        r.get("created_at"),
                        r.get("updated_at"),
                    )
                })
                .collect(),
            };
        Ok(rows
            .into_iter()
            .map(|(id, cat, content, source_session_id, enabled, c, u)| AssistantMemoryItem {
                id,
                category: str_to_memory_category(&cat),
                content,
                source_session_id,
                enabled,
                created_at: parse_dt(&c),
                updated_at: parse_dt(&u),
            })
            .collect())
    }

    pub async fn create_assistant_memory(
        &self,
        category: AssistantMemoryCategory,
        content: &str,
        source_session_id: Option<&str>,
    ) -> Result<AssistantMemoryItem> {
        let now = Utc::now();
        let item = AssistantMemoryItem {
            id: uuid::Uuid::new_v4().to_string(),
            category,
            content: content.trim().chars().take(300).collect(),
            source_session_id: source_session_id.map(ToOwned::to_owned),
            enabled: true,
            created_at: now,
            updated_at: now,
        };
        let cat_s = memory_category_to_str(item.category);
        let now_s = now.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO assistant_memories (id, category, content, source_session_id, enabled, created_at, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7)",
                )
                .bind(&item.id)
                .bind(cat_s)
                .bind(&item.content)
                .bind(&item.source_session_id)
                .bind(if item.enabled { 1i64 } else { 0i64 })
                .bind(&now_s)
                .bind(&now_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO assistant_memories (id, category, content, source_session_id, enabled, created_at, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7)",
                )
                .bind(&item.id)
                .bind(cat_s)
                .bind(&item.content)
                .bind(&item.source_session_id)
                .bind(item.enabled)
                .bind(&now_s)
                .bind(&now_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(item)
    }

    pub async fn update_assistant_memory(
        &self,
        id: &str,
        req: &UpdateAssistantMemoryRequest,
    ) -> Result<Option<AssistantMemoryItem>> {
        let existing = self
            .list_assistant_memories()
            .await?
            .into_iter()
            .find(|m| m.id == id);
        let Some(mut item) = existing else {
            return Ok(None);
        };
        if let Some(cat) = req.category {
            item.category = cat;
        }
        if let Some(content) = req.content.as_ref() {
            let trimmed: String = content.trim().chars().take(300).collect();
            if !trimmed.is_empty() {
                item.content = trimmed;
            }
        }
        if let Some(enabled) = req.enabled {
            item.enabled = enabled;
        }
        item.updated_at = Utc::now();
        let cat_s = memory_category_to_str(item.category);
        let updated_s = item.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "UPDATE assistant_memories SET category = ?2, content = ?3, enabled = ?4, updated_at = ?5 WHERE id = ?1",
                )
                .bind(&item.id)
                .bind(cat_s)
                .bind(&item.content)
                .bind(if item.enabled { 1i64 } else { 0i64 })
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "UPDATE assistant_memories SET category = $2, content = $3, enabled = $4, updated_at = $5 WHERE id = $1",
                )
                .bind(&item.id)
                .bind(cat_s)
                .bind(&item.content)
                .bind(item.enabled)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(Some(item))
    }

    pub async fn delete_assistant_memory(&self, id: &str) -> Result<bool> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query("DELETE FROM assistant_memories WHERE id = ?1")
                .bind(id)
                .execute(pool)
                .await?
                .rows_affected(),
            DbBackend::Postgres(pool) => {
                sqlx::query("DELETE FROM assistant_memories WHERE id = $1")
                    .bind(id)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected > 0)
    }

    pub async fn get_assistant_user_profile(&self) -> Result<AssistantUserProfile> {
        let row: Option<(String, bool, String)> = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(
                "SELECT summary, auto_generated, updated_at FROM assistant_user_profiles WHERE profile_key = 'default'",
            )
            .fetch_optional(pool)
            .await?
            .map(|r| {
                (
                    r.get("summary"),
                    r.get::<i64, _>("auto_generated") != 0,
                    r.get("updated_at"),
                )
            }),
            DbBackend::Postgres(pool) => sqlx::query(
                "SELECT summary, auto_generated, updated_at FROM assistant_user_profiles WHERE profile_key = 'default'",
            )
            .fetch_optional(pool)
            .await?
            .map(|r| {
                (
                    r.get("summary"),
                    r.get::<bool, _>("auto_generated"),
                    r.get("updated_at"),
                )
            }),
        };
        let memory_count = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let (c,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FROM assistant_memories WHERE enabled = 1",
                )
                .fetch_one(pool)
                .await?;
                c.max(0) as u32
            }
            DbBackend::Postgres(pool) => {
                let (c,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FROM assistant_memories WHERE enabled = TRUE",
                )
                .fetch_one(pool)
                .await?;
                c.max(0) as u32
            }
        };
        if let Some((summary, auto_generated, updated_s)) = row {
            Ok(AssistantUserProfile {
                summary,
                updated_at: Some(parse_dt(&updated_s)),
                auto_generated,
                memory_count,
            })
        } else {
            Ok(AssistantUserProfile {
                summary: String::new(),
                updated_at: None,
                auto_generated: true,
                memory_count,
            })
        }
    }

    pub async fn upsert_assistant_user_profile(
        &self,
        summary: &str,
        auto_generated: bool,
    ) -> Result<AssistantUserProfile> {
        let cleaned: String = summary.trim().chars().take(1000).collect();
        let now = Utc::now();
        let now_s = now.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO assistant_user_profiles (profile_key, summary, auto_generated, updated_at) \
                     VALUES ('default', ?1, ?2, ?3) \
                     ON CONFLICT(profile_key) DO UPDATE SET summary = excluded.summary, auto_generated = excluded.auto_generated, updated_at = excluded.updated_at",
                )
                .bind(&cleaned)
                .bind(if auto_generated { 1i64 } else { 0i64 })
                .bind(&now_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO assistant_user_profiles (profile_key, summary, auto_generated, updated_at) \
                     VALUES ('default', $1, $2, $3) \
                     ON CONFLICT(profile_key) DO UPDATE SET summary = EXCLUDED.summary, auto_generated = EXCLUDED.auto_generated, updated_at = EXCLUDED.updated_at",
                )
                .bind(&cleaned)
                .bind(auto_generated)
                .bind(&now_s)
                .execute(pool)
                .await?;
            }
        }
        self.get_assistant_user_profile().await
    }


}
