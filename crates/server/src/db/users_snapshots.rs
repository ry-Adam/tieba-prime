use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 3. user_local_notes
    // -------------------------------------------------------------------------

    pub async fn get_user_note(&self, portrait: &str) -> Result<Option<UserLocalNote>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query(
                    "SELECT portrait, alias, color, tags_json, note, is_whitelisted, violation_count, updated_at \
                     FROM user_local_notes WHERE portrait = ?1",
                )
                .bind(portrait)
                .fetch_optional(pool)
                .await?;
                Ok(row.map(|r| {
                    let tags_json: String = r.get("tags_json");
                    UserLocalNote {
                        portrait: r.get("portrait"),
                        alias: r.get("alias"),
                        color: r.get("color"),
                        tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                        is_whitelisted: r.get::<i64, _>("is_whitelisted") != 0,
                        memo: r.get("note"),
                        violation_count: r.get::<i64, _>("violation_count") as u32,
                        updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                    }
                }))
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query(
                    "SELECT portrait, alias, color, tags_json, note, is_whitelisted, violation_count, updated_at \
                     FROM user_local_notes WHERE portrait = $1",
                )
                .bind(portrait)
                .fetch_optional(pool)
                .await?;
                Ok(row.map(|r| {
                    let tags_json: String = r.get("tags_json");
                    UserLocalNote {
                        portrait: r.get("portrait"),
                        alias: r.get("alias"),
                        color: r.get("color"),
                        tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                        is_whitelisted: r.get("is_whitelisted"),
                        memo: r.get("note"),
                        violation_count: r.get::<i32, _>("violation_count") as u32,
                        updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                    }
                }))
            }
        }
    }

    pub async fn list_user_notes_by_portraits(
        &self,
        portraits: &[String],
    ) -> Result<std::collections::HashMap<String, UserLocalNote>> {
        let mut unique: Vec<&str> = portraits
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        unique.sort_unstable();
        unique.dedup();
        let mut map = std::collections::HashMap::with_capacity(unique.len());
        if unique.is_empty() {
            return Ok(map);
        }
        for chunk in unique.chunks(200) {
            match &self.backend {
                DbBackend::Sqlite(pool) => {
                    let placeholders: Vec<String> =
                        (1..=chunk.len()).map(|i| format!("?{i}")).collect();
                    let sql = format!(
                        "SELECT portrait, alias, color, tags_json, note, is_whitelisted, violation_count, updated_at \
                         FROM user_local_notes WHERE portrait IN ({})",
                        placeholders.join(",")
                    );
                    let mut q = sqlx::query(&sql);
                    for p in chunk {
                        q = q.bind(*p);
                    }
                    let rows = q.fetch_all(pool).await?;
                    for r in rows {
                        let tags_json: String = r.get("tags_json");
                        let portrait: String = r.get("portrait");
                        map.insert(
                            portrait.clone(),
                            UserLocalNote {
                                portrait,
                                alias: r.get("alias"),
                                color: r.get("color"),
                                tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                                is_whitelisted: r.get::<i64, _>("is_whitelisted") != 0,
                                memo: r.get("note"),
                                violation_count: r.get::<i64, _>("violation_count") as u32,
                                updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                            },
                        );
                    }
                }
                DbBackend::Postgres(pool) => {
                    let placeholders: Vec<String> =
                        (1..=chunk.len()).map(|i| format!("${i}")).collect();
                    let sql = format!(
                        "SELECT portrait, alias, color, tags_json, note, is_whitelisted, violation_count, updated_at \
                         FROM user_local_notes WHERE portrait IN ({})",
                        placeholders.join(",")
                    );
                    let mut q = sqlx::query(&sql);
                    for p in chunk {
                        q = q.bind(*p);
                    }
                    let rows = q.fetch_all(pool).await?;
                    for r in rows {
                        let tags_json: String = r.get("tags_json");
                        let portrait: String = r.get("portrait");
                        map.insert(
                            portrait.clone(),
                            UserLocalNote {
                                portrait,
                                alias: r.get("alias"),
                                color: r.get("color"),
                                tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                                is_whitelisted: r.get("is_whitelisted"),
                                memo: r.get("note"),
                                violation_count: r.get::<i32, _>("violation_count") as u32,
                                updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                            },
                        );
                    }
                }
            }
        }
        Ok(map)
    }

    pub async fn upsert_user_note(&self, note: &UserLocalNote) -> Result<()> {
        let tags_json = serde_json::to_string(&note.tags)?;
        let updated_s = note.updated_at.to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO user_local_notes (portrait, alias, color, tags_json, note, is_whitelisted, violation_count, updated_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8) \
                     ON CONFLICT(portrait) DO UPDATE SET \
                     alias=excluded.alias, color=excluded.color, tags_json=excluded.tags_json, \
                     note=excluded.note, is_whitelisted=excluded.is_whitelisted, \
                     violation_count=excluded.violation_count, updated_at=excluded.updated_at",
                )
                .bind(&note.portrait)
                .bind(&note.alias)
                .bind(&note.color)
                .bind(&tags_json)
                .bind(&note.memo)
                .bind(i64::from(note.is_whitelisted))
                .bind(i64::from(note.violation_count))
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO user_local_notes (portrait, alias, color, tags_json, note, is_whitelisted, violation_count, updated_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8) \
                     ON CONFLICT(portrait) DO UPDATE SET \
                     alias=EXCLUDED.alias, color=EXCLUDED.color, tags_json=EXCLUDED.tags_json, \
                     note=EXCLUDED.note, is_whitelisted=EXCLUDED.is_whitelisted, \
                     violation_count=EXCLUDED.violation_count, updated_at=EXCLUDED.updated_at",
                )
                .bind(&note.portrait)
                .bind(&note.alias)
                .bind(&note.color)
                .bind(&tags_json)
                .bind(&note.memo)
                .bind(note.is_whitelisted)
                .bind(note.violation_count as i32)
                .bind(&updated_s)
                .execute(pool)
                .await?;
            }
        }
        self.touch_browse_settings();
        Ok(())
    }

    // -------------------------------------------------------------------------
    // 4. user_forum_snapshots
    // -------------------------------------------------------------------------

    pub async fn upsert_user_snapshot(&self, snap: &StoredSnapshot) -> Result<()> {
        let last_s = snap.last_seen_at.to_rfc3339();
        let role_s = bawu_to_str(snap.bawu_role);
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let is_follow_i: Option<i64> = snap.is_follow.map(i64::from);
                let sign_i: Option<i64> = snap.sign_days.map(i64::from);
                sqlx::query(
                    "INSERT INTO user_forum_snapshots \
                     (fid, portrait, fname, user_name, nick_name, level, level_name, is_follow, sign_days, bawu_role, last_seen_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) \
                     ON CONFLICT(fid, portrait) DO UPDATE SET \
                     fname=CASE WHEN excluded.fname != '' THEN excluded.fname ELSE user_forum_snapshots.fname END, \
                     user_name=CASE WHEN excluded.user_name != '' THEN excluded.user_name ELSE user_forum_snapshots.user_name END, \
                     nick_name=CASE WHEN excluded.nick_name != '' THEN excluded.nick_name ELSE user_forum_snapshots.nick_name END, \
                     level=MAX(user_forum_snapshots.level, excluded.level), \
                     level_name=CASE WHEN excluded.level_name != '' THEN excluded.level_name ELSE user_forum_snapshots.level_name END, \
                     is_follow=COALESCE(excluded.is_follow, user_forum_snapshots.is_follow), \
                     sign_days=COALESCE(excluded.sign_days, user_forum_snapshots.sign_days), \
                     bawu_role=CASE WHEN excluded.bawu_role != 'none' THEN excluded.bawu_role ELSE user_forum_snapshots.bawu_role END, \
                     last_seen_at=excluded.last_seen_at",
                )
                .bind(snap.fid)
                .bind(&snap.portrait)
                .bind(&snap.fname)
                .bind(&snap.user_name)
                .bind(&snap.nick_name)
                .bind(i64::from(snap.level))
                .bind(&snap.level_name)
                .bind(is_follow_i)
                .bind(sign_i)
                .bind(role_s)
                .bind(&last_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                let sign_i: Option<i32> = snap.sign_days.map(|v| v as i32);
                sqlx::query(
                    "INSERT INTO user_forum_snapshots \
                     (fid, portrait, fname, user_name, nick_name, level, level_name, is_follow, sign_days, bawu_role, last_seen_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) \
                     ON CONFLICT(fid, portrait) DO UPDATE SET \
                     fname=CASE WHEN EXCLUDED.fname != '' THEN EXCLUDED.fname ELSE user_forum_snapshots.fname END, \
                     user_name=CASE WHEN EXCLUDED.user_name != '' THEN EXCLUDED.user_name ELSE user_forum_snapshots.user_name END, \
                     nick_name=CASE WHEN EXCLUDED.nick_name != '' THEN EXCLUDED.nick_name ELSE user_forum_snapshots.nick_name END, \
                     level=GREATEST(user_forum_snapshots.level, EXCLUDED.level), \
                     level_name=CASE WHEN EXCLUDED.level_name != '' THEN EXCLUDED.level_name ELSE user_forum_snapshots.level_name END, \
                     is_follow=COALESCE(EXCLUDED.is_follow, user_forum_snapshots.is_follow), \
                     sign_days=COALESCE(EXCLUDED.sign_days, user_forum_snapshots.sign_days), \
                     bawu_role=CASE WHEN EXCLUDED.bawu_role != 'none' THEN EXCLUDED.bawu_role ELSE user_forum_snapshots.bawu_role END, \
                     last_seen_at=EXCLUDED.last_seen_at",
                )
                .bind(snap.fid)
                .bind(&snap.portrait)
                .bind(&snap.fname)
                .bind(&snap.user_name)
                .bind(&snap.nick_name)
                .bind(snap.level as i32)
                .bind(&snap.level_name)
                .bind(snap.is_follow)
                .bind(sign_i)
                .bind(role_s)
                .bind(&last_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_snapshots_for_portrait(&self, portrait: &str) -> Result<Vec<StoredSnapshot>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT fid, portrait, fname, user_name, nick_name, level, level_name, is_follow, sign_days, bawu_role, last_seen_at \
                     FROM user_forum_snapshots WHERE portrait = ?1 ORDER BY level DESC, last_seen_at DESC",
                )
                .bind(portrait)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| StoredSnapshot {
                        fid: r.get("fid"),
                        portrait: r.get("portrait"),
                        fname: r.get("fname"),
                        user_name: r.get("user_name"),
                        nick_name: r.get("nick_name"),
                        level: r.get::<i64, _>("level") as u32,
                        level_name: r.get("level_name"),
                        is_follow: r.get::<Option<i64>, _>("is_follow").map(|v| v != 0),
                        sign_days: r.get::<Option<i64>, _>("sign_days").map(|v| v as u32),
                        bawu_role: str_to_bawu(&r.get::<String, _>("bawu_role")),
                        last_seen_at: parse_dt(&r.get::<String, _>("last_seen_at")),
                    })
                    .collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT fid, portrait, fname, user_name, nick_name, level, level_name, is_follow, sign_days, bawu_role, last_seen_at \
                     FROM user_forum_snapshots WHERE portrait = $1 ORDER BY level DESC, last_seen_at DESC",
                )
                .bind(portrait)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| StoredSnapshot {
                        fid: r.get("fid"),
                        portrait: r.get("portrait"),
                        fname: r.get("fname"),
                        user_name: r.get("user_name"),
                        nick_name: r.get("nick_name"),
                        level: r.get::<i32, _>("level") as u32,
                        level_name: r.get("level_name"),
                        is_follow: r.get("is_follow"),
                        sign_days: r.get::<Option<i32>, _>("sign_days").map(|v| v as u32),
                        bawu_role: str_to_bawu(&r.get::<String, _>("bawu_role")),
                        last_seen_at: parse_dt(&r.get::<String, _>("last_seen_at")),
                    })
                    .collect())
            }
        }
    }


    // -------------------------------------------------------------------------
    // 18. user_post_archive
    // -------------------------------------------------------------------------

    pub async fn archive_post(
        &self,
        snap: &ContentSnapshot,
        create_time: i64,
        ip_location: &str,
    ) -> Result<()> {
        if snap.portrait.is_empty() {
            return Ok(());
        }
        let captured_s = Utc::now().to_rfc3339();
        let archive_id = format!(
            "{}:{}:{}",
            snap.fid,
            snap.tid,
            snap.pid.unwrap_or(0)
        );
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO user_post_archive \
                     (id, portrait, fid, fname, tid, pid, cid, floor, title, content, create_time, nick_name, ip_location, source, captured_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15) \
                     ON CONFLICT(id) DO UPDATE SET \
                     content=excluded.content, nick_name=excluded.nick_name, ip_location=excluded.ip_location, captured_at=excluded.captured_at",
                )
                .bind(&archive_id)
                .bind(&snap.portrait)
                .bind(snap.fid)
                .bind(&snap.fname)
                .bind(snap.tid)
                .bind(snap.pid)
                .bind(snap.cid)
                .bind(snap.floor)
                .bind(&snap.title)
                .bind(&snap.content)
                .bind(create_time)
                .bind(&snap.author_name)
                .bind(ip_location)
                .bind(&snap.source)
                .bind(&captured_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO user_post_archive \
                     (id, portrait, fid, fname, tid, pid, cid, floor, title, content, create_time, nick_name, ip_location, source, captured_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15) \
                     ON CONFLICT(id) DO UPDATE SET \
                     content=EXCLUDED.content, nick_name=EXCLUDED.nick_name, ip_location=EXCLUDED.ip_location, captured_at=EXCLUDED.captured_at",
                )
                .bind(&archive_id)
                .bind(&snap.portrait)
                .bind(snap.fid)
                .bind(&snap.fname)
                .bind(snap.tid)
                .bind(snap.pid)
                .bind(snap.cid)
                .bind(snap.floor)
                .bind(&snap.title)
                .bind(&snap.content)
                .bind(create_time)
                .bind(&snap.author_name)
                .bind(ip_location)
                .bind(&snap.source)
                .bind(&captured_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_archived_posts(&self, portrait: &str) -> Result<Vec<ContentSnapshot>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT id, portrait, fid, fname, tid, pid, cid, floor, title, content, create_time, nick_name, source \
                     FROM user_post_archive WHERE portrait = ?1 ORDER BY create_time DESC LIMIT 300",
                )
                .bind(portrait)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| {
                        let ts: i64 = r.get("create_time");
                        let created_at = DateTime::from_timestamp(ts, 0).unwrap_or_else(Utc::now);
                        ContentSnapshot {
                            id: r.get("id"),
                            fid: r.get("fid"),
                            fname: r.get("fname"),
                            tid: r.get("tid"),
                            pid: r.get("pid"),
                            cid: r.get("cid"),
                            floor: r.get("floor"),
                            portrait: r.get("portrait"),
                            author_name: r.get("nick_name"),
                            title: r.get("title"),
                            content: r.get("content"),
                            images: Vec::new(),
                            source: r.get("source"),
                            created_at,
                        }
                    })
                    .collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT id, portrait, fid, fname, tid, pid, cid, floor, title, content, create_time, nick_name, source \
                     FROM user_post_archive WHERE portrait = $1 ORDER BY create_time DESC LIMIT 300",
                )
                .bind(portrait)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| {
                        let ts: i64 = r.get("create_time");
                        let created_at = DateTime::from_timestamp(ts, 0).unwrap_or_else(Utc::now);
                        ContentSnapshot {
                            id: r.get("id"),
                            fid: r.get("fid"),
                            fname: r.get("fname"),
                            tid: r.get("tid"),
                            pid: r.get("pid"),
                            cid: r.get("cid"),
                            floor: r.get("floor"),
                            portrait: r.get("portrait"),
                            author_name: r.get("nick_name"),
                            title: r.get("title"),
                            content: r.get("content"),
                            images: Vec::new(),
                            source: r.get("source"),
                            created_at,
                        }
                    })
                    .collect())
            }
        }
    }

    // -------------------------------------------------------------------------
    // 19. user_alias_history
    // -------------------------------------------------------------------------

    pub async fn record_user_alias(&self, portrait: &str, nick_name: &str) -> Result<()> {
        let p = tieba_prime_tieba::clean_portrait(portrait);
        let n = nick_name.trim();
        if p.is_empty()
            || n.is_empty()
            || n == "-"
            || tieba_prime_tieba::is_visually_blank_name(n)
        {
            return Ok(());
        }
        let now_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO user_alias_history (portrait, nick_name, first_seen_at, last_seen_at) \
                     VALUES (?1,?2,?3,?3) ON CONFLICT(portrait, nick_name) DO UPDATE SET \
                     last_seen_at=excluded.last_seen_at",
                )
                .bind(&p)
                .bind(n)
                .bind(&now_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO user_alias_history (portrait, nick_name, first_seen_at, last_seen_at) \
                     VALUES ($1,$2,$3,$3) ON CONFLICT(portrait, nick_name) DO UPDATE SET \
                     last_seen_at=EXCLUDED.last_seen_at",
                )
                .bind(&p)
                .bind(n)
                .bind(&now_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    /// 批量被动沉淀用户曾用名/真名/贴吧号档案（自动过滤 `"-"`、空串、视觉空白昵称及批内重复项）。
    pub async fn record_user_aliases_batch(&self, entries: &[ObservedUserAlias]) -> Result<()> {
        use std::collections::HashMap;
        let mut dedup: HashMap<(String, String), ObservedUserAlias> = HashMap::new();
        for raw in entries {
            let portrait = tieba_prime_tieba::clean_portrait(&raw.portrait);
            if portrait.is_empty() {
                continue;
            }
            let user_name = tieba_prime_tieba::clean_user_name(&raw.user_name);
            let clean_un = if !user_name.is_empty()
                && !tieba_prime_tieba::is_visually_blank_name(&user_name)
            {
                user_name
            } else {
                String::new()
            };
            let raw_nick = raw.nick_name.trim();
            let clean_nick = if !raw_nick.is_empty()
                && raw_nick != "-"
                && !tieba_prime_tieba::is_visually_blank_name(raw_nick)
            {
                raw_nick.to_string()
            } else {
                String::new()
            };
            let stored_nick = if !clean_nick.is_empty() {
                clean_nick
            } else if !clean_un.is_empty() {
                clean_un.clone()
            } else {
                continue;
            };
            let key = (portrait.clone(), stored_nick.clone());
            let slot = dedup.entry(key).or_insert_with(|| ObservedUserAlias {
                portrait,
                user_id: 0,
                tieba_uid: 0,
                user_name: String::new(),
                nick_name: stored_nick,
            });
            if raw.user_id > 0 {
                slot.user_id = raw.user_id;
            }
            if raw.tieba_uid > 0 {
                slot.tieba_uid = raw.tieba_uid;
            }
            if !clean_un.is_empty() {
                slot.user_name = clean_un;
            }
        }
        if dedup.is_empty() {
            return Ok(());
        }
        let now_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                for item in dedup.into_values() {
                    sqlx::query(
                        "INSERT INTO user_alias_history \
                         (portrait, nick_name, user_id, tieba_uid, user_name, first_seen_at, last_seen_at) \
                         VALUES (?1,?2,?3,?4,?5,?6,?6) \
                         ON CONFLICT(portrait, nick_name) DO UPDATE SET \
                         user_id = CASE WHEN excluded.user_id > 0 THEN excluded.user_id ELSE user_alias_history.user_id END, \
                         tieba_uid = CASE WHEN excluded.tieba_uid > 0 THEN excluded.tieba_uid ELSE user_alias_history.tieba_uid END, \
                         user_name = CASE WHEN excluded.user_name != '' THEN excluded.user_name ELSE user_alias_history.user_name END, \
                         last_seen_at = excluded.last_seen_at",
                    )
                    .bind(&item.portrait)
                    .bind(&item.nick_name)
                    .bind(item.user_id)
                    .bind(item.tieba_uid)
                    .bind(&item.user_name)
                    .bind(&now_s)
                    .execute(&mut *tx)
                    .await?;
                }
                tx.commit().await?;
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                for item in dedup.into_values() {
                    sqlx::query(
                        "INSERT INTO user_alias_history \
                         (portrait, nick_name, user_id, tieba_uid, user_name, first_seen_at, last_seen_at) \
                         VALUES ($1,$2,$3,$4,$5,$6,$6) \
                         ON CONFLICT(portrait, nick_name) DO UPDATE SET \
                         user_id = CASE WHEN EXCLUDED.user_id > 0 THEN EXCLUDED.user_id ELSE user_alias_history.user_id END, \
                         tieba_uid = CASE WHEN EXCLUDED.tieba_uid > 0 THEN EXCLUDED.tieba_uid ELSE user_alias_history.tieba_uid END, \
                         user_name = CASE WHEN EXCLUDED.user_name != '' THEN EXCLUDED.user_name ELSE user_alias_history.user_name END, \
                         last_seen_at = EXCLUDED.last_seen_at",
                    )
                    .bind(&item.portrait)
                    .bind(&item.nick_name)
                    .bind(item.user_id)
                    .bind(item.tieba_uid)
                    .bind(&item.user_name)
                    .bind(&now_s)
                    .execute(&mut *tx)
                    .await?;
                }
                tx.commit().await?;
            }
        }
        Ok(())
    }

    /// 零网络回查本地曾用名库中已沉淀的真实 `user_name`（过滤 `"-"` 与空串）。
    pub async fn find_user_name_for_portrait(&self, portrait: &str) -> Result<Option<String>> {
        let p = tieba_prime_tieba::clean_portrait(portrait);
        if p.is_empty() {
            return Ok(None);
        }
        let found: Option<String> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar(
                    "SELECT user_name FROM user_alias_history \
                     WHERE portrait = ?1 AND user_name != '' AND user_name != '-' \
                     ORDER BY last_seen_at DESC LIMIT 1",
                )
                .bind(&p)
                .fetch_optional(pool)
                .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_scalar(
                    "SELECT user_name FROM user_alias_history \
                     WHERE portrait = $1 AND user_name != '' AND user_name != '-' \
                     ORDER BY last_seen_at DESC LIMIT 1",
                )
                .bind(&p)
                .fetch_optional(pool)
                .await?
            }
        };
        Ok(found
            .map(|s| tieba_prime_tieba::clean_user_name(&s))
            .filter(|s| !s.is_empty() && !tieba_prime_tieba::is_visually_blank_name(s)))
    }

    pub async fn list_aliases_for_portrait(&self, portrait: &str) -> Result<Vec<String>> {
        let p = tieba_prime_tieba::clean_portrait(portrait);
        let rows: Vec<(String, String)> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT nick_name, user_name FROM user_alias_history WHERE portrait = ?1 ORDER BY last_seen_at DESC",
                )
                .bind(&p)
                .fetch_all(pool)
                .await?;
                rows.into_iter()
                    .map(|r| (r.get("nick_name"), r.get("user_name")))
                    .collect()
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT nick_name, user_name FROM user_alias_history WHERE portrait = $1 ORDER BY last_seen_at DESC",
                )
                .bind(&p)
                .fetch_all(pool)
                .await?;
                rows.into_iter()
                    .map(|r| (r.get("nick_name"), r.get("user_name")))
                    .collect()
            }
        };
        let mut out = Vec::new();
        for (nick, uname) in rows {
            for cand in [nick, uname] {
                let trimmed = cand.trim();
                if !trimmed.is_empty()
                    && trimmed != "-"
                    && !tieba_prime_tieba::is_visually_blank_name(trimmed)
                    && !out.iter().any(|existing: &String| existing == trimmed)
                {
                    out.push(trimmed.to_string());
                }
            }
        }
        Ok(out)
    }

    /// 本地曾用名富检索：支持按历史 `nick_name`、真实 `user_name`、`portrait`、`tieba_uid` 命中。
    pub async fn search_aliases_rich(&self, query: &str) -> Result<Vec<ObservedUserAlias>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let escaped = crate::automation_store::escape_like_pattern(trimmed);
        let like = format!("%{escaped}%");
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT portrait, user_id, tieba_uid, user_name, nick_name \
                     FROM user_alias_history \
                     WHERE nick_name LIKE ?1 ESCAPE '\\' OR user_name LIKE ?1 ESCAPE '\\' OR portrait = ?2 \
                        OR (tieba_uid > 0 AND CAST(tieba_uid AS TEXT) = ?2) \
                     ORDER BY last_seen_at DESC LIMIT 50",
                )
                .bind(&like)
                .bind(trimmed)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .into_iter()
                    .map(|r| ObservedUserAlias {
                        portrait: r.get("portrait"),
                        user_id: r.get("user_id"),
                        tieba_uid: r.get("tieba_uid"),
                        user_name: r.get("user_name"),
                        nick_name: r.get("nick_name"),
                    })
                    .collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT portrait, user_id, tieba_uid, user_name, nick_name \
                     FROM user_alias_history \
                     WHERE nick_name ILIKE $1 ESCAPE '\\' OR user_name ILIKE $1 ESCAPE '\\' OR portrait = $2 \
                        OR (tieba_uid > 0 AND CAST(tieba_uid AS TEXT) = $2) \
                     ORDER BY last_seen_at DESC LIMIT 50",
                )
                .bind(&like)
                .bind(trimmed)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .into_iter()
                    .map(|r| ObservedUserAlias {
                        portrait: r.get("portrait"),
                        user_id: r.get("user_id"),
                        tieba_uid: r.get("tieba_uid"),
                        user_name: r.get("user_name"),
                        nick_name: r.get("nick_name"),
                    })
                    .collect())
            }
        }
    }

    pub async fn search_aliases(&self, query: &str) -> Result<Vec<(String, String)>> {
        Ok(self
            .search_aliases_rich(query)
            .await?
            .into_iter()
            .map(|item| (item.portrait, item.nick_name))
            .collect())
    }

    pub async fn search_user_notes_by_keyword(&self, query: &str) -> Result<Vec<(String, String)>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let escaped = crate::automation_store::escape_like_pattern(trimmed);
        let like = format!("%{escaped}%");
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT portrait, alias FROM user_local_notes \
                     WHERE alias LIKE ?1 ESCAPE '\\' OR note LIKE ?1 ESCAPE '\\' OR tags_json LIKE ?1 ESCAPE '\\' LIMIT 20",
                )
                .bind(&like)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .into_iter()
                    .map(|r| (r.get("portrait"), r.get("alias")))
                    .collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT portrait, alias FROM user_local_notes \
                     WHERE alias ILIKE $1 ESCAPE '\\' OR note ILIKE $1 ESCAPE '\\' OR tags_json ILIKE $1 ESCAPE '\\' LIMIT 20",
                )
                .bind(&like)
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .into_iter()
                    .map(|r| (r.get("portrait"), r.get("alias")))
                    .collect())
            }
        }
    }


}
