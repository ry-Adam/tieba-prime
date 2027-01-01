//! Forum resolution, moderator role checks, account forum sync, browse rules, archives, and target protection.

use super::*;

impl AppState {
    pub async fn archive_thread_detail(&self, detail: &ThreadDetail, source: &str) {
        let fid = detail.thread.fid;
        let fname = detail.thread.fname.clone();
        let tid = detail.thread.tid;
        let title = detail.thread.title.clone();

        // 通过有界通道异步归档（满载丢弃低优先快照，绝不阻塞读接口）
        let mut items = Vec::with_capacity(detail.posts.len());
        for post in &detail.posts {
            let portrait = post.author.portrait.trim();
            if portrait.is_empty() {
                continue;
            }
            let snap = ContentSnapshot {
                id: format!("{fid}:{tid}:{}", post.pid),
                fid,
                fname: fname.clone(),
                tid,
                pid: Some(post.pid),
                cid: None,
                floor: Some(post.floor),
                portrait: portrait.to_string(),
                author_name: post.author.nick_name.clone(),
                title: title.clone(),
                content: post.content.clone(),
                images: post.images.iter().map(|m| m.origin_url.clone()).collect(),
                source: source.to_string(),
                created_at: timestamp_or_now(post.create_time),
            };
            items.push((snap, post.create_time, post.author.ip_location.clone()));
        }
        let max_floor = detail.posts.iter().map(|p| p.floor).max().unwrap_or(0);
        let sync_state = (tid > 0 && max_floor > 0).then(|| crate::ops::ArchiveSyncStateUpdate {
            tid,
            fid,
            fname,
            title,
            author_name: detail.thread.author.nick_name.clone(),
            max_floor,
            last_page: detail.page.max(1),
            synced_at: Utc::now(),
        });
        // P1-23: 先写完整帖子/楼层快照并确认成功，再推进 archive_sync_state，杜绝 post_count === 0 竞态
        self.archive_queue.try_enqueue_with_sync(items, sync_state);
    }

    pub async fn archive_thread_summaries(&self, items: &[ThreadSummary], source: &str) {
        let mut queued = Vec::with_capacity(items.len());
        for t in items {
            let portrait = t.author.portrait.trim();
            if portrait.is_empty() {
                continue;
            }
            let snap = ContentSnapshot {
                id: format!("{}:{}:0", t.fid, t.tid),
                fid: t.fid,
                fname: t.fname.clone(),
                tid: t.tid,
                pid: None,
                cid: None,
                floor: Some(1),
                portrait: portrait.to_string(),
                author_name: t.author.nick_name.clone(),
                title: t.title.clone(),
                content: t.snippet.clone(),
                images: t.images.iter().map(|m| m.origin_url.clone()).collect(),
                source: source.to_string(),
                created_at: timestamp_or_now(t.create_time),
            };
            queued.push((snap, t.create_time, t.author.ip_location.clone()));
        }
        self.archive_queue.try_enqueue(queued);
    }

    pub async fn apply_browse_rules_to_threads(
        &self,
        threads: &mut Vec<ThreadSummary>,
    ) -> Result<()> {
        threads.retain(|t| !t.is_ad);
        if threads.is_empty() {
            return Ok(());
        }
        let presets: Vec<RulePreset> = self
            .store
            .list_rule_presets()
            .await?
            .into_iter()
            .filter(|p| {
                p.enabled
                    && matches!(
                        p.scope,
                        RuleScope::BrowseControl | RuleScope::InterestRadar
                    )
            })
            .collect();
        if presets.is_empty() {
            return Ok(());
        }
        let cleaners = self.store.list_text_cleaners().await?;
        let portraits: Vec<String> = threads
            .iter()
            .map(|t| t.author.portrait.clone())
            .filter(|p| !p.trim().is_empty())
            .collect();
        let user_notes = self
            .store
            .list_user_notes_by_portraits(&portraits)
            .await
            .unwrap_or_default();
        let mut filtered = Vec::with_capacity(threads.len());
        let mut radar_hits = Vec::new();

        for mut t in threads.drain(..) {
            let tags = user_notes
                .get(&t.author.portrait)
                .map(|n| n.tags.clone())
                .unwrap_or_default();
            let input = BrowseItemInput {
                fid: t.fid,
                tid: t.tid,
                pid: None,
                forum_name: t.fname.clone(),
                title: t.title.clone(),
                content: t.snippet.clone(),
                content_type: "thread".to_string(),
                author_name: t.author.nick_name.clone(),
                author_level: t.author.level,
                author_ip: t.author.ip_location.clone(),
                user_tags: tags,
                has_images: !t.images.is_empty(),
                has_external_links: tieba_prime_engine::has_external_link(&t.snippet),
            };
            let overlay = BrowseEvaluation::evaluate_browse_item(&input, &presets, &cleaners);
            // GAP-05: 保留 DisplayMode::Hidden 条目供前端控制「显示隐藏内容」开关与计数
            t.display_mode = overlay.display_mode;
            t.badges = overlay.badges;
            if !overlay.radar_hits.is_empty() {
                radar_hits.extend(overlay.radar_hits);
            }
            filtered.push(t);
        }
        // 先构建 (fid, tid) -> fname 映射，确保兴趣雷达通知包含真实贴吧名称
        let fname_by_thread: HashMap<(i64, i64), String> = filtered
            .iter()
            .filter(|t| !t.fname.trim().is_empty())
            .map(|t| ((t.fid, t.tid), t.fname.clone()))
            .collect();
        *threads = filtered;

        for hit in radar_hits {
            if !self.should_emit_radar_alert(hit.fid, hit.tid) {
                continue;
            }
            let fname = fname_by_thread
                .get(&(hit.fid, hit.tid))
                .cloned()
                .unwrap_or_default();
            self.dispatch_notification(NotificationPayload {
                event_type: NotificationEventType::InterestRadarHit,
                fid: hit.fid,
                fname,
                title: format!("兴趣雷达命中：{}", hit.preset_name),
                body: hit.title,
                deep_link: Some(json!({ "kind": "thread", "fid": hit.fid, "tid": hit.tid })),
                review_item_id: None,
                created_at: Utc::now(),
            })
            .await;
        }
        Ok(())
    }

    pub async fn apply_browse_rules_to_detail(&self, detail: &mut ThreadDetail) -> Result<()> {
        if detail.posts.is_empty() {
            return Ok(());
        }
        let presets: Vec<RulePreset> = self
            .store
            .list_rule_presets()
            .await?
            .into_iter()
            .filter(|p| {
                p.enabled
                    && matches!(
                        p.scope,
                        RuleScope::BrowseControl | RuleScope::InterestRadar
                    )
            })
            .collect();
        if presets.is_empty() {
            return Ok(());
        }
        let cleaners = self.store.list_text_cleaners().await?;
        let portraits: Vec<String> = detail
            .posts
            .iter()
            .map(|p| p.author.portrait.clone())
            .filter(|p| !p.trim().is_empty())
            .collect();
        let user_notes = self
            .store
            .list_user_notes_by_portraits(&portraits)
            .await
            .unwrap_or_default();
        let mut out = Vec::with_capacity(detail.posts.len());
        for mut p in detail.posts.drain(..) {
            let user_tags = user_notes
                .get(&p.author.portrait)
                .map(|n| n.tags.clone())
                .unwrap_or_default();
            let input = BrowseItemInput {
                fid: p.fid,
                tid: p.tid,
                pid: Some(p.pid),
                forum_name: detail.thread.fname.clone(),
                title: detail.thread.title.clone(),
                content: p.content.clone(),
                content_type: "post".to_string(),
                author_name: p.author.nick_name.clone(),
                author_level: p.author.level,
                author_ip: p.author.ip_location.clone(),
                user_tags,
                has_images: !p.images.is_empty(),
                has_external_links: tieba_prime_engine::has_external_link(&p.content),
            };
            let overlay = BrowseEvaluation::evaluate_browse_item(&input, &presets, &cleaners);
            // GAP-05: 保留 DisplayMode::Hidden 楼层供前端控制折叠/展开显示
            p.display_mode = overlay.display_mode;
            p.badges = overlay.badges;
            out.push(p);
        }
        detail.posts = out;
        Ok(())
    }

    pub async fn resolve_forum_by_fid(&self, fid: i64, bduss: &str, stoken: Option<&str>) -> Forum {
        let valid_name = |name: &str| {
            let trimmed = name.trim();
            !trimmed.is_empty() && !trimmed.starts_with("fid_")
        };
        if let Ok(Some(f)) = self.store.get_forum(fid).await
            && valid_name(&f.fname)
        {
            return f;
        }
        // 未关注贴吧也能按 fid 拿到真实吧名：直接走 getforumdetail（带缓存，1 RTT）
        if fid > 0
            && let Ok(detail) = self.tieba.get_forum_detail(fid, bduss).await
            && valid_name(&detail.fname)
        {
            self.tieba.seed_forum_name_cache(fid, &detail.fname);
            if let Ok(Some(mut stored)) = self.store.get_forum(fid).await {
                if valid_name(&stored.fname) {
                    return stored;
                }
                stored.fname = detail.fname;
                if stored.avatar_url.is_empty() {
                    stored.avatar_url = detail.avatar_url;
                }
                if stored.slogan.is_empty() {
                    stored.slogan = detail.slogan;
                }
                return stored;
            }
            return detail;
        }
        if let Ok(forums) = self.tieba.get_follow_forums(bduss).await
            && let Some(f) = forums.into_iter().find(|f| f.fid == fid)
            && valid_name(&f.fname)
        {
            self.tieba.seed_forum_name_cache(fid, &f.fname);
            return f;
        }
        let _ = stoken;
        Forum {
            fid,
            fname: format!("fid_{fid}"),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 0,
            post_num: 0,
            thread_num: 0,
            nav_tabs: Vec::new(),
            bawu_role: BawuRole::None,
            mod_check_status: ModCheckStatus::Unknown,
            managed_by_account_id: None,
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: Utc::now(),
        }
    }

    /// 统一吧务权限核验入口（`R7-PRE-01`）：
    /// 1. 核验贴吧存在；
    /// 2. 核验 `mod_check_status == Confirmed`；
    /// 3. 核验 `role >= min_role`；
    /// 4. 核验并取回 `managed_by_account_id` 对应凭据（缺失或失效一律拒绝）。
    pub async fn forum_mod_auth(
        &self,
        fid: i64,
        min_role: BawuRole,
    ) -> std::result::Result<crate::ops::VerifiedForumModContext, crate::routes::ApiError>
    {
        let forum = self
            .store
            .get_forum(fid)
            .await
            .map_err(|e| crate::routes::ApiError::internal(format!("读取贴吧失败：{e}")))?
            .ok_or_else(|| crate::routes::ApiError::not_found("未找到该贴吧"))?;
        if forum.mod_check_status != ModCheckStatus::Confirmed {
            return Err(crate::routes::ApiError::forbidden(
                "尚未完成本吧吧务身份核验，请先刷新贴吧权限",
            ));
        }
        if crate::ops::role_rank(forum.bawu_role) < crate::ops::role_rank(min_role) {
            let msg = if min_role == BawuRole::Admin {
                "此操作仅限本吧大吧主执行"
            } else {
                "需要本吧吧务权限方可操作"
            };
            return Err(crate::routes::ApiError::forbidden(msg));
        }
        if !forum.fname.trim().is_empty() {
            self.tieba.seed_forum_name_cache(fid, &forum.fname);
        }
        let account_id = forum.managed_by_account_id.clone().ok_or_else(|| {
            crate::routes::ApiError::forbidden("该贴吧未绑定有效的管理账号")
        })?;
        let account = self
            .store
            .get_account_with_secrets(&account_id)
            .await
            .map_err(|e| crate::routes::ApiError::internal(format!("读取账号失败：{e}")))?
            .ok_or_else(|| crate::routes::ApiError::forbidden("绑定管理账号不存在，请重新登录"))?;
        if account.account.health == AccountHealth::Expired {
            return Err(crate::routes::ApiError::forbidden(
                "管理账号登录状态已失效，请先重新登录",
            ));
        }
        let role = forum.bawu_role;
        Ok(crate::ops::VerifiedForumModContext {
            forum,
            account,
            role,
        })
    }

    /// 登录后自动导入该账号关注的贴吧，并逐个核对吧务身份（走后台限流车道 + 实时进度推送）。
    ///
    /// - 已有贴吧只更新身份，不改动置顶、巡检与方案设置；
    /// - 核对失败只标记「未知」，保留已有吧务身份；
    /// - 用户主动移除过的贴吧不会自动加回来。
    ///
    /// 显式全量同步（强制重查全部贴吧吧务身份，不走 24h 非管辖吧冷却跳过）。
    /// 进入任意贴吧时，若该吧尚未核对过吧务身份（`ModCheckStatus::Unknown`），后台单吧即时核对一次。
    pub async fn check_single_forum_mod_if_unknown(&self, fid: i64) {
        if fid <= 0 {
            return;
        }
        let Ok(Some(forum)) = self.store.get_forum(fid).await else {
            return;
        };
        if forum.mod_check_status != ModCheckStatus::Unknown {
            return;
        }
        let Ok(accounts) = self.store.list_accounts_with_secrets().await else {
            return;
        };
        let Some(acc) = accounts
            .into_iter()
            .find(|a| a.account.is_default && !a.bduss.trim().is_empty())
        else {
            return;
        };
        let now = Utc::now();
        {
            let cooldown = self.mod_check_cooldown.lock().await;
            if cooldown
                .get(&(acc.account.id.clone(), fid))
                .is_some_and(|until| *until > now)
            {
                return;
            }
        }
        if let tieba_prime_tieba::ModeratorCheck::Confirmed(role) = self
            .tieba
            .check_moderator(fid, acc.account.user_id, &acc.account.portrait)
            .await
        {
            let _ = self
                .store
                .record_mod_check(fid, Some((role, Some(acc.account.id.as_str()))))
                .await;
            if role == BawuRole::None {
                self.mod_check_cooldown
                    .lock()
                    .await
                    .insert((acc.account.id.clone(), fid), now + Duration::hours(24));
            } else {
                // 刚发现新的管辖贴吧时立刻失效资料卡缓存，避免 AI 工具和个人中心短时间内仍读到空的管辖列表
                self.user_card_cache.clear();
            }
        }
    }

    pub async fn sync_account_forums(&self, account_id: &str) -> Result<ForumSyncReport> {
        self.sync_account_forums_inner(account_id, true).await
    }

    /// 后台增量同步（Round 9 性能点 6：优先核对管辖吧/置顶吧，24h 内已确认非管辖吧直接跳过）。
    pub async fn sync_account_forums_incremental(
        &self,
        account_id: &str,
    ) -> Result<ForumSyncReport> {
        self.sync_account_forums_inner(account_id, false).await
    }

    async fn sync_account_forums_inner(
        &self,
        account_id: &str,
        force_full: bool,
    ) -> Result<ForumSyncReport> {
        let acc = self
            .store
            .get_account_with_secrets(account_id)
            .await?
            .ok_or_else(|| anyhow!("未找到该账号"))?;
        self.ws.publish(WsEvent::ForumSyncProgress(ForumSyncProgressEvent {
            account_id: account_id.to_string(),
            phase: "fetching_follows".to_string(),
            followed: 0,
            imported: 0,
            checked: 0,
            total_to_check: 0,
            managed: 0,
            unverified: 0,
            done: false,
            message: Some("正在读取关注的贴吧列表".to_string()),
        }));
        let followed = tieba_prime_tieba::with_background_read_lane(
            self.tieba.get_follow_forums(&acc.bduss),
        )
        .await
        .map_err(|e| anyhow!("读取关注的贴吧失败：{e}"))?;
        // 写 SQLite 前再次核验账号仍存在（避免异步拉取期间账号已被删除产生幽灵贴吧）
        if self.store.get_account_with_secrets(account_id).await?.is_none() {
            self.ws
                .publish(WsEvent::ForumSyncProgress(ForumSyncProgressEvent {
                    account_id: account_id.to_string(),
                    phase: "cancelled".to_string(),
                    followed: 0,
                    imported: 0,
                    checked: 0,
                    total_to_check: 0,
                    managed: 0,
                    unverified: 0,
                    done: true,
                    message: Some("账号已删除，已中止同步".to_string()),
                }));
            return Ok(ForumSyncReport::default());
        }
        let removed = self.removed_forum_ids().await?;
        let mut report = ForumSyncReport {
            followed: followed.len(),
            ..Default::default()
        };
        let mut fids = Vec::with_capacity(followed.len());
        let mut to_insert = Vec::with_capacity(followed.len());
        let now_import = Utc::now();
        for mut forum in followed {
            if forum.fid <= 0 || forum.fname.trim().is_empty() || removed.contains(&forum.fid) {
                continue;
            }
            self.tieba.seed_forum_name_cache(forum.fid, &forum.fname);
            fids.push(forum.fid);
            // 先入库让用户立即看到贴吧，身份随后并发核对
            forum.bawu_role = BawuRole::None;
            forum.mod_check_status = ModCheckStatus::Unknown;
            forum.managed_by_account_id = Some(acc.account.id.clone());
            forum.is_pinned = false;
            forum.patrol_enabled = false;
            forum.active_preset_id = None;
            forum.updated_at = now_import;
            to_insert.push(forum);
        }
        report.imported = self.store.insert_forums_if_absent_batch(&to_insert).await?;

        // 持久化冷却检查：6 小时内已完成过完整同步的非强制重启，跳过 175 吧全量扫描，
        // 仅复核已标记管辖吧、置顶吧及本次新导入的吧（点进任意贴吧时也会即时识别吧务身份）。
        let now_check = Utc::now();
        let persisted_last_sync: HashMap<String, i64> = self
            .store
            .get_system_setting(MOD_CHECK_LAST_SYNC_KEY)
            .await
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let within_persisted_cooldown = !force_full
            && persisted_last_sync
                .get(&acc.account.id)
                .is_some_and(|&ts| now_check.timestamp().saturating_sub(ts) < MOD_CHECK_PERSISTED_COOLDOWN_SECS);

        let existing_forums: HashMap<i64, Forum> = self
            .store
            .list_forums()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|f| (f.fid, f))
            .collect();
        let mut priority_fids = Vec::new();
        let mut secondary_fids = Vec::new();
        let mut skipped_by_ttl = 0usize;
        {
            let mut cooldown = self.mod_check_cooldown.lock().await;
            cooldown.retain(|_, until| *until > now_check);
            for fid in fids {
                let existing = existing_forums.get(&fid);
                let is_managed = existing.is_some_and(|f| f.bawu_role != BawuRole::None);
                let is_high_level = existing.is_some_and(|f| f.is_pinned);
                let is_confirmed_none = existing.is_some_and(|f| {
                    f.bawu_role == BawuRole::None && f.mod_check_status == ModCheckStatus::Confirmed
                });
                if force_full || is_managed || is_high_level {
                    priority_fids.push(fid);
                } else if (within_persisted_cooldown && is_confirmed_none)
                    || cooldown
                        .get(&(acc.account.id.clone(), fid))
                        .is_some_and(|until| *until > now_check)
                {
                    skipped_by_ttl += 1;
                } else {
                    secondary_fids.push(fid);
                }
            }
        }
        if skipped_by_ttl > 0 {
            tracing::debug!(
                account_id = %acc.account.id,
                skipped_by_ttl,
                within_persisted_cooldown,
                priority = priority_fids.len(),
                secondary = secondary_fids.len(),
                "吧务身份同步已按持久化与冷却策略增量跳过非管辖吧"
            );
        }
        priority_fids.extend(secondary_fids);
        let fids = priority_fids;

        let total_to_check = fids.len() as u32;
        self.ws.publish(WsEvent::ForumSyncProgress(ForumSyncProgressEvent {
            account_id: account_id.to_string(),
            phase: "checking_roles".to_string(),
            followed: report.followed as u32,
            imported: report.imported as u32,
            checked: 0,
            total_to_check,
            managed: 0,
            unverified: 0,
            done: false,
            message: Some(format!("已导入 {} 个贴吧，正在后台核对吧务身份", report.imported)),
        }));

        let user_id = acc.account.user_id;
        let portrait = acc.account.portrait.clone();
        let mut checked: u32 = 0;
        let mut checks = futures_util::stream::iter(fids.into_iter().map(|fid| {
            let portrait = portrait.clone();
            async move {
                (
                    fid,
                    tieba_prime_tieba::with_background_read_lane(
                        self.tieba.check_moderator(fid, user_id, &portrait),
                    )
                    .await,
                )
            }
        }))
        .buffer_unordered(FORUM_ROLE_CHECK_CONCURRENCY);
        while let Some((fid, check)) = checks.next().await {
            // 每 10 个吧校验一次账号是否仍存在，避免 175 次逐条读库
            if checked.is_multiple_of(10)
                && self.store.get_account_with_secrets(account_id).await?.is_none()
            {
                break;
            }
            checked = checked.saturating_add(1);
            match self.apply_mod_check(fid, &acc.account.id, &check).await {
                Ok(Some(role)) if role != BawuRole::None => {
                    report.managed += 1;
                    self.mod_check_cooldown
                        .lock()
                        .await
                        .remove(&(acc.account.id.clone(), fid));
                    self.user_card_cache.clear();
                }
                Ok(Some(_)) => {
                    // 非管辖吧写入 24h 冷却，避免每次后台同步重复探测全部 175 吧
                    self.mod_check_cooldown.lock().await.insert(
                        (acc.account.id.clone(), fid),
                        Utc::now() + chrono::Duration::hours(24),
                    );
                }
                Ok(None) => report.unverified += 1,
                Err(err) => {
                    tracing::warn!(fid, "保存吧务身份失败：{err}");
                    report.unverified += 1;
                }
            }
            if checked == total_to_check || checked.is_multiple_of(5) {
                self.ws.publish(WsEvent::ForumSyncProgress(ForumSyncProgressEvent {
                    account_id: account_id.to_string(),
                    phase: "checking_roles".to_string(),
                    followed: report.followed as u32,
                    imported: report.imported as u32,
                    checked,
                    total_to_check,
                    managed: report.managed as u32,
                    unverified: report.unverified as u32,
                    done: false,
                    message: None,
                }));
            }
        }
        if checked == total_to_check {
            let mut persisted = persisted_last_sync;
            persisted.insert(acc.account.id.clone(), Utc::now().timestamp());
            let _ = self
                .store
                .set_system_setting(MOD_CHECK_LAST_SYNC_KEY, &json!(persisted))
                .await;
        }
        self.ws.publish(WsEvent::ForumSyncProgress(ForumSyncProgressEvent {
            account_id: account_id.to_string(),
            phase: "done".to_string(),
            followed: report.followed as u32,
            imported: report.imported as u32,
            checked,
            total_to_check,
            managed: report.managed as u32,
            unverified: report.unverified as u32,
            done: true,
            message: Some(format!(
                "同步完成：共 {} 个关注吧，新导入 {} 个，{} 个有吧务身份",
                report.followed, report.imported, report.managed
            )),
        }));
        Ok(report)
    }

    /// 写入一次核对结果。返回 `None` 表示核对失败、已保留原身份。
    pub async fn apply_mod_check(
        &self,
        fid: i64,
        account_id: &str,
        check: &ModeratorCheck,
    ) -> Result<Option<BawuRole>> {
        let Some(forum) = self.store.get_forum(fid).await? else {
            return Ok(check.confirmed_role());
        };
        let owner = match forum.managed_by_account_id.as_deref() {
            Some(id) if self.store.get_account_with_secrets(id).await?.is_some() => Some(id),
            _ => None,
        };
        let owned_by_other = owner.is_some_and(|id| id != account_id);
        match check {
            ModeratorCheck::Failed(err) => {
                tracing::warn!(fid, err = %err, "核对吧务身份失败，保留已有身份");
                if !owned_by_other {
                    self.store.record_mod_check(fid, None).await?;
                }
                Ok(None)
            }
            ModeratorCheck::Confirmed(role) => {
                // 另一个账号管理着该吧时，普通身份的新账号不得夺走管理权
                let keep_existing = owned_by_other
                    && (forum.bawu_role != BawuRole::None || *role == BawuRole::None);
                if !keep_existing {
                    self.store
                        .record_mod_check(fid, Some((*role, Some(account_id))))
                        .await?;
                }
                Ok(Some(*role))
            }
        }
    }

    /// 触发后台非阻塞贴吧同步（与 `sync_account_forums_after_login` 共用单飞锁与 WS 进度推送）。
    pub async fn spawn_sync_account_forums(&self, account_id: &str) {
        self.sync_account_forums_after_login(account_id).await;
    }

    /// 登录成功后立即触发后台异步导入（零阻塞、账号级单飞防重入），通过 WebSocket 推送实时进度。
    pub async fn sync_account_forums_after_login(&self, account_id: &str) {
        let Some(guard) = self.sync_in_flight.try_acquire(account_id) else {
            return;
        };
        let state = self.clone();
        let id = account_id.to_string();
        tokio::spawn(async move {
            let _guard = guard;
            // 延迟 3 秒启动低优后台同步，优先让首屏推荐流与即时交互无争抢通过
            tokio::time::sleep(StdDuration::from_secs(LOGIN_SYNC_INITIAL_DELAY_SECS)).await;
            if state.store.get_account_with_secrets(&id).await.ok().flatten().is_none() {
                return;
            }
            match state.sync_account_forums_incremental(&id).await {
                Ok(report) => {
                    tracing::info!(
                        followed = report.followed,
                        imported = report.imported,
                        managed = report.managed,
                        unverified = report.unverified,
                        "登录后已自动导入关注的贴吧"
                    );
                    state.invalidate_moderation_reminders_async().await;
                    state
                        .record_audit(
                            "system",
                            "sync_account_forums",
                            &id,
                            true,
                            &format!(
                                "已导入 {} 个关注的贴吧，其中 {} 个有吧务身份",
                                report.imported, report.managed
                            ),
                        )
                        .await;
                }
                Err(err) => {
                    tracing::warn!("登录后自动导入贴吧失败：{err}");
                    state.ws.publish(WsEvent::ForumSyncProgress(ForumSyncProgressEvent {
                        account_id: id.clone(),
                        phase: "failed".to_string(),
                        followed: 0,
                        imported: 0,
                        checked: 0,
                        total_to_check: 0,
                        managed: 0,
                        unverified: 0,
                        done: true,
                        message: Some(err.to_string()),
                    }));
                    state
                        .record_audit("system", "sync_account_forums", &id, false, &err.to_string())
                        .await;
                }
            }
        });
    }

    async fn removed_forum_ids(&self) -> Result<HashSet<i64>> {
        Ok(self
            .store
            .get_system_setting(REMOVED_FORUMS_KEY)
            .await?
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default())
    }

    /// 记录或撤销「用户主动移除」标记，防止下次登录时自动加回
    pub async fn set_forum_removed(&self, fid: i64, removed: bool) -> Result<()> {
        let mut ids = self.removed_forum_ids().await?;
        let changed = if removed {
            ids.insert(fid)
        } else {
            ids.remove(&fid)
        };
        if changed {
            self.store
                .set_system_setting(REMOVED_FORUMS_KEY, &json!(ids))
                .await?;
        }
        Ok(())
    }

    /// 由服务端重新判断作者是否受保护，不采信客户端声明
    pub async fn is_protected_author(
        &self,
        portrait: &str,
        author_is_bawu: bool,
        bawu_members: Option<&[tieba_prime_tieba::BawuMember]>,
    ) -> (bool, Vec<String>) {
        self.resolve_patrol_user_protection(portrait, author_is_bawu, bawu_members)
            .await
    }


    pub async fn protected_target_reason(
        &self,
        fid: i64,
        portrait: &str,
        user_id: i64,
    ) -> Result<Option<String>> {
        let norm_portrait = normalize_portrait(portrait);
        // D3-03: 仅读取身份字段（不解密 BDUSS/STOKEN），避免单个无关账号解密失败导致跳过防自封校验
        let identities = self.store.list_account_identities().await?;
        let is_self = identities.iter().any(|(acc_portrait, acc_uid)| {
            let acc_p = normalize_portrait(acc_portrait);
            (!norm_portrait.is_empty() && !acc_p.is_empty() && acc_p == norm_portrait)
                || (user_id > 0 && *acc_uid > 0 && *acc_uid == user_id)
        });
        if is_self {
            return Ok(Some("不能封禁自己".to_string()));
        }
        if !norm_portrait.is_empty()
            && self
                .store
                .get_user_note(&norm_portrait)
                .await?
                .is_some_and(|n| is_whitelisted_note(&n))
        {
            return Ok(Some("目标用户位于本地保护白名单中，已拦截封禁操作".to_string()));
        }
        let members = match self.tieba.get_bawu_info(fid).await {
            Ok(m) => m,
            Err(err) => {
                tracing::warn!(fid, err = %err, "核验本吧吧务名单失败，按安全原则拒绝封禁");
                return Ok(Some(
                    "无法验证目标吧务身份，已拒绝封禁以防误封吧务".to_string(),
                ));
            }
        };
        let is_bawu = members.iter().any(|m| {
            let mp = normalize_portrait(&m.portrait);
            (!norm_portrait.is_empty() && !mp.is_empty() && mp == norm_portrait)
                || (user_id > 0 && m.user_id > 0 && m.user_id == user_id)
        });
        Ok(is_bawu.then(|| "对方是本吧吧务，不能直接封禁".to_string()))
    }

}
