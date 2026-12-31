//! Forum patrol loop, interest radar deduplication, QR extraction, and multi-preset rule evaluation.

use super::*;

const MAX_PATROL_THREADS_FOR_REPLIES: usize = 5;
const MAX_PATROL_COMMENTS_PER_THREAD: usize = 3;
const MAX_PATROL_IMAGES_PER_ITEM: usize = 3;
const MAX_PATROL_FIRST_FLOOR_HYDRATES: usize = 6;


const RADAR_DEDUP_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(60);

impl AppState {
    /// 基于 `(forum_fid, tid)` 的冷却去重窗口，防止兴趣雷达 50ms 双发风暴。
    pub(crate) fn should_emit_radar_alert(&self, fid: i64, tid: i64) -> bool {
        let now = Instant::now();
        let mut map = self.radar_dedup.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, ts| now.saturating_duration_since(*ts) < RADAR_DEDUP_COOLDOWN);
        if map.contains_key(&(fid, tid)) {
            return false;
        }
        if map.len() >= 2048
            && let Some(oldest_key) = map.iter().min_by_key(|(_, ts)| *ts).map(|(k, _)| *k)
        {
            map.remove(&oldest_key);
        }
        map.insert((fid, tid), now);
        true
    }
}


impl AppState {
    pub(super) async fn resolve_patrol_user_protection(
        &self,
        portrait: &str,
        author_is_bawu: bool,
        bawu_members: Option<&[tieba_prime_tieba::BawuMember]>,
    ) -> (bool, Vec<String>) {
        let norm_portrait = normalize_portrait(portrait);
        let is_bawu = author_is_bawu
            || bawu_members.is_some_and(|list| {
                list.iter().any(|b| {
                    let norm_b = normalize_portrait(&b.portrait);
                    !norm_portrait.is_empty() && !norm_b.is_empty() && norm_b == norm_portrait
                })
            });
        // R8-P2-01: 数据库异常时 fail-closed（按受保护处理，避免巡检静默误伤白名单用户）
        let (user_note, note_db_error) = if !portrait.is_empty() {
            match self.store.get_user_note(portrait).await {
                Ok(opt) => (opt, false),
                Err(err) => {
                    tracing::warn!(portrait, "巡检校验白名单失败，已按受保护跳过：{err}");
                    (None, true)
                }
            }
        } else {
            (None, false)
        };
        let is_whitelisted_note = note_db_error || user_note.as_ref().is_some_and(|n| n.is_whitelisted);
        let user_tags = user_note.map(|n| n.tags).unwrap_or_default();
        let is_protected = is_bawu
            || is_whitelisted_note
            || user_tags
                .iter()
                .any(|tag| tag == "白名单" || tag == "whitelist");
        (is_protected, user_tags)
    }

    /// 在独立子任务里巡检一个吧：即使内部崩溃也只影响这一次，不会停掉整个巡检循环
    pub async fn run_patrol_isolated(&self, fid: i64) -> Result<PatrolRunSummary> {
        let state = self.clone();
        // 巡检走后台读通道，不与用户浏览争抢额度
        let run = async move {
            tieba_prime_tieba::with_background_read_lane(state.run_patrol_for_forum(fid)).await
        };
        match tokio::spawn(run).await {
            Ok(result) => result,
            Err(err) => {
                tracing::error!(fid, panicked = err.is_panic(), "单吧巡检异常中断，已跳过本轮");
                self.record_audit(
                    "scheduler",
                    "patrol_aborted",
                    &fid.to_string(),
                    false,
                    "本轮巡检异常中断，已跳过，其他贴吧不受影响",
                )
                .await;
                Err(anyhow!("本轮巡检异常中断，请稍后重试"))
            }
        }
    }

    fn compute_age_days(now_ts: i64, ts: i64) -> Option<u32> {
        if ts <= 0 {
            return None;
        }
        Some((now_ts.saturating_sub(ts).max(0) / 86_400) as u32)
    }

    async fn collect_patrol_qr_texts(&self, image_urls: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for url in image_urls.iter().take(4) {
            match self.qr_scanner.scan_url(url).await {
                Ok(texts) => {
                    for t in texts {
                        if !t.is_empty() && !out.contains(&t) {
                            out.push(t);
                        }
                    }
                }
                Err(err) => {
                    tracing::debug!(error = %err, "巡检二维码扫描跳过");
                }
            }
        }
        out
    }

    pub async fn run_patrol_for_forum(&self, fid: i64) -> Result<PatrolRunSummary> {
        let started_at = Utc::now();
        let timer = Instant::now();
        let forum = self
            .store
            .get_forum(fid)
            .await?
            .ok_or_else(|| anyhow!("未找到目标贴吧 fid={fid}"))?;
        let mut summary = PatrolRunSummary {
            fid,
            fname: forum.fname.clone(),
            ..Default::default()
        };
        if self.is_patrol_paused() {
            return Ok(summary);
        }
        // R3-P1-12: 按 fid 加 in-flight RAII 互斥守卫，防止定时巡检与手动触发并发重入
        let Some(_patrol_guard) = self.patrol_in_flight.try_acquire(fid) else {
            tracing::debug!(fid, "该贴吧巡检正在执行中，跳过重复触发");
            return Ok(summary);
        };

        let (read_acc_id, read_bduss, _read_stoken) = self.auth_tuple_for_read(None).await?;
        let presets = self.store.list_rule_presets().await?;
        let patrol_presets: Vec<RulePreset> = presets
            .iter()
            .filter(|p| {
                p.enabled
                    && p.scope == RuleScope::ForumPatrol
                    && (forum.active_preset_id.as_deref() == Some(p.id.as_str())
                        || p.forum_fids.is_empty()
                        || p.forum_fids.contains(&fid))
            })
            .cloned()
            .collect();
        let radar_presets: Vec<RulePreset> = presets
            .iter()
            .filter(|p| {
                p.enabled
                    && p.scope == RuleScope::InterestRadar
                    && (p.forum_fids.is_empty() || p.forum_fids.contains(&fid))
            })
            .cloned()
            .collect();
        if patrol_presets.is_empty() && radar_presets.is_empty() {
            return Ok(summary);
        }

        let cleaners = self.store.list_text_cleaners().await?;
        let lore = self.store.list_lore_entries().await?;
        let forum_profile = self
            .store
            .get_forum_analysis_profile(fid)
            .await
            .ok()
            .flatten();
        let bawu_members = self.tieba.get_bawu_info(fid).await.ok();
        let roster_ok = bawu_members.is_some();
        let own_identities = self.store.list_account_identities().await?;
        let last_cursor = self.store.get_patrol_cursor(fid).await?.unwrap_or(0);
        let mut max_tid = last_cursor;
        let now_ts = Utc::now().timestamp();
        let need_qr_scan = patrol_presets
            .iter()
            .chain(radar_presets.iter())
            .any(|p| p.quick_condition.detect_qr_code);
        let flood_window_secs = patrol_presets
            .iter()
            .chain(radar_presets.iter())
            .filter_map(|p| p.quick_condition.flood_window_secs)
            .max()
            .unwrap_or(60);

        let mut had_transient_error = false;
        let mut reply_scan_candidates: Vec<ThreadSummary> = Vec::new();
        let mut first_floor_hydrates = 0usize;
        let mut cached_first_pages: HashMap<i64, ThreadDetail> = HashMap::new();
        let mut run_status = "completed".to_string();

        // 1. 抓取主题帖（纯本吧按回复排序 sort = 0；sort = 5 为百度跨吧推荐流）
        for page in 1..=3u32 {
            let page_res = match self
                .tieba
                .get_threads(fid, &forum.fname, page, 0, &read_bduss)
                .await
            {
                Ok(res) => {
                    self.record_read_success(&read_acc_id);
                    res
                }
                Err(err) => {
                    self.record_read_error(&read_acc_id, &err);
                    tracing::warn!(fid, page, err = %err, "巡检抓取主题列表失败");
                    had_transient_error = true;
                    if page == 1 {
                        run_status = "error".to_string();
                    }
                    break;
                }
            };
            let reached_cursor =
                last_cursor > 0 && page_res.items.iter().all(|t| t.tid <= last_cursor);

            for t in &page_res.items {
                if t.is_ad {
                    continue;
                }
                max_tid = max_tid.max(t.tid);
                if t.reply_num > 0
                    && reply_scan_candidates.len() < MAX_PATROL_THREADS_FOR_REPLIES * 2
                {
                    reply_scan_candidates.push(t.clone());
                }

                let item_key = format!("t:{fid}:{}", t.tid);
                let already_seen = self.store.is_patrol_seen(&item_key).await.unwrap_or(false);
                if already_seen {
                    summary.skipped_seen += 1;
                    continue;
                }

                summary.scanned += 1;
                let mut body_text = t.snippet.clone();
                let mut image_urls: Vec<String> =
                    t.images.iter().map(|m| m.origin_url.clone()).collect();
                if looks_like_truncated_snippet(&t.snippet)
                    && first_floor_hydrates < MAX_PATROL_FIRST_FLOOR_HYDRATES
                {
                    first_floor_hydrates += 1;
                    match self.tieba.get_posts(t.tid, 1, false, &read_bduss).await {
                        Ok(detail) => {
                            self.record_read_success(&read_acc_id);
                            if let Some(first) = detail.posts.iter().find(|p| p.floor == 1) {
                                if !first.content.trim().is_empty() {
                                    body_text = first.content.clone();
                                }
                                if !first.images.is_empty() {
                                    image_urls = first
                                        .images
                                        .iter()
                                        .map(|m| m.origin_url.clone())
                                        .collect();
                                }
                            }
                            if detail.total_pages <= 1 {
                                cached_first_pages.insert(t.tid, detail);
                            }
                        }
                        Err(err) => {
                            self.record_read_error(&read_acc_id, &err);
                            tracing::debug!(fid, tid = t.tid, err = %err, "巡检补拉 1F 完整正文失败，降级使用列表摘要");
                        }
                    }
                }
                let (is_protected, user_tags) = self
                    .resolve_patrol_user_protection(
                        &t.author.portrait,
                        t.author.is_bawu,
                        bawu_members.as_deref(),
                    )
                    .await;
                let content_text = format!("{}\n{}", t.title, body_text);
                let qr_texts = if need_qr_scan && !image_urls.is_empty() {
                    self.collect_patrol_qr_texts(&image_urls).await
                } else {
                    Vec::new()
                };
                let ctx = EvalContext {
                    fid,
                    forum_name: forum.fname.clone(),
                    thread_title: t.title.clone(),
                    parent_content: None,
                    content: content_text.clone(),
                    content_type: "thread".to_string(),
                    author_name: t.author.nick_name.clone(),
                    author_level: t.author.level,
                    author_ip: t.author.ip_location.clone(),
                    user_tags,
                    has_images: !image_urls.is_empty(),
                    has_external_links: tieba_prime_engine::has_external_link(&content_text),
                    is_protected_user: is_protected,
                    qr_texts,
                    thread_age_days: Self::compute_age_days(now_ts, t.create_time),
                    inactive_days: Self::compute_age_days(now_ts, t.last_time.max(t.create_time)),
                    is_top: t.is_top,
                    is_good: t.is_good,
                    forum_profile: forum_profile.clone(),
                    ..Default::default()
                };

                let item_transient = self
                    .evaluate_patrol_item_all_presets(
                        &item_key,
                        &forum,
                        t.tid,
                        None,
                        None,
                        Some(1),
                        &t.author.portrait,
                        &image_urls,
                        &ctx,
                        &patrol_presets,
                        &radar_presets,
                        &cleaners,
                        &lore,
                        roster_ok,
                        &own_identities,
                        &mut summary,
                    )
                    .await;
                if item_transient {
                    had_transient_error = true;
                } else {
                    let _ = self.store.mark_patrol_seen(&item_key, fid).await;
                }
            }

            if reached_cursor || !page_res.has_more {
                break;
            }
        }

        // 2. 增量扫描 2F+ 回复与楼中楼（每轮最多 5 个活跃主题，防止触发百度限流）
        let mut scanned_reply_threads = 0usize;
        for t in reply_scan_candidates {
            if scanned_reply_threads >= MAX_PATROL_THREADS_FOR_REPLIES || self.is_patrol_paused() {
                break;
            }
            let last_replies = self
                .store
                .get_patrol_watermark(fid, t.tid)
                .await
                .ok()
                .flatten()
                .unwrap_or(0);
            if t.reply_num <= last_replies {
                continue;
            }
            scanned_reply_threads += 1;
            let last_page = ((t.reply_num.max(1) - 1) / 30 + 1) as u32;
            let detail = if last_page == 1
                && let Some(cached) = cached_first_pages.remove(&t.tid)
            {
                cached
            } else {
                match self
                    .tieba
                    .get_posts(t.tid, last_page, false, &read_bduss)
                    .await
                {
                    Ok(d) => {
                        self.record_read_success(&read_acc_id);
                        d
                    }
                    Err(err) => {
                        self.record_read_error(&read_acc_id, &err);
                        tracing::warn!(fid, tid = t.tid, err = %err, "巡检抓取楼层回复失败");
                        had_transient_error = true;
                        continue;
                    }
                }
            };
            let mut thread_had_error = false;
            let mut comment_fetches = 0usize;
            for post in &detail.posts {
                if post.floor <= 1 {
                    continue;
                }
                let post_key = format!("p:{fid}:{}:{}", t.tid, post.pid);
                if !self.store.is_patrol_seen(&post_key).await.unwrap_or(false) {
                    summary.scanned_replies += 1;
                    let image_urls: Vec<String> =
                        post.images.iter().map(|m| m.origin_url.clone()).collect();
                    let (is_protected, user_tags) = self
                        .resolve_patrol_user_protection(
                            &post.author.portrait,
                            post.author.is_bawu,
                            bawu_members.as_deref(),
                        )
                        .await;
                    let parent_ctx = format!("主题：{}", t.title);
                    let post_author_key = if post.author.portrait.is_empty() {
                        &post.author.nick_name
                    } else {
                        &post.author.portrait
                    };
                    let post_ts = if post.create_time > 0 {
                        post.create_time
                    } else {
                        now_ts
                    };
                    let flood_count = self.author_floor_window.lock().await.record(
                        fid,
                        t.tid,
                        post_author_key,
                        post_ts,
                        flood_window_secs,
                        &post.content,
                    );
                    let qr_texts = if need_qr_scan && !image_urls.is_empty() {
                        self.collect_patrol_qr_texts(&image_urls).await
                    } else {
                        Vec::new()
                    };
                    let ctx = EvalContext {
                        fid,
                        forum_name: forum.fname.clone(),
                        thread_title: t.title.clone(),
                        parent_content: Some(parent_ctx),
                        content: post.content.clone(),
                        content_type: "post".to_string(),
                        author_name: post.author.nick_name.clone(),
                        author_level: post.author.level,
                        author_ip: post.author.ip_location.clone(),
                        user_tags,
                        has_images: !image_urls.is_empty(),
                        has_external_links: tieba_prime_engine::has_external_link(&post.content),
                        is_protected_user: is_protected,
                        qr_texts,
                        thread_age_days: Self::compute_age_days(now_ts, t.create_time),
                        inactive_days: Self::compute_age_days(now_ts, t.last_time.max(t.create_time)),
                        is_top: t.is_top,
                        is_good: t.is_good,
                        flood_count: Some(flood_count),
                        flood_window_secs: Some(flood_window_secs),
                        forum_profile: forum_profile.clone(),
                    };
                    let transient = self
                        .evaluate_patrol_item_all_presets(
                            &post_key,
                            &forum,
                            t.tid,
                            Some(post.pid),
                            None,
                            Some(post.floor),
                            &post.author.portrait,
                            &image_urls,
                            &ctx,
                            &patrol_presets,
                            &radar_presets,
                            &cleaners,
                            &lore,
                            roster_ok,
                            &own_identities,
                            &mut summary,
                        )
                        .await;
                    if transient {
                        thread_had_error = true;
                        had_transient_error = true;
                    } else {
                        let _ = self.store.mark_patrol_seen(&post_key, fid).await;
                    }
                }

                // 楼中楼增量巡检
                if post.sub_comment_num > 0 && comment_fetches < MAX_PATROL_COMMENTS_PER_THREAD {
                    comment_fetches += 1;
                    let needs_full_fetch = post.comments.is_empty()
                        || post.sub_comment_num > post.comments.len() as i64;
                    let comments = if !needs_full_fetch {
                        post.comments.clone()
                    } else {
                        match self
                            .tieba
                            .get_comments(t.tid, post.pid, 1, &read_bduss)
                            .await
                        {
                            Ok(pg) => {
                                self.record_read_success(&read_acc_id);
                                if pg.items.is_empty() {
                                    post.comments.clone()
                                } else {
                                    pg.items
                                }
                            }
                            Err(err) => {
                                self.record_read_error(&read_acc_id, &err);
                                thread_had_error = true;
                                post.comments.clone()
                            }
                        }
                    };
                    for c in comments {
                        let c_key = format!("c:{fid}:{}:{}:{}", t.tid, post.pid, c.cid);
                        if self.store.is_patrol_seen(&c_key).await.unwrap_or(false) {
                            continue;
                        }
                        summary.scanned_replies += 1;
                        let (is_protected, user_tags) = self
                            .resolve_patrol_user_protection(
                                &c.author.portrait,
                                c.author.is_bawu,
                                bawu_members.as_deref(),
                            )
                            .await;
                        let parent_ctx = format!("{}F 原楼：{}", post.floor, post.content);
                        let comment_author_key = if c.author.portrait.is_empty() {
                            &c.author.nick_name
                        } else {
                            &c.author.portrait
                        };
                        let comment_ts = if c.create_time > 0 {
                            c.create_time
                        } else {
                            now_ts
                        };
                        let flood_count = self.author_floor_window.lock().await.record(
                            fid,
                            t.tid,
                            comment_author_key,
                            comment_ts,
                            flood_window_secs,
                            &c.content,
                        );
                        let ctx = EvalContext {
                            fid,
                            forum_name: forum.fname.clone(),
                            thread_title: t.title.clone(),
                            parent_content: Some(parent_ctx),
                            content: c.content.clone(),
                            content_type: "comment".to_string(),
                            author_name: c.author.nick_name.clone(),
                            author_level: c.author.level,
                            author_ip: c.author.ip_location.clone(),
                            user_tags,
                            has_images: false,
                            has_external_links: tieba_prime_engine::has_external_link(&c.content),
                            is_protected_user: is_protected,
                            thread_age_days: Self::compute_age_days(now_ts, t.create_time),
                            inactive_days: Self::compute_age_days(now_ts, t.last_time.max(t.create_time)),
                            is_top: t.is_top,
                            is_good: t.is_good,
                            flood_count: Some(flood_count),
                            flood_window_secs: Some(flood_window_secs),
                            qr_texts: Vec::new(),
                            forum_profile: forum_profile.clone(),
                        };
                        let transient = self
                            .evaluate_patrol_item_all_presets(
                                &c_key,
                                &forum,
                                t.tid,
                                Some(post.pid),
                                Some(c.cid),
                                Some(post.floor),
                                &c.author.portrait,
                                &[],
                                &ctx,
                                &patrol_presets,
                                &radar_presets,
                                &cleaners,
                                &lore,
                                roster_ok,
                                &own_identities,
                                &mut summary,
                            )
                            .await;
                        if transient {
                            thread_had_error = true;
                            had_transient_error = true;
                        } else {
                            let _ = self.store.mark_patrol_seen(&c_key, fid).await;
                        }
                    }
                }
            }
            if !thread_had_error {
                let _ = self
                    .store
                    .upsert_patrol_watermark(fid, t.tid, t.reply_num)
                    .await;
            }
        }

        if !had_transient_error && max_tid > last_cursor {
            let _ = self.store.set_patrol_cursor(fid, max_tid).await;
        }
        summary.duration_ms = timer.elapsed().as_millis() as u64;

        let _ = self
            .store
            .insert_patrol_run(&PatrolRunRecord {
                id: Uuid::new_v4().to_string(),
                fid,
                forum_name: forum.fname.clone(),
                started_at,
                scanned_threads: summary.scanned,
                scanned_replies: summary.scanned_replies,
                scanned_images: summary.scanned_images,
                cache_hits: summary.cache_hits,
                llm_calls: summary.llm_calls,
                queued_reviews: summary.review_added,
                auto_executed: summary.auto_executed,
                radar_alerts: summary.radar_alerts,
                duration_ms: summary.duration_ms,
                status: run_status,
            })
            .await;

        Ok(summary)
    }

    #[allow(clippy::too_many_arguments)]
    async fn evaluate_patrol_item_all_presets(
        &self,
        item_key: &str,
        forum: &Forum,
        tid: i64,
        pid: Option<i64>,
        cid: Option<i64>,
        floor: Option<i64>,
        author_portrait: &str,
        image_urls: &[String],
        ctx: &EvalContext,
        patrol_presets: &[RulePreset],
        radar_presets: &[RulePreset],
        cleaners: &[TextCleaner],
        lore: &[LoreEntry],
        roster_ok: bool,
        own_identities: &[(String, i64)],
        summary: &mut PatrolRunSummary,
    ) -> bool {
        let fid = forum.fid;
        let mut had_transient_error = false;

        // InterestRadar 后台关注雷达：仅提醒通知，绝不触发封禁或删帖
        for rpreset in radar_presets {
            let radar_key = format!("radar:{}:{item_key}", rpreset.id);
            if self.store.is_patrol_seen(&radar_key).await.unwrap_or(false) {
                continue;
            }
            let req = RuleTestRequest {
                preset_id: Some(rpreset.id.clone()),
                preset_override: None,
                fid: Some(fid),
                forum_name: forum.fname.clone(),
                thread_title: ctx.thread_title.clone(),
                parent_content: ctx.parent_content.clone(),
                content: ctx.content.clone(),
                author_name: ctx.author_name.clone(),
                author_level: ctx.author_level,
                author_ip: ctx.author_ip.clone(),
                run_model: false,
            };
            if let Ok(res) = RuleEngine::test_rule(&req, rpreset, cleaners, lore, None, None).await
                && res.quick_filter_matched
            {
                summary.radar_alerts += 1;
                let msg = format!(
                    "{}吧 · 兴趣雷达「{}」命中：「{}」",
                    forum.fname, rpreset.name, ctx.thread_title
                );
                self.ws.publish(WsEvent::PatrolLog {
                    fid,
                    fname: forum.fname.clone(),
                    level: "info".to_string(),
                    message: msg.clone(),
                    tid: Some(tid),
                    pid,
                });
                self.dispatch_notification(NotificationPayload {
                    event_type: NotificationEventType::InterestRadarHit,
                    fid,
                    fname: forum.fname.clone(),
                    title: format!("关注雷达命中 · {}", rpreset.name),
                    body: msg,
                    deep_link: Some(json!({ "kind": "thread", "fid": fid, "tid": tid })),
                    review_item_id: None,
                    created_at: Utc::now(),
                })
                .await;
                let _ = self.store.mark_patrol_seen(&radar_key, fid).await;
            }
        }

        // ForumPatrol 吧务巡检规则
        for preset in patrol_presets {
            let role = if preset.model_role.is_empty() {
                "fast"
            } else {
                preset.model_role.as_str()
            };
            let routed_opt = self
                .build_routed_llm_for_role(role, None)
                .await
                .ok()
                .flatten();
            let before_cache = self.rule_engine.decision_cache().stats();

            let outcome = if let Some((adapter, primary)) = &routed_opt {
                let parts = if !image_urls.is_empty() && primary.provider.supports_vision {
                    let fetched = fetch_tieba_images_as_parts(
                        image_urls,
                        MAX_PATROL_IMAGES_PER_ITEM,
                        2 * 1024 * 1024,
                    )
                    .await;
                    summary.scanned_images += fetched.len() as u32;
                    fetched
                } else {
                    Vec::new()
                };
                self.rule_engine
                    .evaluate_patrol_item_cached(
                        ctx,
                        preset,
                        cleaners,
                        lore,
                        &self.breaker,
                        Some(adapter.as_ref()),
                        Some(primary),
                        Utc::now(),
                        parts,
                    )
                    .await
            } else {
                self.rule_engine
                    .evaluate_patrol_item_cached(
                        ctx,
                        preset,
                        cleaners,
                        lore,
                        &self.breaker,
                        None,
                        None,
                        Utc::now(),
                        Vec::new(),
                    )
                    .await
            };

            let after_cache = self.rule_engine.decision_cache().stats();
            if after_cache.hits > before_cache.hits {
                summary.cache_hits += (after_cache.hits - before_cache.hits) as u32;
            }
            if after_cache.misses > before_cache.misses && routed_opt.is_some() {
                summary.llm_calls += (after_cache.misses - before_cache.misses) as u32;
            }

            let outcome = match outcome {
                Ok(o) => o,
                Err(err) => {
                    tracing::warn!(fid, preset = %preset.id, err = %err, "巡检规则执行失败");
                    had_transient_error = true;
                    continue;
                }
            };

            let build_review =
                |res: &RuleTestResult, status: ReviewItemStatus, reason_override: Option<String>| {
                    let verdict = res.verdict.as_ref();
                    let review = ReviewQueueItem {
                        id: Uuid::new_v4().to_string(),
                        fid,
                        fname: forum.fname.clone(),
                        tid,
                        pid,
                        cid,
                        floor,
                        portrait: author_portrait.to_string(),
                        author_name: ctx.author_name.clone(),
                        author_level: ctx.author_level,
                        thread_title: ctx.thread_title.clone(),
                        content: ctx.content.chars().take(400).collect(),
                        preset_name: preset.name.clone(),
                        matched_lore_titles: res.matched_lore_titles.clone(),
                        category: verdict
                            .map(|v| v.category.clone())
                            .unwrap_or_else(|| "规则命中".to_string()),
                        confidence: verdict.map(|v| v.confidence).unwrap_or(0.8),
                        reason: reason_override
                            .or_else(|| {
                                verdict
                                    .map(|v| v.reason.clone())
                                    .filter(|s| !s.trim().is_empty())
                            })
                            .unwrap_or_else(|| format_action_label(&res.final_action).to_string()),
                        suggested_action: verdict
                            .map(|v| v.suggested_action.clone())
                            .unwrap_or_else(|| preset.action.moderation_action.clone()),
                        suggested_block_days: preset.action.block_days,
                        status,
                        account_id: forum.managed_by_account_id.clone(),
                        created_at: Utc::now(),
                    };
                    let enrichment = ReviewEnrichment {
                        parent_content: ctx.parent_content.clone(),
                        cleaned_content: Some(res.cleaned_content.clone()),
                        image_urls: image_urls.to_vec(),
                    };
                    (review, enrichment)
                };

            match outcome {
                PatrolOutcome::Skipped { .. } => {}
                PatrolOutcome::DryRunMatched { result } => {
                    summary.dry_run_matched += 1;
                    let detail = result
                        .verdict
                        .as_ref()
                        .map(|v| v.reason.trim().to_string())
                        .filter(|s| !s.is_empty() && s != "dry_run_match")
                        .unwrap_or_else(|| format_action_label(&result.final_action).to_string());
                    let summary_tail = if detail == "仅试跑命中，未实际处置" {
                        "仅演练未实际处置"
                    } else {
                        detail.as_str()
                    };
                    self.ws.publish(WsEvent::PatrolLog {
                        fid,
                        fname: forum.fname.clone(),
                        level: "info".to_string(),
                        message: format!(
                            "[试跑命中] {} · {} · {}",
                            preset.name, ctx.thread_title, summary_tail
                        ),
                        tid: Some(tid),
                        pid,
                    });
                }
                PatrolOutcome::SendToReview { result } => {
                    let (mut review_item, enrichment) =
                        build_review(&result, ReviewItemStatus::Pending, None);
                    // Round 9 L3 巡检联动：若本吧启用了「历史智能分析」口径，附加零额度规则初筛提示摘要；绝不自动封禁/删帖
                    if !review_item.portrait.is_empty()
                        && let Ok(Some(profile)) = self.store.get_forum_analysis_profile(fid).await
                        && profile.enabled
                        && let Ok(quick) = crate::history_analysis::run_quick_analysis(
                            self,
                            &review_item.portrait,
                            fid,
                            false,
                        )
                        .await
                        && matches!(
                            quick.overall_hint,
                            tieba_prime_domain::AnalysisHintLevel::Medium
                                | tieba_prime_domain::AnalysisHintLevel::High
                        )
                    {
                        review_item.reason = format!(
                            "{}｜历史智能分析：{}",
                            review_item.reason, quick.summary
                        );
                    }
                    let _ = self
                        .store
                        .upsert_review_enriched(&review_item, Some(&enrichment))
                        .await;
                    summary.review_added += 1;
                    self.ws.publish(WsEvent::ReviewAdded(review_item.clone()));
                    self.dispatch_notification(NotificationPayload {
                        event_type: NotificationEventType::ReviewPending,
                        fid,
                        fname: forum.fname.clone(),
                        title: format!("待审核队列新增 · {}吧", forum.fname),
                        body: format!("{}：{}", review_item.preset_name, review_item.reason),
                        deep_link: Some(json!({ "kind": "inbox" })),
                        review_item_id: Some(review_item.id.clone()),
                        created_at: Utc::now(),
                    })
                    .await;
                }
                PatrolOutcome::AutoExecute { result, action } => {
                    let norm_author = normalize_portrait(author_portrait);
                    let is_own_account = own_identities.iter().any(|(acc_p, _)| {
                        let norm_acc = normalize_portrait(acc_p);
                        !norm_author.is_empty() && !norm_acc.is_empty() && norm_author == norm_acc
                    });
                    if is_own_account || !roster_ok {
                        // D3-02: 吧务名单拉取失败或命中本人账号时 fail-closed，降级为人工审核
                        let reason_override = if is_own_account {
                            "命中本人绑定账号，已安全降级为人工审核".to_string()
                        } else {
                            "吧务名单拉取失败，已安全降级为人工审核".to_string()
                        };
                        let (mut review_item, enrichment) = build_review(
                            &result,
                            ReviewItemStatus::Pending,
                            Some(reason_override.clone()),
                        );
                        review_item.suggested_action = action.clone();
                        let _ = self
                            .store
                            .upsert_review_enriched(&review_item, Some(&enrichment))
                            .await;
                        summary.review_added += 1;
                        self.ws.publish(WsEvent::ReviewAdded(review_item.clone()));
                        self.record_audit(
                            "patrol",
                            "queued_review_fail_closed",
                            author_portrait,
                            true,
                            &reason_override,
                        )
                        .await;
                        continue;
                    }
                    let (do_delete, do_block) = parse_patrol_action(&action);
                    let do_loop_ban = matches!(
                        action.trim().to_ascii_lowercase().as_str(),
                        "add_loop_ban" | "loop_ban"
                    );
                    let mut delete_ok = !do_delete;
                    let mut block_ok = !do_block;
                    let mut exec_errors: Vec<String> = Vec::new();
                    let preferred_acc = forum.managed_by_account_id.as_deref();

                    if do_delete {
                        if let Ok((_acc_id, bduss, stoken)) =
                            self.auth_tuple(preferred_acc, true).await
                        {
                            // D3-01: 楼中楼必须优先删 cid，避免误删父楼层 pid
                            let del_res = if let Some(target_pid) = cid.or(pid) {
                                self.tieba
                                    .del_post(&bduss, stoken.as_deref(), fid, tid, target_pid)
                                    .await
                            } else {
                                self.tieba
                                    .del_thread(&bduss, stoken.as_deref(), fid, tid)
                                    .await
                            };
                            match del_res {
                                Ok(()) => delete_ok = true,
                                Err(e) => exec_errors.push(format!("删帖失败：{e}")),
                            }
                        } else {
                            exec_errors.push("无可用吧务账号执行删帖".to_string());
                        }
                    }

                    if do_block {
                        if author_portrait.is_empty() {
                            block_ok = false;
                            exec_errors.push("缺少用户标识，无法执行封禁".to_string());
                        } else {
                            let days = preset.action.block_days.unwrap_or(1).clamp(1, 90);
                            let req = BlockRequest {
                                account_id: forum.managed_by_account_id.clone(),
                                fids: vec![fid],
                                target: author_portrait.to_string(),
                                day: days,
                                reason: format!("策略「{}」自动巡检处置", preset.name),
                                flag_mode: None,
                                also_add_loop_ban: if do_loop_ban { Some(true) } else { None },
                                loop_interval_hours: None,
                            };
                            match self.execute_block_request(&req, "patrol").await {
                                Ok(results) => {
                                    if results.iter().any(|r| r.ok) {
                                        block_ok = true;
                                    } else {
                                        let msg = results
                                            .iter()
                                            .map(|r| r.message.clone())
                                            .find(|m| !m.is_empty())
                                            .unwrap_or_else(|| "自动封禁未成功".to_string());
                                        exec_errors.push(format!("封禁失败：{msg}"));
                                    }
                                }
                                Err(e) => exec_errors.push(format!("封禁失败：{e}")),
                            }
                        }
                    }

                    let executed_ok = (do_delete || do_block) && delete_ok && block_ok;
                    let exec_err = if exec_errors.is_empty() {
                        None
                    } else if do_delete && delete_ok && do_block && !block_ok {
                        Some(format!("删帖已成功，但{}", exec_errors.join("；")))
                    } else {
                        Some(exec_errors.join("；"))
                    };

                    if executed_ok {
                        summary.auto_executed += 1;
                    } else {
                        // D3-06: 失败已转入人工审核队列，不再标记 had_transient_error，避免每轮重复锤击写接口
                        tracing::warn!(fid, action = %action, err = ?exec_err, "巡检自动处置失败，已转为人工审核");
                    }

                    let reason_override = exec_err.as_ref().map(|e| format!("自动执行失败：{e}"));
                    let (mut review_item, enrichment) = build_review(
                        &result,
                        if executed_ok {
                            ReviewItemStatus::AutoExecuted
                        } else {
                            ReviewItemStatus::Pending
                        },
                        reason_override,
                    );
                    review_item.suggested_action = action.clone();
                    let _ = self
                        .store
                        .upsert_review_enriched(&review_item, Some(&enrichment))
                        .await;
                    if executed_ok {
                        self.record_audit(
                            "patrol",
                            &format!("auto_{action}"),
                            author_portrait,
                            true,
                            &format!("策略 {} 自动动作 {}", preset.name, format_action_label(&action)),
                        )
                        .await;
                        self.dispatch_notification(NotificationPayload {
                            event_type: NotificationEventType::AutoModerationExecuted,
                            fid,
                            fname: forum.fname.clone(),
                            title: format!("已自动处置 · {}吧", forum.fname),
                            body: format!("{} · {}", preset.name, ctx.thread_title),
                            deep_link: Some(json!({ "kind": "inbox" })),
                            review_item_id: Some(review_item.id.clone()),
                            created_at: Utc::now(),
                        })
                        .await;
                    }
                }
                PatrolOutcome::CircuitBreakerTripped { result, .. } => {
                    summary.circuit_tripped += 1;
                    let (mut review_item, enrichment) = build_review(
                        &result,
                        ReviewItemStatus::Pending,
                        Some("已触发安全限流熔断，转为人工审核".to_string()),
                    );
                    review_item.category = "熔断转人工".to_string();
                    let _ = self
                        .store
                        .upsert_review_enriched(&review_item, Some(&enrichment))
                        .await;
                    summary.review_added += 1;
                    self.ws.publish(WsEvent::ReviewAdded(review_item.clone()));
                    self.dispatch_notification(NotificationPayload {
                        event_type: NotificationEventType::CircuitBreakerTripped,
                        fid,
                        fname: forum.fname.clone(),
                        title: format!("安全限流已熔断 · {}吧", forum.fname),
                        body: format!("策略「{}」已转入人工审核队列", preset.name),
                        deep_link: Some(json!({ "kind": "inbox" })),
                        review_item_id: Some(review_item.id.clone()),
                        created_at: Utc::now(),
                    })
                    .await;
                }
            }
        }

        had_transient_error
    }

}
