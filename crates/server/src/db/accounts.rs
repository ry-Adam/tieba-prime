use super::helpers::*;
use super::*;

impl Store {
    // -------------------------------------------------------------------------
    // 1. accounts
    // -------------------------------------------------------------------------

    fn row_to_account_sqlite(
        &self,
        row: &sqlx::sqlite::SqliteRow,
    ) -> Result<AccountWithSecrets> {
        let bduss_enc: String = row.try_get("bduss_enc")?;
        let stoken_enc: Option<String> = row.try_get("stoken_enc")?;
        let bduss = self.cipher.decrypt(&bduss_enc)?;
        let stoken = self.cipher.decrypt_opt(stoken_enc.as_deref())?;
        let created_at = parse_dt(&row.try_get::<String, _>("created_at")?);
        let updated_at = parse_opt_dt(row.try_get::<Option<String>, _>("last_checked_at")?)
            .unwrap_or(created_at);
        let has_stoken = stoken.as_deref().is_some_and(|s| !s.is_empty());
        let account = Account {
            id: row.try_get("id")?,
            label: row.try_get("label")?,
            role: str_to_role(&row.try_get::<String, _>("role")?),
            portrait: row.try_get("portrait")?,
            user_id: row.try_get("user_id")?,
            tieba_uid: row.try_get("tieba_uid")?,
            user_name: row.try_get("user_name")?,
            nick_name: row.try_get("nick_name")?,
            avatar_url: row.try_get("avatar_url")?,
            is_svip: row.try_get::<i64, _>("is_svip")? != 0,
            max_block_days: row.try_get::<i64, _>("max_block_days")? as u32,
            has_stoken,
            health: str_to_health(&row.try_get::<String, _>("status")?),
            is_default: row.try_get::<i64, _>("is_default")? != 0,
            created_at,
            updated_at,
        };
        Ok(AccountWithSecrets {
            account,
            bduss,
            stoken,
        })
    }

    fn row_to_account_pg(&self, row: &sqlx::postgres::PgRow) -> Result<AccountWithSecrets> {
        let bduss_enc: String = row.try_get("bduss_enc")?;
        let stoken_enc: Option<String> = row.try_get("stoken_enc")?;
        let bduss = self.cipher.decrypt(&bduss_enc)?;
        let stoken = self.cipher.decrypt_opt(stoken_enc.as_deref())?;
        let created_at = parse_dt(&row.try_get::<String, _>("created_at")?);
        let updated_at = parse_opt_dt(row.try_get::<Option<String>, _>("last_checked_at")?)
            .unwrap_or(created_at);
        let has_stoken = stoken.as_deref().is_some_and(|s| !s.is_empty());
        let account = Account {
            id: row.try_get("id")?,
            label: row.try_get("label")?,
            role: str_to_role(&row.try_get::<String, _>("role")?),
            portrait: row.try_get("portrait")?,
            user_id: row.try_get("user_id")?,
            tieba_uid: row.try_get("tieba_uid")?,
            user_name: row.try_get("user_name")?,
            nick_name: row.try_get("nick_name")?,
            avatar_url: row.try_get("avatar_url")?,
            is_svip: row.try_get("is_svip")?,
            max_block_days: row.try_get::<i32, _>("max_block_days")? as u32,
            has_stoken,
            health: str_to_health(&row.try_get::<String, _>("status")?),
            is_default: row.try_get("is_default")?,
            created_at,
            updated_at,
        };
        Ok(AccountWithSecrets {
            account,
            bduss,
            stoken,
        })
    }

    pub async fn list_accounts(&self) -> Result<Vec<Account>> {
        let items = self.list_accounts_with_secrets().await?;
        Ok(items.into_iter().map(|x| x.account).collect())
    }

    pub async fn list_accounts_with_secrets(&self) -> Result<Vec<AccountWithSecrets>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT id, label, role, user_id, tieba_uid, user_name, nick_name, portrait, \
                     avatar_url, is_svip, max_block_days, status, is_default, bduss_enc, stoken_enc, \
                     last_checked_at, created_at FROM accounts ORDER BY is_default DESC, created_at ASC",
                )
                .fetch_all(pool)
                .await?;
                rows.iter().map(|r| self.row_to_account_sqlite(r)).collect()
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT id, label, role, user_id, tieba_uid, user_name, nick_name, portrait, \
                     avatar_url, is_svip, max_block_days, status, is_default, bduss_enc, stoken_enc, \
                     last_checked_at, created_at FROM accounts ORDER BY is_default DESC, created_at ASC",
                )
                .fetch_all(pool)
                .await?;
                rows.iter().map(|r| self.row_to_account_pg(r)).collect()
            }
        }
    }

    pub async fn get_account_with_secrets(&self, id: &str) -> Result<Option<AccountWithSecrets>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query(
                    "SELECT id, label, role, user_id, tieba_uid, user_name, nick_name, portrait, \
                     avatar_url, is_svip, max_block_days, status, is_default, bduss_enc, stoken_enc, \
                     last_checked_at, created_at FROM accounts WHERE id = ?1",
                )
                .bind(id)
                .fetch_optional(pool)
                .await?;
                row.as_ref().map(|r| self.row_to_account_sqlite(r)).transpose()
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query(
                    "SELECT id, label, role, user_id, tieba_uid, user_name, nick_name, portrait, \
                     avatar_url, is_svip, max_block_days, status, is_default, bduss_enc, stoken_enc, \
                     last_checked_at, created_at FROM accounts WHERE id = $1",
                )
                .bind(id)
                .fetch_optional(pool)
                .await?;
                row.as_ref().map(|r| self.row_to_account_pg(r)).transpose()
            }
        }
    }

    pub async fn upsert_account(
        &self,
        account: &Account,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<()> {
        let bduss_enc = self.cipher.encrypt(bduss)?;
        let stoken_enc = self.cipher.encrypt_opt(stoken)?;
        let role_s = role_to_str(account.role);
        let status_s = health_to_str(account.health);
        let checked_s = account.updated_at.to_rfc3339();
        let created_s = account.created_at.to_rfc3339();

        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                if account.is_default {
                    sqlx::query("UPDATE accounts SET is_default = 0 WHERE id != ?1 AND is_default = 1")
                        .bind(&account.id)
                        .execute(&mut *tx)
                        .await?;
                }
                sqlx::query(
                    "INSERT INTO accounts (id, label, role, user_id, tieba_uid, user_name, nick_name, \
                     portrait, avatar_url, is_svip, max_block_days, status, is_default, bduss_enc, \
                     stoken_enc, last_checked_at, created_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17) \
                     ON CONFLICT(id) DO UPDATE SET \
                     label=excluded.label, role=excluded.role, user_id=excluded.user_id, \
                     tieba_uid=excluded.tieba_uid, user_name=excluded.user_name, \
                     nick_name=excluded.nick_name, portrait=excluded.portrait, \
                     avatar_url=excluded.avatar_url, is_svip=excluded.is_svip, \
                     max_block_days=excluded.max_block_days, status=excluded.status, \
                     is_default=excluded.is_default, bduss_enc=excluded.bduss_enc, \
                     stoken_enc=excluded.stoken_enc, last_checked_at=excluded.last_checked_at",
                )
                .bind(&account.id)
                .bind(&account.label)
                .bind(role_s)
                .bind(account.user_id)
                .bind(account.tieba_uid)
                .bind(&account.user_name)
                .bind(&account.nick_name)
                .bind(&account.portrait)
                .bind(&account.avatar_url)
                .bind(i64::from(account.is_svip))
                .bind(i64::from(account.max_block_days))
                .bind(status_s)
                .bind(i64::from(account.is_default))
                .bind(&bduss_enc)
                .bind(&stoken_enc)
                .bind(&checked_s)
                .bind(&created_s)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                if account.is_default {
                    sqlx::query("UPDATE accounts SET is_default = FALSE WHERE id != $1 AND is_default = TRUE")
                        .bind(&account.id)
                        .execute(&mut *tx)
                        .await?;
                }
                sqlx::query(
                    "INSERT INTO accounts (id, label, role, user_id, tieba_uid, user_name, nick_name, \
                     portrait, avatar_url, is_svip, max_block_days, status, is_default, bduss_enc, \
                     stoken_enc, last_checked_at, created_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17) \
                     ON CONFLICT(id) DO UPDATE SET \
                     label=EXCLUDED.label, role=EXCLUDED.role, user_id=EXCLUDED.user_id, \
                     tieba_uid=EXCLUDED.tieba_uid, user_name=EXCLUDED.user_name, \
                     nick_name=EXCLUDED.nick_name, portrait=EXCLUDED.portrait, \
                     avatar_url=EXCLUDED.avatar_url, is_svip=EXCLUDED.is_svip, \
                     max_block_days=EXCLUDED.max_block_days, status=EXCLUDED.status, \
                     is_default=EXCLUDED.is_default, bduss_enc=EXCLUDED.bduss_enc, \
                     stoken_enc=EXCLUDED.stoken_enc, last_checked_at=EXCLUDED.last_checked_at",
                )
                .bind(&account.id)
                .bind(&account.label)
                .bind(role_s)
                .bind(account.user_id)
                .bind(account.tieba_uid)
                .bind(&account.user_name)
                .bind(&account.nick_name)
                .bind(&account.portrait)
                .bind(&account.avatar_url)
                .bind(account.is_svip)
                .bind(account.max_block_days as i32)
                .bind(status_s)
                .bind(account.is_default)
                .bind(&bduss_enc)
                .bind(&stoken_enc)
                .bind(&checked_s)
                .bind(&created_s)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
            }
        }
        Ok(())
    }

    /// 仅更新账号的超级会员标记与封禁天数上限（用于运行时自愈纠偏与后台静默同步）。
    pub async fn set_account_svip(&self, account_id: &str, is_svip: bool) -> Result<()> {
        let max_block_days: u32 = if is_svip { 90 } else { 10 };
        let checked_s = Utc::now().to_rfc3339();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "UPDATE accounts SET is_svip = ?1, max_block_days = ?2, last_checked_at = ?3 WHERE id = ?4",
                )
                .bind(i64::from(is_svip))
                .bind(i64::from(max_block_days))
                .bind(&checked_s)
                .bind(account_id)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "UPDATE accounts SET is_svip = $1, max_block_days = $2, last_checked_at = $3 WHERE id = $4",
                )
                .bind(is_svip)
                .bind(max_block_days as i32)
                .bind(&checked_s)
                .bind(account_id)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    /// 仅读取所有绑定账号的身份标识（portrait, user_id），不解密 BDUSS/STOKEN。
    /// 用于防自封/白名单保护校验，避免单个无关账号密文损坏导致整个校验被跳过。
    pub async fn list_account_identities(&self) -> Result<Vec<(String, i64)>> {
        match &self.backend {
            DbBackend::Sqlite(pool) => Ok(sqlx::query("SELECT portrait, user_id FROM accounts")
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| (r.get::<String, _>("portrait"), r.get::<i64, _>("user_id")))
                .collect()),
            DbBackend::Postgres(pool) => Ok(sqlx::query("SELECT portrait, user_id FROM accounts")
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| (r.get::<String, _>("portrait"), r.get::<i64, _>("user_id")))
                .collect()),
        }
    }

    pub async fn delete_account(&self, id: &str) -> Result<bool> {
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                sqlx::query("DELETE FROM sign_configs WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM sign_logs WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM message_snapshots WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM review_queue WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM loop_ban_tasks WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM batch_ban_jobs WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM thread_bump_tasks WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM bookmarks WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM read_history WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query(
                    "DELETE FROM assistant_memories WHERE source_session_id IN (SELECT session_id FROM assistant_sessions WHERE account_id = ?1)",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "DELETE FROM assistant_messages WHERE session_id IN (SELECT session_id FROM assistant_sessions WHERE account_id = ?1)",
                )
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM assistant_sessions WHERE account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE forums SET managed_by_account_id = NULL WHERE managed_by_account_id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                let rows = sqlx::query("DELETE FROM accounts WHERE id = ?1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                tx.commit().await?;
                rows
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                sqlx::query("DELETE FROM sign_configs WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM sign_logs WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM message_snapshots WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM review_queue WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM loop_ban_tasks WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM batch_ban_jobs WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM thread_bump_tasks WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM bookmarks WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM read_history WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query(
                    "DELETE FROM assistant_memories WHERE source_session_id IN (SELECT session_id FROM assistant_sessions WHERE account_id = $1)",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "DELETE FROM assistant_messages WHERE session_id IN (SELECT session_id FROM assistant_sessions WHERE account_id = $1)",
                )
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM assistant_sessions WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE forums SET managed_by_account_id = NULL WHERE managed_by_account_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                let rows = sqlx::query("DELETE FROM accounts WHERE id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                tx.commit().await?;
                rows
            }
        };
        Ok(affected > 0)
    }


}
