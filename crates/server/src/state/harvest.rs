//! Forum candidate harvesting across active/unobserved forums with cross-forum sampling.

use super::*;

impl AppState {
    /// 批量采集指定贴吧（含未关注贴吧）活跃候选用户及本吧/跨吧发言样本（只读）
    pub async fn harvest_forum_candidates(&self, args: &Value) -> Result<(String, Value)> {
        let started = std::time::Instant::now();
        let raw_fname = args
            .get("forum_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .map(|s| s.trim_end_matches('吧').trim().to_string())
            .unwrap_or_default();
        let raw_fid = args
            .get("fid")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
            })
            .filter(|&n| n > 0);
        if raw_fname.is_empty() && raw_fid.is_none() {
            return Err(anyhow!("请提供贴吧名称（forum_name）或贴吧编号（fid）"));
        }

        let pages_i64 = args.get("pages").and_then(Value::as_i64).unwrap_or(2);
        if !(1..=5).contains(&pages_i64) {
            return Err(anyhow!("pages 参数必须在 1 到 5 之间"));
        }
        let pages = pages_i64 as u32;

        let max_threads_i64 = args.get("max_threads").and_then(Value::as_i64).unwrap_or(8);
        if !(0..=15).contains(&max_threads_i64) {
            return Err(anyhow!("max_threads 参数必须在 0 到 15 之间"));
        }
        let max_threads = max_threads_i64 as usize;

        let max_users_i64 = args.get("max_users").and_then(Value::as_i64).unwrap_or(25);
        if !(1..=50).contains(&max_users_i64) {
            return Err(anyhow!("max_users 参数必须在 1 到 50 之间"));
        }
        let max_users = max_users_i64 as usize;

        let sample_posts_i64 = args
            .get("sample_posts_per_user")
            .and_then(Value::as_i64)
            .unwrap_or(5);
        if !(0..=10).contains(&sample_posts_i64) {
            return Err(anyhow!("sample_posts_per_user 参数必须在 0 到 10 之间"));
        }
        let sample_posts_per_user = sample_posts_i64 as usize;

        let exclude_managed_mods = args
            .get("exclude_managed_mods")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let target_forum_fid = args
            .get("target_forum_fid")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
            })
            .filter(|&n| n > 0);

        let (_acc_id_opt, bduss, stoken) = self.auth_tuple_or_guest(None).await?;

        // 1. 解析目标贴吧（兼容未关注贴吧：resolve_forum -> search_forums -> resolve_forum_by_fid）
        let (fid, mut fname) = if !raw_fname.is_empty() {
            if let Some(id) = raw_fid {
                self.tieba.seed_forum_name_cache(id, &raw_fname);
                (id, raw_fname.clone())
            } else {
                match self
                    .tieba
                    .resolve_forum(&raw_fname, &bduss, stoken.as_deref())
                    .await
                {
                    Ok(f) if f.fid > 0 => {
                        let resolved_name = if f.fname.trim().is_empty() {
                            raw_fname.clone()
                        } else {
                            f.fname.trim().to_string()
                        };
                        self.tieba.seed_forum_name_cache(f.fid, &resolved_name);
                        (f.fid, resolved_name)
                    }
                    _ => {
                        let hits = self
                            .tieba
                            .search_forums(&raw_fname, (!bduss.is_empty()).then_some(bduss.as_str()))
                            .await?;
                        let picked = hits
                            .iter()
                            .find(|h| h.fname.trim().eq_ignore_ascii_case(&raw_fname))
                            .or_else(|| hits.first())
                            .cloned()
                            .ok_or_else(|| anyhow!("未找到「{}吧」", raw_fname))?;
                        let resolved_name = if picked.fname.trim().is_empty() {
                            raw_fname.clone()
                        } else {
                            picked.fname.trim().to_string()
                        };
                        self.tieba.seed_forum_name_cache(picked.fid, &resolved_name);
                        (picked.fid, resolved_name)
                    }
                }
            }
        } else {
            let id = raw_fid.unwrap_or_default();
            let forum = self.resolve_forum_by_fid(id, &bduss, stoken.as_deref()).await;
            (forum.fid, forum.fname)
        };

        // 2. 并发拉取当前账号列表（用于排除本人）、本吧吧务名单、以及 1..=pages 页主题帖列表
        let accounts_fut = self.store.list_accounts();
        let bawu_fut = self.tieba.get_bawu_info(fid);
        let pages_fut = futures_util::future::join_all((1..=pages).map(|page| {
            let tieba = self.tieba.clone();
            let fname_c = fname.clone();
            let bduss_c = bduss.clone();
            async move { tieba.get_threads(fid, &fname_c, page, 0, &bduss_c).await }
        }));

        let (accounts_res, bawu_res, page_results) = tokio::join!(accounts_fut, bawu_fut, pages_fut);
        let accounts = accounts_res.unwrap_or_default();
        let bawu_members = bawu_res.unwrap_or_default();

        let mut self_portraits: HashSet<String> = HashSet::new();
        let mut self_uids: HashSet<i64> = HashSet::new();
        let mut self_names: HashSet<String> = HashSet::new();
        for acc in &accounts {
            let np = normalize_harvest_portrait(&acc.portrait).to_ascii_lowercase();
            if !np.is_empty() {
                self_portraits.insert(np);
            }
            if acc.user_id > 0 {
                self_uids.insert(acc.user_id);
            }
            let un = acc.user_name.trim().to_ascii_lowercase();
            if !un.is_empty() {
                self_names.insert(un);
            }
        }

        let mut bawu_portraits: HashSet<String> = HashSet::new();
        let mut bawu_uids: HashSet<i64> = HashSet::new();
        let mut bawu_names: HashSet<String> = HashSet::new();
        for m in &bawu_members {
            let np = normalize_harvest_portrait(&m.portrait).to_ascii_lowercase();
            if !np.is_empty() {
                bawu_portraits.insert(np);
            }
            if m.user_id > 0 {
                bawu_uids.insert(m.user_id);
            }
            let un = m.user_name.trim().to_ascii_lowercase();
            if !un.is_empty() {
                bawu_names.insert(un);
            }
        }

        let mut scanned_pages: u32 = 0;
        let mut first_page_err: Option<anyhow::Error> = None;
        let mut threads_by_tid: HashMap<i64, tieba_prime_domain::ThreadSummary> = HashMap::new();
        for res in page_results {
            match res {
                Ok(page_data) => {
                    scanned_pages += 1;
                    for t in page_data.items {
                        if (fname.trim().is_empty() || fname.starts_with("fid_"))
                            && !t.fname.trim().is_empty()
                        {
                            fname = t.fname.trim().to_string();
                        }
                        threads_by_tid
                            .entry(t.tid)
                            .and_modify(|existing| {
                                if t.reply_num > existing.reply_num {
                                    *existing = t.clone();
                                }
                            })
                            .or_insert(t);
                    }
                }
                Err(err) => {
                    if first_page_err.is_none() {
                        first_page_err = Some(err.into());
                    }
                }
            }
        }
        if scanned_pages == 0
            && let Some(err) = first_page_err
        {
            return Err(err);
        }

        // 3. 选取最活跃的前 max_threads 帖，以受限并发 Semaphore(6) 拉取第 1 页楼层回复
        let mut all_threads: Vec<tieba_prime_domain::ThreadSummary> =
            threads_by_tid.into_values().collect();
        all_threads.sort_by(|a, b| {
            b.reply_num
                .cmp(&a.reply_num)
                .then_with(|| b.last_time.cmp(&a.last_time))
                .then_with(|| b.tid.cmp(&a.tid))
        });

        let selected_tids: Vec<i64> = all_threads
            .iter()
            .filter(|t| !t.is_ad)
            .take(max_threads)
            .map(|t| t.tid)
            .collect();

        let thread_sem = Arc::new(tokio::sync::Semaphore::new(6));
        let detail_results = futures_util::future::join_all(selected_tids.into_iter().map(|tid| {
            let sem = thread_sem.clone();
            let tieba = self.tieba.clone();
            let bduss_c = bduss.clone();
            async move {
                let _permit = sem.acquire_owned().await.ok()?;
                tieba.get_posts(tid, 1, false, &bduss_c).await.ok()
            }
        }))
        .await;

        let mut scanned_threads: u32 = 0;
        let mut thread_details = Vec::new();
        for detail in detail_results.into_iter().flatten() {
            scanned_threads += 1;
            thread_details.push(detail);
        }

        // 4. 按归一化 portrait（回退 user_id / user_name）去重、排除本人与吧务、聚合本吧发言样本
        #[derive(Clone)]
        struct CandidateSample {
            tid: i64,
            title: String,
            excerpt: String,
            is_op: bool,
        }
        struct CandidateBucket {
            key: String,
            target: String,
            user_id: i64,
            portrait: String,
            user_name: String,
            nick_name: String,
            level: u32,
            is_bawu: bool,
            appearances: u32,
            text_richness: usize,
            in_forum_samples: Vec<CandidateSample>,
            seen_sample_keys: HashSet<(i64, String)>,
        }

        let mut buckets: HashMap<String, CandidateBucket> = HashMap::new();
        let mut observed_aliases: Vec<crate::db::ObservedUserAlias> = Vec::new();

        let mut record_author = |author: &tieba_prime_domain::AuthorBrief,
                                 tid: i64,
                                 title: &str,
                                 excerpt_raw: &str,
                                 is_op: bool| {
            observed_aliases.push(crate::db::ObservedUserAlias {
                portrait: author.portrait.clone(),
                user_id: author.user_id,
                tieba_uid: author.tieba_uid,
                user_name: author.user_name.clone(),
                nick_name: author.nick_name.clone(),
            });
            let norm_portrait = normalize_harvest_portrait(&author.portrait);
            let norm_portrait_lower = norm_portrait.to_ascii_lowercase();
            let user_name_trim = author.user_name.trim();
            let user_name_lower = user_name_trim.to_ascii_lowercase();

            // 排除当前登录账号本人
            if (!norm_portrait_lower.is_empty() && self_portraits.contains(&norm_portrait_lower))
                || (author.user_id > 0 && self_uids.contains(&author.user_id))
                || (!user_name_lower.is_empty() && self_names.contains(&user_name_lower))
            {
                return;
            }

            let is_bawu = author.is_bawu
                || (!norm_portrait_lower.is_empty() && bawu_portraits.contains(&norm_portrait_lower))
                || (author.user_id > 0 && bawu_uids.contains(&author.user_id))
                || (!user_name_lower.is_empty() && bawu_names.contains(&user_name_lower));
            if exclude_managed_mods && is_bawu {
                return;
            }

            let (key, target) = if !norm_portrait.is_empty() {
                (format!("p:{norm_portrait_lower}"), norm_portrait.clone())
            } else if author.user_id > 0 {
                (format!("u:{}", author.user_id), author.user_id.to_string())
            } else if !user_name_trim.is_empty() {
                (format!("n:{user_name_lower}"), user_name_trim.to_string())
            } else {
                return;
            };

            let clean_title = sanitize_harvest_text(title, 80);
            let raw_body = if excerpt_raw.trim().is_empty() {
                title
            } else {
                excerpt_raw
            };
            let clean_excerpt = sanitize_harvest_text(raw_body, 120);

            let entry = buckets.entry(key.clone()).or_insert_with(|| CandidateBucket {
                key,
                target,
                user_id: author.user_id,
                portrait: norm_portrait.clone(),
                user_name: sanitize_harvest_text(user_name_trim, 64),
                nick_name: sanitize_harvest_text(
                    if author.nick_name.trim().is_empty() {
                        user_name_trim
                    } else {
                        author.nick_name.trim()
                    },
                    64,
                ),
                level: author.level,
                is_bawu,
                appearances: 0,
                text_richness: 0,
                in_forum_samples: Vec::new(),
                seen_sample_keys: HashSet::new(),
            });

            entry.appearances += 1;
            if entry.user_id <= 0 && author.user_id > 0 {
                entry.user_id = author.user_id;
            }
            if entry.portrait.is_empty() && !norm_portrait.is_empty() {
                entry.portrait = norm_portrait;
                entry.target = entry.portrait.clone();
            }
            if entry.user_name.is_empty() && !user_name_trim.is_empty() {
                entry.user_name = sanitize_harvest_text(user_name_trim, 64);
            }
            if entry.nick_name.is_empty() && !author.nick_name.trim().is_empty() {
                entry.nick_name = sanitize_harvest_text(author.nick_name.trim(), 64);
            }
            if author.level > entry.level {
                entry.level = author.level;
            }
            entry.is_bawu |= is_bawu;

            if !clean_excerpt.is_empty()
                && entry.in_forum_samples.len() < 6
                && entry.seen_sample_keys.insert((tid, clean_excerpt.clone()))
            {
                entry.text_richness += clean_excerpt.chars().count();
                entry.in_forum_samples.push(CandidateSample {
                    tid,
                    title: clean_title,
                    excerpt: clean_excerpt,
                    is_op,
                });
            }
        };

        for t in &all_threads {
            if t.is_ad {
                continue;
            }
            record_author(&t.author, t.tid, &t.title, &t.snippet, true);
        }
        for detail in &thread_details {
            let tid = detail.thread.tid;
            let title = &detail.thread.title;
            for post in &detail.posts {
                let is_op = post.is_thread_author || post.floor == 1;
                record_author(&post.author, tid, title, &post.content, is_op);
                for comment in &post.comments {
                    record_author(&comment.author, tid, title, &comment.content, false);
                }
            }
        }

        let total_unique_users_found = buckets.len();
        let mut ranked: Vec<CandidateBucket> = buckets.into_values().collect();
        ranked.sort_by(|a, b| {
            b.appearances
                .cmp(&a.appearances)
                .then_with(|| b.text_richness.cmp(&a.text_richness))
                .then_with(|| b.level.cmp(&a.level))
                .then_with(|| a.key.cmp(&b.key))
        });
        ranked.truncate(max_users);

        // 5. 本地数据库标注白名单与目标吧循封状态
        let portraits_for_notes: Vec<String> = ranked
            .iter()
            .filter(|c| !c.portrait.is_empty())
            .map(|c| c.portrait.clone())
            .collect();
        let mut whitelist_set: HashSet<String> = HashSet::new();
        if !portraits_for_notes.is_empty()
            && let Ok(notes) = self.store.list_user_notes_by_portraits(&portraits_for_notes).await
        {
            for (p, note) in notes {
                if is_whitelisted_note(&note) {
                    whitelist_set.insert(normalize_harvest_portrait(&p).to_ascii_lowercase());
                }
            }
        }

        let mut loop_banned_portraits: HashSet<String> = HashSet::new();
        let mut loop_banned_uids: HashSet<i64> = HashSet::new();
        if let Some(tfid) = target_forum_fid
            && let Ok(tasks) = self.store.list_loop_bans(Some(tfid)).await
        {
            for task in tasks {
                if task.status == tieba_prime_domain::LoopBanStatus::Active {
                    let np = normalize_harvest_portrait(&task.portrait).to_ascii_lowercase();
                    if !np.is_empty() {
                        loop_banned_portraits.insert(np);
                    }
                    if task.user_id > 0 {
                        loop_banned_uids.insert(task.user_id);
                    }
                }
            }
        }

        // 6. 并发拉取跨吧近期历史发言样本（Semaphore = 8，单人软超时 2500ms，复用 60s singleflight 缓存）
        let history_lists: Vec<Vec<Value>> = if sample_posts_per_user > 0 && !ranked.is_empty() {
            let history_sem = Arc::new(tokio::sync::Semaphore::new(8));
            futures_util::future::join_all(ranked.iter().map(|cand| {
                let sem = history_sem.clone();
                let tieba = self.tieba.clone();
                let bduss_c = bduss.clone();
                let query_id = if !cand.portrait.is_empty() {
                    cand.portrait.clone()
                } else if cand.user_id > 0 {
                    cand.user_id.to_string()
                } else {
                    cand.user_name.clone()
                };
                async move {
                    if query_id.is_empty() {
                        return Vec::new();
                    }
                    let Ok(_permit) = sem.acquire_owned().await else {
                        return Vec::new();
                    };
                    let fetched = tokio::time::timeout(
                        std::time::Duration::from_millis(2500),
                        tieba.get_user_posts(&query_id, 1, &bduss_c),
                    )
                    .await;
                    match fetched {
                        Ok(Ok(posts)) => posts
                            .into_iter()
                            .take(sample_posts_per_user)
                            .map(|p| {
                                let raw_excerpt = if p.content.trim().is_empty() {
                                    p.title.as_str()
                                } else {
                                    p.content.as_str()
                                };
                                json!({
                                    "fname": sanitize_harvest_text(&p.fname, 40),
                                    "title": sanitize_harvest_text(&p.title, 80),
                                    "excerpt": sanitize_harvest_text(raw_excerpt, 120),
                                })
                            })
                            .collect(),
                        _ => Vec::new(),
                    }
                }
            }))
            .await
        } else {
            vec![Vec::new(); ranked.len()]
        };

        let mut candidates_json = Vec::with_capacity(ranked.len());
        for (cand, history_samples) in ranked.into_iter().zip(history_lists) {
            let np_lower = cand.portrait.to_ascii_lowercase();
            let in_whitelist = !np_lower.is_empty() && whitelist_set.contains(&np_lower);
            let already_loop_banned = target_forum_fid.is_some()
                && ((!np_lower.is_empty() && loop_banned_portraits.contains(&np_lower))
                    || (cand.user_id > 0 && loop_banned_uids.contains(&cand.user_id)));
            let in_forum_samples: Vec<Value> = cand
                .in_forum_samples
                .into_iter()
                .map(|s| {
                    json!({
                        "tid": s.tid,
                        "title": s.title,
                        "excerpt": s.excerpt,
                        "is_op": s.is_op,
                    })
                })
                .collect();

            candidates_json.push(json!({
                "target": cand.target,
                "user_id": cand.user_id,
                "portrait": cand.portrait,
                "user_name": cand.user_name,
                "nick_name": cand.nick_name,
                "level": cand.level,
                "is_bawu": cand.is_bawu,
                "in_whitelist": in_whitelist,
                "already_loop_banned": already_loop_banned,
                "in_forum_samples": in_forum_samples,
                "history_samples": history_samples,
            }));
        }

        let clean_fname = sanitize_harvest_text(&fname, 64);
        let returned_candidates = candidates_json.len();
        let elapsed_ms = started.elapsed().as_millis() as u64;

        let summary = format!(
            "已采集 {}吧（{} 页列表、{} 帖楼层），发现 {} 位活跃用户，返回 {} 位候选人（耗时 {}ms）",
            clean_fname,
            scanned_pages,
            scanned_threads,
            total_unique_users_found,
            returned_candidates,
            elapsed_ms
        );

        let payload = json!({
            "fid": fid,
            "fname": clean_fname,
            "scanned_pages": scanned_pages,
            "scanned_threads": scanned_threads,
            "total_unique_users_found": total_unique_users_found,
            "returned_candidates": returned_candidates,
            "elapsed_ms": elapsed_ms,
            "candidates": candidates_json,
            "analysis_hint": "请逐人核验本吧与跨吧发言语义，明确区分真实认同者与抨击、反串或路过用户；跳过白名单与证据不足对象，确认后调用单次批量封禁并加入循环封禁，生成一张合并操作确认卡供用户复核剔除后执行。"
        });

        self.spawn_record_author_aliases(observed_aliases);
        Ok((summary, payload))
    }

}

pub(super) fn normalize_harvest_portrait(portrait: &str) -> String {
    let trimmed = portrait.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed.split('?').next().unwrap_or(trimmed).trim().to_string()
}

/// 清理外部贴吧文本：压缩空白、防指令注入边界转义，并截断到 max_chars 字以内
pub(crate) fn sanitize_harvest_text(raw: &str, max_chars: usize) -> String {
    let compact = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if compact.is_empty() {
        return String::new();
    }
    let escaped = tieba_prime_engine::escape_boundary_tags(&compact);
    let mut chars = escaped.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let keep = max_chars.saturating_sub(1);
        let prefix: String = truncated.chars().take(keep).collect();
        format!("{prefix}…")
    } else {
        truncated
    }
}

