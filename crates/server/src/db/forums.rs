use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 2. forums
    // -------------------------------------------------------------------------

    pub async fn list_forums(&self) -> Result<Vec<Forum>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT fid, fname, avatar_url, slogan, member_num, post_num, thread_num, nav_tabs_json, user_role, mod_check_status, \
                     managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, updated_at \
                     FROM forums ORDER BY \
                     CASE WHEN user_role != 'none' AND mod_check_status = 'confirmed' THEN 0 ELSE 1 END ASC, \
                     is_pinned DESC, fid ASC",
                )
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| {
                        let nav_tabs_raw: String = r.get("nav_tabs_json");
                        let nav_tabs: Vec<ForumNavTab> =
                            serde_json::from_str(&nav_tabs_raw).unwrap_or_default();
                        Forum {
                            fid: r.get("fid"),
                            fname: r.get("fname"),
                            avatar_url: r.get("avatar_url"),
                            slogan: r.get("slogan"),
                            member_num: r.get("member_num"),
                            post_num: r.get("post_num"),
                            thread_num: r.get("thread_num"),
                            nav_tabs,
                            bawu_role: str_to_bawu(&r.get::<String, _>("user_role")),
                            mod_check_status: str_to_mod_check(
                                &r.get::<String, _>("mod_check_status"),
                            ),
                            managed_by_account_id: r.get("managed_by_account_id"),
                            is_pinned: r.get::<i64, _>("is_pinned") != 0,
                            patrol_enabled: r.get::<i64, _>("patrol_enabled") != 0,
                            active_preset_id: r.get("active_preset_id"),
                            updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                        }
                    })
                    .collect())
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT fid, fname, avatar_url, slogan, member_num, post_num, thread_num, nav_tabs_json, user_role, mod_check_status, \
                     managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, updated_at \
                     FROM forums ORDER BY \
                     CASE WHEN user_role != 'none' AND mod_check_status = 'confirmed' THEN 0 ELSE 1 END ASC, \
                     is_pinned DESC, fid ASC",
                )
                .fetch_all(pool)
                .await?;
                Ok(rows
                    .iter()
                    .map(|r| {
                        let nav_tabs_raw: String = r.get("nav_tabs_json");
                        let nav_tabs: Vec<ForumNavTab> =
                            serde_json::from_str(&nav_tabs_raw).unwrap_or_default();
                        Forum {
                            fid: r.get("fid"),
                            fname: r.get("fname"),
                            avatar_url: r.get("avatar_url"),
                            slogan: r.get("slogan"),
                            member_num: r.get("member_num"),
                            post_num: r.get("post_num"),
                            thread_num: r.get("thread_num"),
                            nav_tabs,
                            bawu_role: str_to_bawu(&r.get::<String, _>("user_role")),
                            mod_check_status: str_to_mod_check(
                                &r.get::<String, _>("mod_check_status"),
                            ),
                            managed_by_account_id: r.get("managed_by_account_id"),
                            is_pinned: r.get("is_pinned"),
                            patrol_enabled: r.get("patrol_enabled"),
                            active_preset_id: r.get("active_preset_id"),
                            updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                        }
                    })
                    .collect())
            }
        }
    }

    pub async fn get_forum(&self, fid: i64) -> Result<Option<Forum>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query(
                    "SELECT fid, fname, avatar_url, slogan, member_num, post_num, thread_num, nav_tabs_json, user_role, mod_check_status, \
                     managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, updated_at \
                     FROM forums WHERE fid = ?1",
                )
                .bind(fid)
                .fetch_optional(pool)
                .await?;
                Ok(row.map(|r| {
                    let nav_tabs_raw: String = r.get("nav_tabs_json");
                    let nav_tabs: Vec<ForumNavTab> =
                        serde_json::from_str(&nav_tabs_raw).unwrap_or_default();
                    Forum {
                        fid: r.get("fid"),
                        fname: r.get("fname"),
                        avatar_url: r.get("avatar_url"),
                        slogan: r.get("slogan"),
                        member_num: r.get("member_num"),
                        post_num: r.get("post_num"),
                        thread_num: r.get("thread_num"),
                        nav_tabs,
                        bawu_role: str_to_bawu(&r.get::<String, _>("user_role")),
                        mod_check_status: str_to_mod_check(
                            &r.get::<String, _>("mod_check_status"),
                        ),
                        managed_by_account_id: r.get("managed_by_account_id"),
                        is_pinned: r.get::<i64, _>("is_pinned") != 0,
                        patrol_enabled: r.get::<i64, _>("patrol_enabled") != 0,
                        active_preset_id: r.get("active_preset_id"),
                        updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                    }
                }))
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query(
                    "SELECT fid, fname, avatar_url, slogan, member_num, post_num, thread_num, nav_tabs_json, user_role, mod_check_status, \
                     managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, updated_at \
                     FROM forums WHERE fid = $1",
                )
                .bind(fid)
                .fetch_optional(pool)
                .await?;
                Ok(row.map(|r| {
                    let nav_tabs_raw: String = r.get("nav_tabs_json");
                    let nav_tabs: Vec<ForumNavTab> =
                        serde_json::from_str(&nav_tabs_raw).unwrap_or_default();
                    Forum {
                        fid: r.get("fid"),
                        fname: r.get("fname"),
                        avatar_url: r.get("avatar_url"),
                        slogan: r.get("slogan"),
                        member_num: r.get("member_num"),
                        post_num: r.get("post_num"),
                        thread_num: r.get("thread_num"),
                        nav_tabs,
                        bawu_role: str_to_bawu(&r.get::<String, _>("user_role")),
                        mod_check_status: str_to_mod_check(
                            &r.get::<String, _>("mod_check_status"),
                        ),
                        managed_by_account_id: r.get("managed_by_account_id"),
                        is_pinned: r.get("is_pinned"),
                        patrol_enabled: r.get("patrol_enabled"),
                        active_preset_id: r.get("active_preset_id"),
                        updated_at: parse_dt(&r.get::<String, _>("updated_at")),
                    }
                }))
            }
        }
    }

    pub async fn upsert_forum(&self, forum: &Forum) -> Result<()> {
        let role_s = bawu_to_str(forum.bawu_role);
        let updated_s = forum.updated_at.to_rfc3339();
        let nav_tabs_json =
            serde_json::to_string(&forum.nav_tabs).unwrap_or_else(|_| "[]".to_string());
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO forums (fid, fname, avatar_url, slogan, member_num, post_num, thread_num, nav_tabs_json, \
                     user_role, managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, updated_at, mod_check_status) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15) \
                     ON CONFLICT(fid) DO UPDATE SET \
                     fname=excluded.fname, avatar_url=excluded.avatar_url, slogan=excluded.slogan, \
                     member_num=CASE WHEN excluded.member_num > 0 THEN excluded.member_num ELSE forums.member_num END, \
                     post_num=CASE WHEN excluded.post_num > 0 THEN excluded.post_num ELSE forums.post_num END, \
                     thread_num=CASE WHEN excluded.thread_num > 0 THEN excluded.thread_num ELSE forums.thread_num END, \
                     nav_tabs_json=CASE WHEN excluded.nav_tabs_json <> '[]' THEN excluded.nav_tabs_json ELSE forums.nav_tabs_json END, \
                     user_role=excluded.user_role, managed_by_account_id=excluded.managed_by_account_id, \
                     is_pinned=excluded.is_pinned, patrol_enabled=excluded.patrol_enabled, \
                     active_preset_id=excluded.active_preset_id, updated_at=excluded.updated_at, \
                     mod_check_status=excluded.mod_check_status",
                )
                .bind(forum.fid)
                .bind(&forum.fname)
                .bind(&forum.avatar_url)
                .bind(&forum.slogan)
                .bind(forum.member_num)
                .bind(forum.post_num)
                .bind(forum.thread_num)
                .bind(&nav_tabs_json)
                .bind(role_s)
                .bind(&forum.managed_by_account_id)
                .bind(i64::from(forum.is_pinned))
                .bind(i64::from(forum.patrol_enabled))
                .bind(&forum.active_preset_id)
                .bind(&updated_s)
                .bind(mod_check_to_str(forum.mod_check_status))
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO forums (fid, fname, avatar_url, slogan, member_num, post_num, thread_num, nav_tabs_json, \
                     user_role, managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, updated_at, mod_check_status) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15) \
                     ON CONFLICT(fid) DO UPDATE SET \
                     fname=EXCLUDED.fname, avatar_url=EXCLUDED.avatar_url, slogan=EXCLUDED.slogan, \
                     member_num=CASE WHEN EXCLUDED.member_num > 0 THEN EXCLUDED.member_num ELSE forums.member_num END, \
                     post_num=CASE WHEN EXCLUDED.post_num > 0 THEN EXCLUDED.post_num ELSE forums.post_num END, \
                     thread_num=CASE WHEN EXCLUDED.thread_num > 0 THEN EXCLUDED.thread_num ELSE forums.thread_num END, \
                     nav_tabs_json=CASE WHEN EXCLUDED.nav_tabs_json <> '[]' THEN EXCLUDED.nav_tabs_json ELSE forums.nav_tabs_json END, \
                     user_role=EXCLUDED.user_role, managed_by_account_id=EXCLUDED.managed_by_account_id, \
                     is_pinned=EXCLUDED.is_pinned, patrol_enabled=EXCLUDED.patrol_enabled, \
                     active_preset_id=EXCLUDED.active_preset_id, updated_at=EXCLUDED.updated_at, \
                     mod_check_status=EXCLUDED.mod_check_status",
                )
                .bind(forum.fid)
                .bind(&forum.fname)
                .bind(&forum.avatar_url)
                .bind(&forum.slogan)
                .bind(forum.member_num)
                .bind(forum.post_num)
                .bind(forum.thread_num)
                .bind(&nav_tabs_json)
                .bind(role_s)
                .bind(&forum.managed_by_account_id)
                .bind(forum.is_pinned)
                .bind(forum.patrol_enabled)
                .bind(&forum.active_preset_id)
                .bind(&updated_s)
                .bind(mod_check_to_str(forum.mod_check_status))
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    /// 自动导入用：仅在本地尚无该吧时写入，绝不覆盖用户已有的置顶、巡检等设置
    pub async fn insert_forum_if_absent(&self, forum: &Forum) -> Result<bool> {
        let sql = |p: &str| {
            let marks: Vec<String> = (1..=13).map(|i| format!("{p}{i}")).collect();
            format!(
                "INSERT INTO forums (fid, fname, avatar_url, slogan, member_num, post_num, \
                 user_role, managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, \
                 updated_at, mod_check_status) VALUES ({}) ON CONFLICT(fid) DO NOTHING",
                marks.join(",")
            )
        };
        let role_s = bawu_to_str(forum.bawu_role);
        let updated_s = forum.updated_at.to_rfc3339();
        let status_s = mod_check_to_str(forum.mod_check_status);
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => sqlx::query(&sql("?"))
                .bind(forum.fid)
                .bind(&forum.fname)
                .bind(&forum.avatar_url)
                .bind(&forum.slogan)
                .bind(forum.member_num)
                .bind(forum.post_num)
                .bind(role_s)
                .bind(&forum.managed_by_account_id)
                .bind(i64::from(forum.is_pinned))
                .bind(i64::from(forum.patrol_enabled))
                .bind(&forum.active_preset_id)
                .bind(&updated_s)
                .bind(status_s)
                .execute(pool)
                .await?
                .rows_affected(),
            DbBackend::Postgres(pool) => sqlx::query(&sql("$"))
                .bind(forum.fid)
                .bind(&forum.fname)
                .bind(&forum.avatar_url)
                .bind(&forum.slogan)
                .bind(forum.member_num)
                .bind(forum.post_num)
                .bind(role_s)
                .bind(&forum.managed_by_account_id)
                .bind(forum.is_pinned)
                .bind(forum.patrol_enabled)
                .bind(&forum.active_preset_id)
                .bind(&updated_s)
                .bind(status_s)
                .execute(pool)
                .await?
                .rows_affected(),
        };
        Ok(affected > 0)
    }

    /// 批量自动导入关注贴吧（单事务提交，避免 175 吧逐条写库锁死 SQLite）
    pub async fn insert_forums_if_absent_batch(&self, forums: &[Forum]) -> Result<usize> {
        if forums.is_empty() {
            return Ok(0);
        }
        let mut inserted = 0usize;
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                for forum in forums {
                    let role_s = bawu_to_str(forum.bawu_role);
                    let updated_s = forum.updated_at.to_rfc3339();
                    let status_s = mod_check_to_str(forum.mod_check_status);
                    let rows = sqlx::query(
                        "INSERT INTO forums (fid, fname, avatar_url, slogan, member_num, post_num, \
                         user_role, managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, \
                         updated_at, mod_check_status) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) \
                         ON CONFLICT(fid) DO NOTHING",
                    )
                    .bind(forum.fid)
                    .bind(&forum.fname)
                    .bind(&forum.avatar_url)
                    .bind(&forum.slogan)
                    .bind(forum.member_num)
                    .bind(forum.post_num)
                    .bind(role_s)
                    .bind(&forum.managed_by_account_id)
                    .bind(i64::from(forum.is_pinned))
                    .bind(i64::from(forum.patrol_enabled))
                    .bind(&forum.active_preset_id)
                    .bind(&updated_s)
                    .bind(status_s)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                    if rows > 0 {
                        inserted += 1;
                    }
                }
                tx.commit().await?;
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                for forum in forums {
                    let role_s = bawu_to_str(forum.bawu_role);
                    let updated_s = forum.updated_at.to_rfc3339();
                    let status_s = mod_check_to_str(forum.mod_check_status);
                    let rows = sqlx::query(
                        "INSERT INTO forums (fid, fname, avatar_url, slogan, member_num, post_num, \
                         user_role, managed_by_account_id, is_pinned, patrol_enabled, active_preset_id, \
                         updated_at, mod_check_status) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) \
                         ON CONFLICT(fid) DO NOTHING",
                    )
                    .bind(forum.fid)
                    .bind(&forum.fname)
                    .bind(&forum.avatar_url)
                    .bind(&forum.slogan)
                    .bind(forum.member_num)
                    .bind(forum.post_num)
                    .bind(role_s)
                    .bind(&forum.managed_by_account_id)
                    .bind(forum.is_pinned)
                    .bind(forum.patrol_enabled)
                    .bind(&forum.active_preset_id)
                    .bind(&updated_s)
                    .bind(status_s)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                    if rows > 0 {
                        inserted += 1;
                    }
                }
                tx.commit().await?;
            }
        }
        Ok(inserted)
    }

    /// 写入一次吧务身份核对结果。`confirmed = None` 表示核对失败：只标记状态未知，保留已有身份。
    pub async fn record_mod_check(
        &self,
        fid: i64,
        confirmed: Option<(BawuRole, Option<&str>)>,
    ) -> Result<()> {
        match (&self.backend, confirmed) {
            (DbBackend::Sqlite(pool), Some((role, owner))) => {
                sqlx::query(
                    "UPDATE forums SET user_role = ?1, managed_by_account_id = ?2, \
                     mod_check_status = 'confirmed' WHERE fid = ?3",
                )
                .bind(bawu_to_str(role))
                .bind(owner)
                .bind(fid)
                .execute(pool)
                .await?;
            }
            (DbBackend::Postgres(pool), Some((role, owner))) => {
                sqlx::query(
                    "UPDATE forums SET user_role = $1, managed_by_account_id = $2, \
                     mod_check_status = 'confirmed' WHERE fid = $3",
                )
                .bind(bawu_to_str(role))
                .bind(owner)
                .bind(fid)
                .execute(pool)
                .await?;
            }
            (DbBackend::Sqlite(pool), None) => {
                sqlx::query("UPDATE forums SET mod_check_status = 'unknown' WHERE fid = ?1")
                    .bind(fid)
                    .execute(pool)
                    .await?;
            }
            (DbBackend::Postgres(pool), None) => {
                sqlx::query("UPDATE forums SET mod_check_status = 'unknown' WHERE fid = $1")
                    .bind(fid)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn get_patrol_cursor(&self, fid: i64) -> Result<Option<i64>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query("SELECT last_patrol_cursor_tid FROM forums WHERE fid = ?1")
                    .bind(fid)
                    .fetch_optional(pool)
                    .await?;
                Ok(row.and_then(|r| r.try_get::<Option<i64>, _>("last_patrol_cursor_tid").ok().flatten()))
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query("SELECT last_patrol_cursor_tid FROM forums WHERE fid = $1")
                    .bind(fid)
                    .fetch_optional(pool)
                    .await?;
                Ok(row.and_then(|r| r.try_get::<Option<i64>, _>("last_patrol_cursor_tid").ok().flatten()))
            }
        }
    }

    pub async fn set_patrol_cursor(&self, fid: i64, cursor_tid: i64) -> Result<()> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("UPDATE forums SET last_patrol_cursor_tid = ?1 WHERE fid = ?2")
                    .bind(cursor_tid)
                    .bind(fid)
                    .execute(pool)
                    .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("UPDATE forums SET last_patrol_cursor_tid = $1 WHERE fid = $2")
                    .bind(cursor_tid)
                    .bind(fid)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn delete_forum(&self, fid: i64) -> Result<bool> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("DELETE FROM forums WHERE fid = ?1")
                    .bind(fid)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("DELETE FROM forums WHERE fid = $1")
                    .bind(fid)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected > 0)
    }


    // -------------------------------------------------------------------------
    // 19. forums.patrol_interval_secs
    // -------------------------------------------------------------------------

    pub async fn get_forum_patrol_interval(&self, fid: i64) -> Result<u64> {
        let raw: Option<i64> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("SELECT patrol_interval_secs FROM forums WHERE fid = ?1")
                    .bind(fid)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.get("patrol_interval_secs"))
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("SELECT patrol_interval_secs FROM forums WHERE fid = $1")
                    .bind(fid)
                    .fetch_optional(pool)
                    .await?
                    .map(|r| r.get::<i32, _>("patrol_interval_secs") as i64)
            }
        };
        Ok(raw.unwrap_or(180).clamp(60, 3600) as u64)
    }

    pub async fn set_forum_patrol_interval(&self, fid: i64, secs: u64) -> Result<()> {
        let clamped = secs.clamp(60, 3600) as i32;
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query("UPDATE forums SET patrol_interval_secs = ?1 WHERE fid = ?2")
                    .bind(clamped as i64)
                    .bind(fid)
                    .execute(pool)
                    .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query("UPDATE forums SET patrol_interval_secs = $1 WHERE fid = $2")
                    .bind(clamped)
                    .bind(fid)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn list_forum_patrol_intervals(&self) -> Result<HashMap<i64, u64>> {
        let mut map = HashMap::new();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query("SELECT fid, patrol_interval_secs FROM forums")
                    .fetch_all(pool)
                    .await?;
                for r in rows {
                    let fid: i64 = r.get("fid");
                    let secs: i64 = r.get("patrol_interval_secs");
                    map.insert(fid, secs.clamp(60, 3600) as u64);
                }
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query("SELECT fid, patrol_interval_secs FROM forums")
                    .fetch_all(pool)
                    .await?;
                for r in rows {
                    let fid: i64 = r.get("fid");
                    let secs: i32 = r.get("patrol_interval_secs");
                    map.insert(fid, (secs as i64).clamp(60, 3600) as u64);
                }
            }
        }
        Ok(map)
    }


}
