use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::{ColumnIndex, Decode, Row, Type};
use tieba_prime_domain::{
    ArchivedThreadSummary, AuthorBrief, ContentSnapshot, DisplayMode, OfflineThreadDetail,
    PostItem, ThreadDetail, ThreadSearchResultItem, ThreadSummary,
};

use crate::db::{DbBackend, Store};

use super::parse_dt_or_now;

const FTS5_BACKFILL_FLAG_KEY: &str = "fts5_archive_backfilled_v1";

/// 严格校验并清洗 FTS5 查询串：
/// - 裁剪至 <= 128 字符，去掉控制字符；
/// - 过滤 FTS 保留运算符（`AND`/`OR`/`NOT`/`NEAR`）与危险标点；
/// - 最多保留 8 个分词；
/// - 返回 `(expr_or_terms, use_fts)`：全部词长 >= 3 时走 `trigram` FTS5（双引号严格包裹且转义 `"` → `""`）；
///   任一词长 < 3（如 1–2 字中文词）时返回 `use_fts = false`，由调用方走参数化 `LIKE` 匹配确保召回。
pub fn sanitize_fts5_query(raw: &str) -> Option<(Vec<String>, bool)> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    let tokens: Vec<String> = cleaned
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\'' | '*' | ':' | '(' | ')' | '^' | '-' | '+' | '{' | '}' | '[' | ']' | '~' | ';' | '\\' | '/'
                )
        })
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .filter(|t| {
            !matches!(
                t.to_ascii_uppercase().as_str(),
                "AND" | "OR" | "NOT" | "NEAR"
            )
        })
        .take(8)
        .map(ToOwned::to_owned)
        .collect();
    if tokens.is_empty() {
        return None;
    }
    let all_trigram_ready = tokens.iter().all(|t| t.chars().count() >= 3);
    Some((tokens, all_trigram_ready))
}

/// 将清洗后的分词构造为绝对安全的 FTS5 MATCH 表达式（每词严格双引号包裹）。
pub fn build_fts5_match_expr(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn escape_like_pattern(term: &str) -> String {
    term.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}


fn row_archive_summary<R>(row: &R) -> Option<ArchivedThreadSummary>
where
    R: Row,
    for<'a> &'a str: ColumnIndex<R>,
    for<'a> i64: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> i32: Decode<'a, R::Database> + Type<R::Database>,
    for<'a> String: Decode<'a, R::Database> + Type<R::Database>,
{
    let post_count = row
        .try_get::<i64, _>("post_count")
        .ok()
        .or_else(|| row.try_get::<i32, _>("post_count").ok().map(i64::from))
        .unwrap_or(0)
        .max(0) as u32;
    let last_synced_page = row
        .try_get::<i64, _>("last_synced_page")
        .ok()
        .or_else(|| row.try_get::<i32, _>("last_synced_page").ok().map(i64::from))
        .unwrap_or(1)
        .max(1) as u32;
    Some(ArchivedThreadSummary {
        tid: row.try_get("tid").ok()?,
        fid: row.try_get("fid").ok()?,
        fname: row.try_get("fname").ok()?,
        title: row.try_get("title").ok()?,
        author_name: row.try_get("author_name").unwrap_or_default(),
        post_count,
        last_synced_floor: row.try_get("last_synced_floor").unwrap_or(0),
        last_synced_page,
        last_synced_at: parse_dt_or_now(&row.try_get::<String, _>("last_synced_at").unwrap_or_default()),
    })
}

impl Store {
    /// 启动迁移后一次性把既有 `user_post_archive` 记录回填至 SQLite FTS5 虚表。
    pub async fn ensure_fts5_backfilled(&self) -> Result<()> {
        let DbBackend::Sqlite(pool) = &self.backend else {
            return Ok(());
        };
        if self
            .get_system_setting(FTS5_BACKFILL_FLAG_KEY)
            .await?
            .is_some()
        {
            return Ok(());
        }
        sqlx::query("INSERT INTO user_post_archive_fts(user_post_archive_fts) VALUES('rebuild')")
            .execute(pool)
            .await?;
        self.set_system_setting(FTS5_BACKFILL_FLAG_KEY, &serde_json::json!({ "done": true }))
            .await?;
        Ok(())
    }


    // -------------------------------------------------------------------------
    // archive_sync_state & 离线回读 & FTS5 全文检索
    // -------------------------------------------------------------------------

    pub async fn get_archive_sync_state(&self, tid: i64) -> Result<Option<ArchivedThreadSummary>> {
        let out = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let row = sqlx::query("SELECT * FROM archive_sync_state WHERE tid = ?1")
                    .bind(tid)
                    .fetch_optional(pool)
                    .await?;
                row.as_ref().and_then(row_archive_summary)
            }
            DbBackend::Postgres(pool) => {
                let row = sqlx::query("SELECT * FROM archive_sync_state WHERE tid = $1")
                    .bind(tid)
                    .fetch_optional(pool)
                    .await?;
                row.as_ref().and_then(row_archive_summary)
            }
        };
        Ok(out)
    }

    /// Round 9 性能点 4：单事务批量写入整批楼层归档记录，避免逐楼层独立提交。
    pub async fn upsert_archived_posts_batch(
        &self,
        items: &[(ContentSnapshot, i64, String)],
    ) -> Result<usize> {
        if items.is_empty() {
            return Ok(0);
        }
        let captured_s = Utc::now().to_rfc3339();
        let mut written = 0usize;
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                for (snap, create_time, ip_location) in items {
                    if snap.portrait.is_empty() {
                        continue;
                    }
                    let archive_id =
                        format!("{}:{}:{}", snap.fid, snap.tid, snap.pid.unwrap_or(0));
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
                    .bind(*create_time)
                    .bind(&snap.author_name)
                    .bind(ip_location)
                    .bind(&snap.source)
                    .bind(&captured_s)
                    .execute(&mut *tx)
                    .await?;
                    written += 1;
                }
                tx.commit().await?;
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                for (snap, create_time, ip_location) in items {
                    if snap.portrait.is_empty() {
                        continue;
                    }
                    let archive_id =
                        format!("{}:{}:{}", snap.fid, snap.tid, snap.pid.unwrap_or(0));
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
                    .bind(*create_time)
                    .bind(&snap.author_name)
                    .bind(ip_location)
                    .bind(&snap.source)
                    .bind(&captured_s)
                    .execute(&mut *tx)
                    .await?;
                    written += 1;
                }
                tx.commit().await?;
            }
        }
        Ok(written)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_archive_sync_state(
        &self,
        tid: i64,
        fid: i64,
        fname: &str,
        title: &str,
        author_name: &str,
        last_synced_floor: i64,
        last_synced_page: u32,
        last_synced_at: DateTime<Utc>,
    ) -> Result<()> {
        if tid <= 0 {
            return Ok(());
        }
        let synced_s = last_synced_at.to_rfc3339();
        let post_count: i64 = match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query_scalar("SELECT COUNT(*) FROM user_post_archive WHERE tid = ?1")
                    .bind(tid)
                    .fetch_one(pool)
                    .await?
            }
            DbBackend::Postgres(pool) => {
                sqlx::query_scalar("SELECT COUNT(*) FROM user_post_archive WHERE tid = $1")
                    .bind(tid)
                    .fetch_one(pool)
                    .await?
            }
        };
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO archive_sync_state \
                     (tid, fid, fname, title, author_name, post_count, last_synced_floor, last_synced_page, last_synced_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) \
                     ON CONFLICT(tid) DO UPDATE SET \
                     fid = CASE WHEN excluded.fid > 0 THEN excluded.fid ELSE archive_sync_state.fid END, \
                     fname = CASE WHEN excluded.fname != '' THEN excluded.fname ELSE archive_sync_state.fname END, \
                     title = CASE WHEN excluded.title != '' THEN excluded.title ELSE archive_sync_state.title END, \
                     author_name = CASE WHEN excluded.author_name != '' THEN excluded.author_name ELSE archive_sync_state.author_name END, \
                     post_count = MAX(archive_sync_state.post_count, excluded.post_count), \
                     last_synced_floor = MAX(archive_sync_state.last_synced_floor, excluded.last_synced_floor), \
                     last_synced_page = MAX(archive_sync_state.last_synced_page, excluded.last_synced_page), \
                     last_synced_at = excluded.last_synced_at",
                )
                .bind(tid)
                .bind(fid)
                .bind(fname)
                .bind(title)
                .bind(author_name)
                .bind(post_count)
                .bind(last_synced_floor)
                .bind(i64::from(last_synced_page.max(1)))
                .bind(&synced_s)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO archive_sync_state \
                     (tid, fid, fname, title, author_name, post_count, last_synced_floor, last_synced_page, last_synced_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) \
                     ON CONFLICT(tid) DO UPDATE SET \
                     fid = CASE WHEN EXCLUDED.fid > 0 THEN EXCLUDED.fid ELSE archive_sync_state.fid END, \
                     fname = CASE WHEN EXCLUDED.fname != '' THEN EXCLUDED.fname ELSE archive_sync_state.fname END, \
                     title = CASE WHEN EXCLUDED.title != '' THEN EXCLUDED.title ELSE archive_sync_state.title END, \
                     author_name = CASE WHEN EXCLUDED.author_name != '' THEN EXCLUDED.author_name ELSE archive_sync_state.author_name END, \
                     post_count = GREATEST(archive_sync_state.post_count, EXCLUDED.post_count), \
                     last_synced_floor = GREATEST(archive_sync_state.last_synced_floor, EXCLUDED.last_synced_floor), \
                     last_synced_page = GREATEST(archive_sync_state.last_synced_page, EXCLUDED.last_synced_page), \
                     last_synced_at = EXCLUDED.last_synced_at",
                )
                .bind(tid)
                .bind(fid)
                .bind(fname)
                .bind(title)
                .bind(author_name)
                .bind(post_count as i32)
                .bind(last_synced_floor)
                .bind(last_synced_page.max(1) as i32)
                .bind(&synced_s)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn list_archived_threads(
        &self,
        fid: Option<i64>,
        q: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ArchivedThreadSummary>> {
        let lim = limit.clamp(1, 200);
        let q_norm = q.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
        let mut items: Vec<ArchivedThreadSummary> = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT * FROM archive_sync_state ORDER BY last_synced_at DESC LIMIT 500",
                )
                .fetch_all(pool)
                .await?;
                rows.iter().filter_map(row_archive_summary).collect()
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT * FROM archive_sync_state ORDER BY last_synced_at DESC LIMIT 500",
                )
                .fetch_all(pool)
                .await?;
                rows.iter().filter_map(row_archive_summary).collect()
            }
        };
        items.retain(|it| {
            let fid_ok = fid.filter(|f| *f > 0).is_none_or(|f| it.fid == f);
            let q_ok = q_norm.as_deref().is_none_or(|needle| {
                it.title.to_lowercase().contains(needle)
                    || it.fname.to_lowercase().contains(needle)
                    || it.author_name.to_lowercase().contains(needle)
            });
            fid_ok && q_ok
        });
        items.truncate(lim as usize);
        Ok(items)
    }

    /// 纯本地重构离线帖子详情（零上游网络请求）。
    pub async fn load_offline_thread_detail(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
    ) -> Result<Option<OfflineThreadDetail>> {
        type RawArchiveRow = (
            i64,
            String,
            i64,
            String,
            Option<i64>,
            i64,
            String,
            String,
            i64,
            String,
            String,
        );
        let sync_state = self.get_archive_sync_state(tid).await?;
        let mut raw_posts: Vec<RawArchiveRow> =
            match &self.backend {
                DbBackend::Sqlite(pool) => {
                    let rows = sqlx::query(
                        "SELECT fid, fname, tid, portrait, pid, COALESCE(floor, 0) AS floor_n, title, content, create_time, nick_name, ip_location \
                         FROM user_post_archive WHERE tid = ?1 AND (cid IS NULL OR cid = 0) \
                         ORDER BY COALESCE(floor, 0) ASC, create_time ASC",
                    )
                    .bind(tid)
                    .fetch_all(pool)
                    .await?;
                    rows.iter()
                        .map(|r| {
                            (
                                r.try_get("fid").unwrap_or(0),
                                r.try_get("fname").unwrap_or_default(),
                                r.try_get("tid").unwrap_or(0),
                                r.try_get("portrait").unwrap_or_default(),
                                r.try_get("pid").ok().flatten(),
                                r.try_get("floor_n").unwrap_or(0),
                                r.try_get("title").unwrap_or_default(),
                                r.try_get("content").unwrap_or_default(),
                                r.try_get("create_time").unwrap_or(0),
                                r.try_get("nick_name").unwrap_or_default(),
                                r.try_get("ip_location").unwrap_or_default(),
                            )
                        })
                        .collect()
                }
                DbBackend::Postgres(pool) => {
                    let rows = sqlx::query(
                        "SELECT fid, fname, tid, portrait, pid, COALESCE(floor, 0) AS floor_n, title, content, create_time, nick_name, ip_location \
                         FROM user_post_archive WHERE tid = $1 AND (cid IS NULL OR cid = 0) \
                         ORDER BY COALESCE(floor, 0) ASC, create_time ASC",
                    )
                    .bind(tid)
                    .fetch_all(pool)
                    .await?;
                    rows.iter()
                        .map(|r| {
                            (
                                r.try_get("fid").unwrap_or(0),
                                r.try_get("fname").unwrap_or_default(),
                                r.try_get("tid").unwrap_or(0),
                                r.try_get("portrait").unwrap_or_default(),
                                r.try_get("pid").ok().flatten(),
                                r.try_get("floor_n").unwrap_or(0),
                                r.try_get("title").unwrap_or_default(),
                                r.try_get("content").unwrap_or_default(),
                                r.try_get("create_time").unwrap_or(0),
                                r.try_get("nick_name").unwrap_or_default(),
                                r.try_get("ip_location").unwrap_or_default(),
                            )
                        })
                        .collect()
                }
            };
        if raw_posts.is_empty() && sync_state.is_none() {
            return Ok(None);
        }
        // 按 floor/pid 去重，避免楼层 1 既有摘要又有正文时出现重复条目
        let mut seen_pids = std::collections::HashSet::new();
        raw_posts.retain(|p| match p.4 {
            Some(pid) if pid > 0 => seen_pids.insert(pid),
            _ => true,
        });
        let lz_portrait = raw_posts
            .first()
            .map(|p| p.3.clone())
            .unwrap_or_default();
        let all_posts: Vec<PostItem> = raw_posts
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                let floor = if p.5 > 0 { p.5 } else { (idx + 1) as i64 };
                let is_lz = !lz_portrait.is_empty() && p.3 == lz_portrait;
                PostItem {
                    pid: p.4.unwrap_or(floor),
                    tid: p.2,
                    fid: p.0,
                    floor,
                    author: AuthorBrief {
                        portrait: p.3.clone(),
                        user_id: 0,
                        tieba_uid: 0,
                        user_name: p.9.clone(),
                        nick_name: p.9.clone(),
                        avatar_url: String::new(),
                        level: 0,
                        ip_location: p.10.clone(),
                        is_bawu: false,
                        local_note: None,
                    },
                    content: p.7.clone(),
                    images: Vec::new(),
                    videos: Vec::new(),
                    create_time: p.8,
                    agree_num: 0,
                    sub_comment_num: 0,
                    comments: Vec::new(),
                    is_thread_author: is_lz,
                    badges: Vec::new(),
                    display_mode: DisplayMode::Normal,
                }
            })
            .filter(|post| !lz_only || post.is_thread_author)
            .collect();

        let page_num = page.max(1);
        let page_size = 30usize;
        let total_pages = all_posts.len().div_ceil(page_size).max(1) as u32;
        let start = ((page_num - 1) as usize).saturating_mul(page_size);
        let posts: Vec<PostItem> = all_posts
            .into_iter()
            .skip(start)
            .take(page_size)
            .collect();

        let first = raw_posts.first();
        let fid = sync_state
            .as_ref()
            .map(|s| s.fid)
            .or_else(|| first.map(|p| p.0))
            .unwrap_or(0);
        let fname = sync_state
            .as_ref()
            .map(|s| s.fname.clone())
            .or_else(|| first.map(|p| p.1.clone()))
            .unwrap_or_default();
        let title = sync_state
            .as_ref()
            .map(|s| s.title.clone())
            .or_else(|| first.map(|p| p.6.clone()))
            .unwrap_or_default();
        let author_name = sync_state
            .as_ref()
            .map(|s| s.author_name.clone())
            .or_else(|| first.map(|p| p.9.clone()))
            .unwrap_or_default();
        let max_floor = raw_posts.iter().map(|p| p.5).max().unwrap_or(0);
        let last_synced_floor = sync_state
            .as_ref()
            .map(|s| s.last_synced_floor.max(max_floor))
            .unwrap_or(max_floor);
        let last_synced_page = sync_state
            .as_ref()
            .map(|s| s.last_synced_page.max(1))
            .unwrap_or(total_pages);
        let last_synced_at = sync_state
            .as_ref()
            .map(|s| s.last_synced_at)
            .unwrap_or_else(Utc::now);

        let snippet = first
            .map(|p| p.7.chars().take(120).collect::<String>())
            .unwrap_or_default();
        let thread = ThreadSummary {
            tid,
            fid,
            fname,
            title,
            snippet,
            author: AuthorBrief {
                portrait: lz_portrait,
                user_id: 0,
                tieba_uid: 0,
                user_name: author_name.clone(),
                nick_name: author_name,
                avatar_url: String::new(),
                level: 0,
                ip_location: first.map(|p| p.10.clone()).unwrap_or_default(),
                is_bawu: false,
                local_note: None,
            },
            reply_num: raw_posts.len().saturating_sub(1) as i64,
            view_num: 0,
            agree_num: 0,
            create_time: first.map(|p| p.8).unwrap_or(0),
            last_time: raw_posts.iter().map(|p| p.8).max().unwrap_or(0),
            is_top: false,
            is_good: false,
            is_ad: false,
            images: Vec::new(),
            badges: Vec::new(),
            display_mode: DisplayMode::Normal,
        };

        Ok(Some(OfflineThreadDetail {
            detail: ThreadDetail {
                thread,
                posts,
                video: None,
                page: page_num,
                total_pages,
                has_more: page_num < total_pages,
            },
            is_offline_snapshot: true,
            last_synced_at,
            last_synced_floor,
            last_synced_page,
        }))
    }

    /// 本地存档全文检索（SQLite 3+ 字符词走 FTS5 trigram；1–2 字短词或 PG 优雅降级参数化 LIKE/ILIKE）。
    /// 返回 `(items, source)`，其中 `source` 为 `"local_fts"` 或 `"local"`。
    pub async fn search_archived_posts_fts(
        &self,
        raw_query: &str,
        fid: Option<i64>,
        limit: i64,
    ) -> Result<(Vec<ThreadSearchResultItem>, String)> {
        let Some((tokens, use_fts)) = sanitize_fts5_query(raw_query) else {
            return Ok((Vec::new(), "local_fts".to_string()));
        };
        let lim = limit.clamp(1, 50);
        let fid_filter = fid.filter(|id| *id > 0);

        if let DbBackend::Sqlite(pool) = &self.backend
            && use_fts
        {
            let match_expr = build_fts5_match_expr(&tokens);
            let rows = if let Some(fid_val) = fid_filter {
                sqlx::query(
                    "SELECT p.tid, p.fid, p.fname, p.title, \
                            snippet(user_post_archive_fts, 1, '', '', '…', 24) AS snip, \
                            p.content, p.nick_name, p.portrait, p.create_time, p.floor \
                     FROM user_post_archive_fts \
                     JOIN user_post_archive p ON p.rowid = user_post_archive_fts.rowid \
                     WHERE user_post_archive_fts MATCH ?1 AND p.fid = ?2 \
                     ORDER BY bm25(user_post_archive_fts), p.create_time DESC \
                     LIMIT ?3",
                )
                .bind(&match_expr)
                .bind(fid_val)
                .bind(lim * 2)
                .fetch_all(pool)
                .await?
            } else {
                sqlx::query(
                    "SELECT p.tid, p.fid, p.fname, p.title, \
                            snippet(user_post_archive_fts, 1, '', '', '…', 24) AS snip, \
                            p.content, p.nick_name, p.portrait, p.create_time, p.floor \
                     FROM user_post_archive_fts \
                     JOIN user_post_archive p ON p.rowid = user_post_archive_fts.rowid \
                     WHERE user_post_archive_fts MATCH ?1 \
                     ORDER BY bm25(user_post_archive_fts), p.create_time DESC \
                     LIMIT ?2",
                )
                .bind(&match_expr)
                .bind(lim * 2)
                .fetch_all(pool)
                .await?
            };
            let mut seen_tids = std::collections::HashSet::new();
            let mut out = Vec::new();
            for row in rows {
                let tid: i64 = row.try_get("tid").unwrap_or(0);
                if !seen_tids.insert(tid) {
                    continue;
                }
                let snip: String = row.try_get("snip").unwrap_or_default();
                let fallback_content: String = row.try_get("content").unwrap_or_default();
                let floor: Option<i64> = row.try_get("floor").ok().flatten();
                let mut formatted = if !snip.trim().is_empty() {
                    snip
                } else {
                    fallback_content.chars().take(120).collect()
                };
                if let Some(fl) = floor.filter(|f| *f > 1) {
                    formatted = format!("[{fl}楼] {formatted}");
                }
                out.push(ThreadSearchResultItem {
                    tid,
                    fid: row.try_get("fid").unwrap_or(0),
                    fname: row.try_get("fname").unwrap_or_default(),
                    title: row.try_get("title").unwrap_or_default(),
                    snippet: formatted,
                    author_name: row.try_get("nick_name").unwrap_or_default(),
                    author_portrait: row.try_get("portrait").unwrap_or_default(),
                    reply_num: 0,
                    created_at: row.try_get("create_time").unwrap_or(0),
                    source: "local_fts".to_string(),
                });
                if out.len() >= lim as usize {
                    break;
                }
            }
            return Ok((out, "local_fts".to_string()));
        }

        // 1–2 字短中文词（trigram 无法切词）或 PostgreSQL 分支：走参数化安全 LIKE/ILIKE 多词 AND 匹配
        let first_term = tokens[0].to_lowercase();
        let pattern = format!("%{}%", escape_like_pattern(&first_term));
        let extra_terms: Vec<String> = tokens.iter().skip(1).map(|t| t.to_lowercase()).collect();
        let raw_hits: Vec<(ThreadSearchResultItem, String)> = match (&self.backend, fid_filter) {
            (DbBackend::Sqlite(pool), Some(fid_val)) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, content, nick_name, portrait, create_time, floor \
                     FROM user_post_archive \
                     WHERE fid = ?1 AND (LOWER(title) LIKE ?2 ESCAPE '\\' OR LOWER(content) LIKE ?2 ESCAPE '\\' OR LOWER(nick_name) LIKE ?2 ESCAPE '\\' OR LOWER(fname) LIKE ?2 ESCAPE '\\') \
                     ORDER BY create_time DESC LIMIT 200",
                )
                .bind(fid_val)
                .bind(&pattern)
                .fetch_all(pool)
                .await?;
                rows.iter()
                    .map(|r| {
                        let content: String = r.try_get("content").unwrap_or_default();
                        let floor: Option<i64> = r.try_get("floor").ok().flatten();
                        let mut snippet: String = content.chars().take(120).collect();
                        if let Some(fl) = floor.filter(|f| *f > 1) {
                            snippet = format!("[{fl}楼] {snippet}");
                        }
                        (
                            ThreadSearchResultItem {
                                tid: r.try_get("tid").unwrap_or(0),
                                fid: r.try_get("fid").unwrap_or(0),
                                fname: r.try_get("fname").unwrap_or_default(),
                                title: r.try_get("title").unwrap_or_default(),
                                snippet,
                                author_name: r.try_get("nick_name").unwrap_or_default(),
                                author_portrait: r.try_get("portrait").unwrap_or_default(),
                                reply_num: 0,
                                created_at: r.try_get("create_time").unwrap_or(0),
                                source: "local".to_string(),
                            },
                            content,
                        )
                    })
                    .collect()
            }
            (DbBackend::Sqlite(pool), None) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, content, nick_name, portrait, create_time, floor \
                     FROM user_post_archive \
                     WHERE LOWER(title) LIKE ?1 ESCAPE '\\' OR LOWER(content) LIKE ?1 ESCAPE '\\' OR LOWER(nick_name) LIKE ?1 ESCAPE '\\' OR LOWER(fname) LIKE ?1 ESCAPE '\\' \
                     ORDER BY create_time DESC LIMIT 200",
                )
                .bind(&pattern)
                .fetch_all(pool)
                .await?;
                rows.iter()
                    .map(|r| {
                        let content: String = r.try_get("content").unwrap_or_default();
                        let floor: Option<i64> = r.try_get("floor").ok().flatten();
                        let mut snippet: String = content.chars().take(120).collect();
                        if let Some(fl) = floor.filter(|f| *f > 1) {
                            snippet = format!("[{fl}楼] {snippet}");
                        }
                        (
                            ThreadSearchResultItem {
                                tid: r.try_get("tid").unwrap_or(0),
                                fid: r.try_get("fid").unwrap_or(0),
                                fname: r.try_get("fname").unwrap_or_default(),
                                title: r.try_get("title").unwrap_or_default(),
                                snippet,
                                author_name: r.try_get("nick_name").unwrap_or_default(),
                                author_portrait: r.try_get("portrait").unwrap_or_default(),
                                reply_num: 0,
                                created_at: r.try_get("create_time").unwrap_or(0),
                                source: "local".to_string(),
                            },
                            content,
                        )
                    })
                    .collect()
            }
            (DbBackend::Postgres(pool), Some(fid_val)) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, content, nick_name, portrait, create_time, floor \
                     FROM user_post_archive \
                     WHERE fid = $1 AND (title ILIKE $2 ESCAPE '\\' OR content ILIKE $2 ESCAPE '\\' OR nick_name ILIKE $2 ESCAPE '\\' OR fname ILIKE $2 ESCAPE '\\') \
                     ORDER BY create_time DESC LIMIT 200",
                )
                .bind(fid_val)
                .bind(&pattern)
                .fetch_all(pool)
                .await?;
                rows.iter()
                    .map(|r| {
                        let content: String = r.try_get("content").unwrap_or_default();
                        let floor: Option<i64> = r.try_get("floor").ok().flatten();
                        let mut snippet: String = content.chars().take(120).collect();
                        if let Some(fl) = floor.filter(|f| *f > 1) {
                            snippet = format!("[{fl}楼] {snippet}");
                        }
                        (
                            ThreadSearchResultItem {
                                tid: r.try_get("tid").unwrap_or(0),
                                fid: r.try_get("fid").unwrap_or(0),
                                fname: r.try_get("fname").unwrap_or_default(),
                                title: r.try_get("title").unwrap_or_default(),
                                snippet,
                                author_name: r.try_get("nick_name").unwrap_or_default(),
                                author_portrait: r.try_get("portrait").unwrap_or_default(),
                                reply_num: 0,
                                created_at: r.try_get("create_time").unwrap_or(0),
                                source: "local".to_string(),
                            },
                            content,
                        )
                    })
                    .collect()
            }
            (DbBackend::Postgres(pool), None) => {
                let rows = sqlx::query(
                    "SELECT tid, fid, fname, title, content, nick_name, portrait, create_time, floor \
                     FROM user_post_archive \
                     WHERE title ILIKE $1 ESCAPE '\\' OR content ILIKE $1 ESCAPE '\\' OR nick_name ILIKE $1 ESCAPE '\\' OR fname ILIKE $1 ESCAPE '\\' \
                     ORDER BY create_time DESC LIMIT 200",
                )
                .bind(&pattern)
                .fetch_all(pool)
                .await?;
                rows.iter()
                    .map(|r| {
                        let content: String = r.try_get("content").unwrap_or_default();
                        let floor: Option<i64> = r.try_get("floor").ok().flatten();
                        let mut snippet: String = content.chars().take(120).collect();
                        if let Some(fl) = floor.filter(|f| *f > 1) {
                            snippet = format!("[{fl}楼] {snippet}");
                        }
                        (
                            ThreadSearchResultItem {
                                tid: r.try_get("tid").unwrap_or(0),
                                fid: r.try_get("fid").unwrap_or(0),
                                fname: r.try_get("fname").unwrap_or_default(),
                                title: r.try_get("title").unwrap_or_default(),
                                snippet,
                                author_name: r.try_get("nick_name").unwrap_or_default(),
                                author_portrait: r.try_get("portrait").unwrap_or_default(),
                                reply_num: 0,
                                created_at: r.try_get("create_time").unwrap_or(0),
                                source: "local".to_string(),
                            },
                            content,
                        )
                    })
                    .collect()
            }
        };
        let mut seen = std::collections::HashSet::new();
        let raw_hits: Vec<ThreadSearchResultItem> = raw_hits
            .into_iter()
            .filter(|(it, full_content)| {
                if extra_terms.is_empty() {
                    return seen.insert(it.tid);
                }
                let haystack =
                    format!("{} {} {} {}", it.title, full_content, it.author_name, it.fname)
                        .to_lowercase();
                extra_terms.iter().all(|t| haystack.contains(t)) && seen.insert(it.tid)
            })
            .take(lim as usize)
            .map(|(it, _)| it)
            .collect();
        Ok((raw_hits, "local".to_string()))
    }

    pub async fn delete_archived_thread(&self, tid: i64) -> Result<(u64, u64)> {
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let mut tx = pool.begin().await?;
                let posts = sqlx::query("DELETE FROM user_post_archive WHERE tid = ?1")
                    .bind(tid)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                let state_rows = sqlx::query("DELETE FROM archive_sync_state WHERE tid = ?1")
                    .bind(tid)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                tx.commit().await?;
                Ok((posts, state_rows))
            }
            DbBackend::Postgres(pool) => {
                let mut tx = pool.begin().await?;
                let posts = sqlx::query("DELETE FROM user_post_archive WHERE tid = $1")
                    .bind(tid)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                let state_rows = sqlx::query("DELETE FROM archive_sync_state WHERE tid = $1")
                    .bind(tid)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                tx.commit().await?;
                Ok((posts, state_rows))
            }
        }
    }

    pub async fn clear_archived_threads(&self, fid: Option<i64>) -> Result<(u64, u64)> {
        if let Some(id) = fid
            && id <= 0
        {
            anyhow::bail!("无效的贴吧 ID（fid 必须大于 0）");
        }
        match (&self.backend, fid) {
            (DbBackend::Sqlite(pool), Some(fid_val)) => {
                let mut tx = pool.begin().await?;
                let posts = sqlx::query("DELETE FROM user_post_archive WHERE fid = ?1")
                    .bind(fid_val)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                let state_rows = sqlx::query("DELETE FROM archive_sync_state WHERE fid = ?1")
                    .bind(fid_val)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                tx.commit().await?;
                Ok((posts, state_rows))
            }
            (DbBackend::Sqlite(pool), None) => {
                let mut tx = pool.begin().await?;
                let posts = sqlx::query("DELETE FROM user_post_archive")
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                let state_rows = sqlx::query("DELETE FROM archive_sync_state")
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                tx.commit().await?;
                Ok((posts, state_rows))
            }
            (DbBackend::Postgres(pool), Some(fid_val)) => {
                let mut tx = pool.begin().await?;
                let posts = sqlx::query("DELETE FROM user_post_archive WHERE fid = $1")
                    .bind(fid_val)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                let state_rows = sqlx::query("DELETE FROM archive_sync_state WHERE fid = $1")
                    .bind(fid_val)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                tx.commit().await?;
                Ok((posts, state_rows))
            }
            (DbBackend::Postgres(pool), None) => {
                let mut tx = pool.begin().await?;
                let posts = sqlx::query("DELETE FROM user_post_archive")
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                let state_rows = sqlx::query("DELETE FROM archive_sync_state")
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
                tx.commit().await?;
                Ok((posts, state_rows))
            }
        }
    }
}
