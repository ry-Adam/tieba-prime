use super::*;

/// 每个 `(account_id, kind)` 分桶在 `message_snapshots` 表中的保留上限。
pub const MAX_MESSAGE_SNAPSHOTS_PER_BUCKET: i64 = 500;
/// 首页 (`page <= 1`) 缺失条目回填的近期时间窗口（相对本页最新消息）。
const RECENT_VANISHED_WINDOW_SECS: i64 = 30 * 24 * 3600;
const MAX_VANISHED_MERGED_FIRST_PAGE: usize = 20;
const MAX_VANISHED_MERGED_LATER_PAGE: usize = 50;

impl Store {
    // -------------------------------------------------------------------------
    // Wave 1D: 消息本地持久化防删留存（replyme / atme / agreeme）
    // -------------------------------------------------------------------------

    pub async fn load_recent_message_snapshots(
        &self,
        account_id: &str,
        kind: &str,
        limit: i64,
    ) -> Result<Vec<MessageSnapshotRow>> {
        let lim = limit.clamp(1, 200);
        let mut out = Vec::new();
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                let rows = sqlx::query(
                    "SELECT account_id, kind, dedupe_key, tid, pid, fid, fname, thread_title, \
                     content, quote_content, author_name, author_portrait, created_ts, \
                     payload_json, upstream_deleted, first_seen_at, last_seen_at \
                     FROM message_snapshots \
                     WHERE account_id = ?1 AND kind = ?2 \
                     ORDER BY created_ts DESC, last_seen_at DESC \
                     LIMIT ?3",
                )
                .bind(account_id)
                .bind(kind)
                .bind(lim)
                .fetch_all(pool)
                .await?;
                for r in rows {
                    out.push(MessageSnapshotRow {
                        account_id: r.try_get("account_id")?,
                        kind: r.try_get("kind")?,
                        dedupe_key: r.try_get("dedupe_key")?,
                        tid: r.try_get("tid")?,
                        pid: r.try_get("pid")?,
                        fid: r.try_get("fid")?,
                        fname: r.try_get("fname")?,
                        thread_title: r.try_get("thread_title")?,
                        content: r.try_get("content")?,
                        quote_content: r.try_get("quote_content")?,
                        author_name: r.try_get("author_name")?,
                        author_portrait: r.try_get("author_portrait")?,
                        created_ts: r.try_get("created_ts")?,
                        payload_json: r.try_get("payload_json")?,
                        upstream_deleted: r.try_get::<i64, _>("upstream_deleted")? != 0,
                        first_seen_at: r.try_get("first_seen_at")?,
                        last_seen_at: r.try_get("last_seen_at")?,
                    });
                }
            }
            DbBackend::Postgres(pool) => {
                let rows = sqlx::query(
                    "SELECT account_id, kind, dedupe_key, tid, pid, fid, fname, thread_title, \
                     content, quote_content, author_name, author_portrait, created_ts, \
                     payload_json, upstream_deleted, first_seen_at, last_seen_at \
                     FROM message_snapshots \
                     WHERE account_id = $1 AND kind = $2 \
                     ORDER BY created_ts DESC, last_seen_at DESC \
                     LIMIT $3",
                )
                .bind(account_id)
                .bind(kind)
                .bind(lim)
                .fetch_all(pool)
                .await?;
                for r in rows {
                    out.push(MessageSnapshotRow {
                        account_id: r.try_get("account_id")?,
                        kind: r.try_get("kind")?,
                        dedupe_key: r.try_get("dedupe_key")?,
                        tid: r.try_get("tid")?,
                        pid: r.try_get("pid")?,
                        fid: r.try_get("fid")?,
                        fname: r.try_get("fname")?,
                        thread_title: r.try_get("thread_title")?,
                        content: r.try_get("content")?,
                        quote_content: r.try_get("quote_content")?,
                        author_name: r.try_get("author_name")?,
                        author_portrait: r.try_get("author_portrait")?,
                        created_ts: r.try_get("created_ts")?,
                        payload_json: r.try_get("payload_json")?,
                        upstream_deleted: r.try_get::<i32, _>("upstream_deleted")? != 0,
                        first_seen_at: r.try_get("first_seen_at")?,
                        last_seen_at: r.try_get("last_seen_at")?,
                    });
                }
            }
        }
        Ok(out)
    }

    pub async fn upsert_message_snapshots(&self, rows: &[MessageSnapshotRow]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                for row in rows {
                    sqlx::query(
                        "INSERT INTO message_snapshots \
                         (account_id, kind, dedupe_key, tid, pid, fid, fname, thread_title, \
                          content, quote_content, author_name, author_portrait, created_ts, \
                          payload_json, upstream_deleted, first_seen_at, last_seen_at) \
                         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17) \
                         ON CONFLICT(account_id, kind, dedupe_key) DO UPDATE SET \
                           tid = CASE WHEN EXCLUDED.tid > 0 THEN EXCLUDED.tid ELSE message_snapshots.tid END, \
                           pid = CASE WHEN EXCLUDED.pid > 0 THEN EXCLUDED.pid ELSE message_snapshots.pid END, \
                           fid = CASE WHEN EXCLUDED.fid > 0 THEN EXCLUDED.fid ELSE message_snapshots.fid END, \
                           fname = CASE WHEN EXCLUDED.fname != '' THEN EXCLUDED.fname ELSE message_snapshots.fname END, \
                           thread_title = EXCLUDED.thread_title, \
                           content = EXCLUDED.content, \
                           quote_content = EXCLUDED.quote_content, \
                           author_name = CASE WHEN EXCLUDED.author_name != '' THEN EXCLUDED.author_name ELSE message_snapshots.author_name END, \
                           author_portrait = CASE WHEN EXCLUDED.author_portrait != '' THEN EXCLUDED.author_portrait ELSE message_snapshots.author_portrait END, \
                           created_ts = CASE WHEN EXCLUDED.created_ts > 0 THEN EXCLUDED.created_ts ELSE message_snapshots.created_ts END, \
                           payload_json = EXCLUDED.payload_json, \
                           upstream_deleted = CASE WHEN EXCLUDED.upstream_deleted != 0 THEN 1 ELSE message_snapshots.upstream_deleted END, \
                           last_seen_at = EXCLUDED.last_seen_at",
                    )
                    .bind(&row.account_id)
                    .bind(&row.kind)
                    .bind(&row.dedupe_key)
                    .bind(row.tid)
                    .bind(row.pid)
                    .bind(row.fid)
                    .bind(&row.fname)
                    .bind(&row.thread_title)
                    .bind(&row.content)
                    .bind(&row.quote_content)
                    .bind(&row.author_name)
                    .bind(&row.author_portrait)
                    .bind(row.created_ts)
                    .bind(&row.payload_json)
                    .bind(if row.upstream_deleted { 1_i64 } else { 0_i64 })
                    .bind(&row.first_seen_at)
                    .bind(&row.last_seen_at)
                    .execute(pool)
                    .await?;
                }
            }
            DbBackend::Postgres(pool) => {
                for row in rows {
                    sqlx::query(
                        "INSERT INTO message_snapshots \
                         (account_id, kind, dedupe_key, tid, pid, fid, fname, thread_title, \
                          content, quote_content, author_name, author_portrait, created_ts, \
                          payload_json, upstream_deleted, first_seen_at, last_seen_at) \
                         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17) \
                         ON CONFLICT(account_id, kind, dedupe_key) DO UPDATE SET \
                           tid = CASE WHEN EXCLUDED.tid > 0 THEN EXCLUDED.tid ELSE message_snapshots.tid END, \
                           pid = CASE WHEN EXCLUDED.pid > 0 THEN EXCLUDED.pid ELSE message_snapshots.pid END, \
                           fid = CASE WHEN EXCLUDED.fid > 0 THEN EXCLUDED.fid ELSE message_snapshots.fid END, \
                           fname = CASE WHEN EXCLUDED.fname != '' THEN EXCLUDED.fname ELSE message_snapshots.fname END, \
                           thread_title = EXCLUDED.thread_title, \
                           content = EXCLUDED.content, \
                           quote_content = EXCLUDED.quote_content, \
                           author_name = CASE WHEN EXCLUDED.author_name != '' THEN EXCLUDED.author_name ELSE message_snapshots.author_name END, \
                           author_portrait = CASE WHEN EXCLUDED.author_portrait != '' THEN EXCLUDED.author_portrait ELSE message_snapshots.author_portrait END, \
                           created_ts = CASE WHEN EXCLUDED.created_ts > 0 THEN EXCLUDED.created_ts ELSE message_snapshots.created_ts END, \
                           payload_json = EXCLUDED.payload_json, \
                           upstream_deleted = CASE WHEN EXCLUDED.upstream_deleted != 0 THEN 1 ELSE message_snapshots.upstream_deleted END, \
                           last_seen_at = EXCLUDED.last_seen_at",
                    )
                    .bind(&row.account_id)
                    .bind(&row.kind)
                    .bind(&row.dedupe_key)
                    .bind(row.tid)
                    .bind(row.pid)
                    .bind(row.fid)
                    .bind(&row.fname)
                    .bind(&row.thread_title)
                    .bind(&row.content)
                    .bind(&row.quote_content)
                    .bind(&row.author_name)
                    .bind(&row.author_portrait)
                    .bind(row.created_ts)
                    .bind(&row.payload_json)
                    .bind(if row.upstream_deleted { 1_i32 } else { 0_i32 })
                    .bind(&row.first_seen_at)
                    .bind(&row.last_seen_at)
                    .execute(pool)
                    .await?;
                }
            }
        }
        Ok(())
    }

    async fn prune_message_snapshots(&self, account_id: &str, kind: &str, keep: i64) -> Result<()> {
        let keep = keep.max(1);
        match &self.backend {
            DbBackend::Sqlite(pool) => {
                sqlx::query(
                    "DELETE FROM message_snapshots \
                     WHERE account_id = ?1 AND kind = ?2 \
                       AND dedupe_key NOT IN ( \
                         SELECT dedupe_key FROM message_snapshots \
                         WHERE account_id = ?1 AND kind = ?2 \
                         ORDER BY created_ts DESC, last_seen_at DESC \
                         LIMIT ?3 \
                       )",
                )
                .bind(account_id)
                .bind(kind)
                .bind(keep)
                .execute(pool)
                .await?;
            }
            DbBackend::Postgres(pool) => {
                sqlx::query(
                    "DELETE FROM message_snapshots \
                     WHERE account_id = $1 AND kind = $2 \
                       AND dedupe_key NOT IN ( \
                         SELECT dedupe_key FROM message_snapshots \
                         WHERE account_id = $1 AND kind = $2 \
                         ORDER BY created_ts DESC, last_seen_at DESC \
                         LIMIT $3 \
                       )",
                )
                .bind(account_id)
                .bind(kind)
                .bind(keep)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn preserve_message_page(
        &self,
        account_id: &str,
        kind: &str,
        page: u32,
        upstream: TiebaMessagePage,
    ) -> Result<TiebaMessagePage> {
        let limit = if page <= 1 { 50 } else { 150 };
        let existing = self
            .load_recent_message_snapshots(account_id, kind, limit)
            .await?;
        let now_iso = Utc::now().to_rfc3339();
        let (merged, upserts) =
            merge_message_page_with_snapshots(account_id, kind, page, upstream, &existing, &now_iso);
        self.upsert_message_snapshots(&upserts).await?;
        if !upserts.is_empty() {
            self.prune_message_snapshots(account_id, kind, MAX_MESSAGE_SNAPSHOTS_PER_BUCKET)
                .await?;
        }
        Ok(merged)
    }

    pub async fn preserve_agree_page(
        &self,
        account_id: &str,
        page: u32,
        upstream: TiebaAgreePage,
    ) -> Result<TiebaAgreePage> {
        let limit = if page <= 1 { 50 } else { 150 };
        let existing = self
            .load_recent_message_snapshots(account_id, "agreeme", limit)
            .await?;
        let now_iso = Utc::now().to_rfc3339();
        let (merged, upserts) =
            merge_agree_page_with_snapshots(account_id, page, upstream, &existing, &now_iso);
        self.upsert_message_snapshots(&upserts).await?;
        if !upserts.is_empty() {
            self.prune_message_snapshots(account_id, "agreeme", MAX_MESSAGE_SNAPSHOTS_PER_BUCKET)
                .await?;
        }
        Ok(merged)
    }
}


/// 消息快照持久化记录（对应 `message_snapshots` 表）。
#[derive(Debug, Clone)]
pub struct MessageSnapshotRow {
    pub account_id: String,
    pub kind: String,
    pub dedupe_key: String,
    pub tid: i64,
    pub pid: i64,
    pub fid: i64,
    pub fname: String,
    pub thread_title: String,
    pub content: String,
    pub quote_content: String,
    pub author_name: String,
    pub author_portrait: String,
    pub created_ts: i64,
    pub payload_json: String,
    pub upstream_deleted: bool,
    pub first_seen_at: String,
    pub last_seen_at: String,
}

/// 识别上游明确的已删/已屏蔽占位提示文本（不再把纯空字符串误判为已删，防误伤纯图/纯表情回复）。
pub fn is_deleted_placeholder(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return false;
    }
    const MARKERS: &[&str] = &[
        "原回复已删除",
        "该回复已删除",
        "原评论已删除",
        "此贴已被屏蔽或删除",
        "此贴已被删除",
        "贴子已被删除",
    ];
    MARKERS.iter().any(|m| trimmed.contains(m))
}

/// 当新文本为明确删除占位符，或本地曾存有非空原文而上游置空时，判定为已被删除/清空。
fn is_deleted_or_cleared(prev: &str, curr: &str) -> bool {
    is_deleted_placeholder(curr) || (!prev.trim().is_empty() && curr.trim().is_empty())
}

fn message_dedupe_key(item: &TiebaMessageItem) -> String {
    if item.post_id > 0 {
        if let Some(cid) = item.cid {
            format!("{}:{}:{}", item.thread_id, item.post_id, cid)
        } else {
            format!("{}:{}", item.thread_id, item.post_id)
        }
    } else {
        item.id.clone()
    }
}

fn agree_dedupe_key(item: &TiebaAgreeItem) -> String {
    if item.agreeer_uid > 0 && item.created_at > 0 {
        format!(
            "{}:{}:{}:{}",
            item.tid,
            item.pid.unwrap_or(0),
            item.agreeer_uid,
            item.created_at
        )
    } else {
        item.id.clone()
    }
}

/// 纯函数：将上游「回复我的 / @我的」页与本地历史快照合并，绝不让占位符覆盖真实原文。
pub fn merge_message_page_with_snapshots(
    account_id: &str,
    kind: &str,
    page: u32,
    mut upstream: TiebaMessagePage,
    existing: &[MessageSnapshotRow],
    now_iso: &str,
) -> (TiebaMessagePage, Vec<MessageSnapshotRow>) {
    let by_key: HashMap<&str, &MessageSnapshotRow> = existing
        .iter()
        .map(|row| (row.dedupe_key.as_str(), row))
        .collect();
    let mut seen_keys = std::collections::HashSet::<String>::with_capacity(upstream.items.len());
    let mut upserts = Vec::with_capacity(upstream.items.len());

    let min_upstream_ts = upstream
        .items
        .iter()
        .map(|i| i.created_at)
        .filter(|&ts| ts > 0)
        .min();
    let max_upstream_ts = upstream
        .items
        .iter()
        .map(|i| i.created_at)
        .filter(|&ts| ts > 0)
        .max();

    for item in &mut upstream.items {
        let key = message_dedupe_key(item);
        seen_keys.insert(key.clone());

        let mut upstream_deleted = false;
        let mut first_seen_at = now_iso.to_string();

        if let Some(prev) = by_key.get(key.as_str()) {
            first_seen_at = prev.first_seen_at.clone();
            upstream_deleted = prev.upstream_deleted;

            if !prev.content.trim().is_empty()
                && !is_deleted_placeholder(&prev.content)
                && is_deleted_or_cleared(&prev.content, &item.content)
            {
                item.content = prev.content.clone();
                item.preserved_deleted = true;
                item.preserved_at = Some(prev.first_seen_at.clone());
                upstream_deleted = true;
            }
            if !prev.thread_title.trim().is_empty()
                && !is_deleted_placeholder(&prev.thread_title)
                && is_deleted_or_cleared(&prev.thread_title, &item.title)
            {
                item.title = prev.thread_title.clone();
                item.preserved_thread_deleted = true;
                if item.preserved_at.is_none() {
                    item.preserved_at = Some(prev.first_seen_at.clone());
                }
                upstream_deleted = true;
            }
            if !prev.quote_content.trim().is_empty()
                && !is_deleted_placeholder(&prev.quote_content)
                && is_deleted_or_cleared(&prev.quote_content, &item.quote_content)
            {
                item.quote_content = prev.quote_content.clone();
                item.preserved_thread_deleted = true;
                if item.preserved_at.is_none() {
                    item.preserved_at = Some(prev.first_seen_at.clone());
                }
                upstream_deleted = true;
            }
            if item.forum_name.trim().is_empty() && !prev.fname.trim().is_empty() {
                item.forum_name = prev.fname.clone();
            }
            if item.author_name.trim().is_empty() && !prev.author_name.trim().is_empty() {
                item.author_name = prev.author_name.clone();
            }
            if item.author_portrait.trim().is_empty() && !prev.author_portrait.trim().is_empty() {
                item.author_portrait = prev.author_portrait.clone();
            }
        } else {
            // 首次入库即已删：诚实保留原样，绝不虚标 preserved_deleted
            item.preserved_deleted = false;
            item.preserved_thread_deleted = false;
            item.preserved_at = None;
        }

        let payload_json = serde_json::to_string(item).unwrap_or_else(|_| "{}".to_string());
        upserts.push(MessageSnapshotRow {
            account_id: account_id.to_string(),
            kind: kind.to_string(),
            dedupe_key: key,
            tid: item.thread_id,
            pid: item.post_id,
            fid: item.forum_id,
            fname: item.forum_name.clone(),
            thread_title: item.title.clone(),
            content: item.content.clone(),
            quote_content: item.quote_content.clone(),
            author_name: item.author_name.clone(),
            author_portrait: item.author_portrait.clone(),
            created_ts: item.created_at,
            payload_json,
            upstream_deleted,
            first_seen_at,
            last_seen_at: now_iso.to_string(),
        });
    }

    // 合并上游在本次覆盖时间窗内消失的本地留存条目；
    // 若上游本次返回空数组，视为可能的偶发空响应，绝不批量将本地快照标为已删除！
    let mut vanished_merged = 0usize;
    let is_empty_upstream = upstream.items.is_empty();
    let has_more = upstream.has_more;
    let max_vanished = if page <= 1 {
        MAX_VANISHED_MERGED_FIRST_PAGE
    } else {
        MAX_VANISHED_MERGED_LATER_PAGE
    };
    let recent_cutoff = max_upstream_ts.map(|hi| hi.saturating_sub(RECENT_VANISHED_WINDOW_SECS));
    if !is_empty_upstream {
        for prev in existing {
            if vanished_merged >= max_vanished {
                break;
            }
            if seen_keys.contains(&prev.dedupe_key) || prev.created_ts <= 0 {
                continue;
            }
            let in_window = if page <= 1 {
                min_upstream_ts.is_some_and(|lo| prev.created_ts >= lo)
                    || (!has_more && recent_cutoff.is_some_and(|cutoff| prev.created_ts >= cutoff))
            } else {
                min_upstream_ts
                    .zip(max_upstream_ts)
                    .is_some_and(|(lo, hi)| prev.created_ts >= lo && prev.created_ts <= hi)
            };
            if !in_window {
                continue;
            }
            let Ok(mut restored) = serde_json::from_str::<TiebaMessageItem>(&prev.payload_json)
            else {
                continue;
            };
            if !restored.content.trim().is_empty() && !is_deleted_placeholder(&restored.content) {
                restored.preserved_deleted = true;
                restored.preserved_at = Some(prev.first_seen_at.clone());
            } else {
                // 首次入库就已是占位符或纯空文本，整条消失后同样诚实标 false
                restored.preserved_deleted = false;
                restored.preserved_at = None;
            }
            upstream.items.push(restored);
            vanished_merged += 1;

            if !prev.upstream_deleted {
                let mut updated = prev.clone();
                updated.upstream_deleted = true;
                updated.last_seen_at = now_iso.to_string();
                upserts.push(updated);
            }
        }
    }

    if vanished_merged > 0 {
        upstream
            .items
            .sort_by_key(|a| std::cmp::Reverse(a.created_at));
    }

    (upstream, upserts)
}

/// 纯函数：将上游「点赞我的」页与本地历史快照合并，防原帖删除/整条消失。
pub fn merge_agree_page_with_snapshots(
    account_id: &str,
    page: u32,
    mut upstream: TiebaAgreePage,
    existing: &[MessageSnapshotRow],
    now_iso: &str,
) -> (TiebaAgreePage, Vec<MessageSnapshotRow>) {
    let by_key: HashMap<&str, &MessageSnapshotRow> = existing
        .iter()
        .map(|row| (row.dedupe_key.as_str(), row))
        .collect();
    let mut seen_keys = std::collections::HashSet::<String>::with_capacity(upstream.items.len());
    let mut upserts = Vec::with_capacity(upstream.items.len());

    let min_upstream_ts = upstream
        .items
        .iter()
        .map(|i| i.created_at)
        .filter(|&ts| ts > 0)
        .min();
    let max_upstream_ts = upstream
        .items
        .iter()
        .map(|i| i.created_at)
        .filter(|&ts| ts > 0)
        .max();

    for item in &mut upstream.items {
        let key = agree_dedupe_key(item);
        seen_keys.insert(key.clone());

        let mut upstream_deleted = false;
        let mut first_seen_at = now_iso.to_string();

        if let Some(prev) = by_key.get(key.as_str()) {
            first_seen_at = prev.first_seen_at.clone();
            upstream_deleted = prev.upstream_deleted;

            if !prev.thread_title.trim().is_empty()
                && !is_deleted_placeholder(&prev.thread_title)
                && is_deleted_or_cleared(&prev.thread_title, &item.title)
            {
                item.title = prev.thread_title.clone();
                item.preserved_thread_deleted = true;
                item.preserved_at = Some(prev.first_seen_at.clone());
                upstream_deleted = true;
            }
            if item.fname.trim().is_empty() && !prev.fname.trim().is_empty() {
                item.fname = prev.fname.clone();
            }
        } else {
            item.preserved_deleted = false;
            item.preserved_thread_deleted = false;
            item.preserved_at = None;
        }

        let payload_json = serde_json::to_string(item).unwrap_or_else(|_| "{}".to_string());
        upserts.push(MessageSnapshotRow {
            account_id: account_id.to_string(),
            kind: "agreeme".to_string(),
            dedupe_key: key,
            tid: item.tid,
            pid: item.pid.unwrap_or(0),
            fid: item.fid,
            fname: item.fname.clone(),
            thread_title: item.title.clone(),
            content: String::new(),
            quote_content: String::new(),
            author_name: item.agreeer_name.clone(),
            author_portrait: item.agreeer_portrait.clone(),
            created_ts: item.created_at,
            payload_json,
            upstream_deleted,
            first_seen_at,
            last_seen_at: now_iso.to_string(),
        });
    }

    let mut vanished_merged = 0usize;
    let is_empty_upstream = upstream.items.is_empty();
    let has_more = upstream.has_more;
    let max_vanished = if page <= 1 {
        MAX_VANISHED_MERGED_FIRST_PAGE
    } else {
        MAX_VANISHED_MERGED_LATER_PAGE
    };
    let recent_cutoff = max_upstream_ts.map(|hi| hi.saturating_sub(RECENT_VANISHED_WINDOW_SECS));
    if !is_empty_upstream {
        for prev in existing {
            if vanished_merged >= max_vanished {
                break;
            }
            if seen_keys.contains(&prev.dedupe_key) || prev.created_ts <= 0 {
                continue;
            }
            let in_window = if page <= 1 {
                min_upstream_ts.is_some_and(|lo| prev.created_ts >= lo)
                    || (!has_more && recent_cutoff.is_some_and(|cutoff| prev.created_ts >= cutoff))
            } else {
                min_upstream_ts
                    .zip(max_upstream_ts)
                    .is_some_and(|(lo, hi)| prev.created_ts >= lo && prev.created_ts <= hi)
            };
            if !in_window {
                continue;
            }
            let Ok(mut restored) = serde_json::from_str::<TiebaAgreeItem>(&prev.payload_json)
            else {
                continue;
            };
            if !restored.title.trim().is_empty() && !is_deleted_placeholder(&restored.title) {
                restored.preserved_deleted = true;
                restored.preserved_at = Some(prev.first_seen_at.clone());
            } else {
                restored.preserved_deleted = false;
                restored.preserved_at = None;
            }
            upstream.items.push(restored);
            vanished_merged += 1;

            if !prev.upstream_deleted {
                let mut updated = prev.clone();
                updated.upstream_deleted = true;
                updated.last_seen_at = now_iso.to_string();
                upserts.push(updated);
            }
        }
    }

    if vanished_merged > 0 {
        upstream
            .items
            .sort_by_key(|a| std::cmp::Reverse(a.created_at));
    }

    (upstream, upserts)
}

