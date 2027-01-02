//! User cards, moderator status, posts pagination, dossier aggregation, cross-forum probes, and alias hydration.

use super::*;

impl AppState {
    /// 后台非阻塞异步将本次观察到的作者批量写入本地 SQLite `user_alias_history`（绝不阻塞接口返回）。
    pub fn spawn_record_author_aliases(&self, authors: Vec<crate::db::ObservedUserAlias>) {
        if authors.is_empty() {
            return;
        }
        let store = self.store.clone();
        tokio::spawn(async move {
            let _ = store.record_user_aliases_batch(&authors).await;
        });
    }

    /// 反隐身：当资料页返回的 `user_name` 为空或 `"-"` 时，
    /// 依次查本地 `user_alias_history`（零网络）-> `home/get/panel?id=`（5 分钟缓存）-> `getUserByTiebaUid` 回填真名。
    /// 若 `nick_name` 为视觉空白（纯零宽/变体选择符等），同步回退为还原出的 `user_name` 或 `portrait`/ID。
    pub(crate) async fn hydrate_hidden_user_name(&self, card: &mut UserCard, bduss: &str) {
        card.user_name = tieba_prime_tieba::clean_user_name(&card.user_name);
        let norm_portrait = tieba_prime_tieba::clean_portrait(&card.portrait);
        if card.user_name.is_empty() && !norm_portrait.is_empty() {
            // 1. 零网络回查本地曾用名库
            if let Ok(Some(local_un)) = self.store.find_user_name_for_portrait(&norm_portrait).await
            {
                card.user_name = local_un;
            }
        }
        if card.user_name.is_empty() && !norm_portrait.is_empty() {
            // 2. 调公开面板 `home/get/panel?id={portrait}`（底层带 5 分钟缓存）
            if let Ok(Some(panel)) = self.tieba.get_user_panel(&norm_portrait, bduss).await {
                let panel_un = tieba_prime_tieba::clean_user_name(&panel.user_name);
                if !panel_un.is_empty() {
                    card.user_name = panel_un;
                }
                if tieba_prime_tieba::is_visually_blank_name(&card.nick_name)
                    && !tieba_prime_tieba::is_visually_blank_name(&panel.nick_name)
                {
                    card.nick_name = panel.nick_name;
                }
            }
        }
        if card.user_name.is_empty() && card.tieba_uid > 0 {
            // 3. 若仍为空且有 `tieba_uid`，回查 `getUserByTiebaUid`
            if let Ok(Some(uid_un)) = self
                .tieba
                .lookup_user_name_by_tieba_uid(card.tieba_uid, bduss)
                .await
            {
                let clean_uid_un = tieba_prime_tieba::clean_user_name(&uid_un);
                if !clean_uid_un.is_empty() {
                    card.user_name = clean_uid_un;
                }
            }
        }
        if tieba_prime_tieba::is_visually_blank_name(&card.nick_name) {
            card.nick_name = tieba_prime_tieba::display_name_fallback(
                "",
                &card.user_name,
                &norm_portrait,
                card.user_id,
            );
        }
    }

    pub async fn build_user_card(&self, query: &str) -> Result<UserCard> {
        let (acc_id, bduss, stoken) = self.auth_tuple_or_guest(None).await?;
        let cache_key = format!(
            "{}:{}",
            acc_id.as_deref().unwrap_or("guest"),
            query.trim().to_lowercase()
        );
        if let Some(cached) = self.user_card_cache.get(&cache_key) {
            return Ok(cached);
        }
        let mut card = self
            .tieba
            .resolve_user(query, &bduss)
            .await
            .map_err(|e| anyhow!("未找到用户：{e}"))?;
        self.hydrate_hidden_user_name(&mut card, &bduss).await;

        // 后台记录用户历史昵称/真名/贴吧号，绝不阻塞资料卡返回
        self.spawn_record_author_aliases(vec![crate::db::ObservedUserAlias {
            portrait: card.portrait.clone(),
            user_id: card.user_id,
            tieba_uid: card.tieba_uid,
            user_name: card.user_name.clone(),
            nick_name: card.nick_name.clone(),
        }]);

        // 并行拉取：近期发言（仅当用户未隐藏发帖）、本地备注、本地历史归档、贴吧列表、循环封禁任务和账号信息
        let posts_fut = async {
            if !card.is_hide_posts && card.recent_posts.is_empty() {
                self.tieba
                    .get_user_posts(&card.portrait, 1, &bduss)
                    .await
                    .unwrap_or_default()
            } else {
                card.recent_posts.clone()
            }
        };
        let (recent_posts, note_res, snapshots_res, forums_res, loop_bans_res, accounts_res) = tokio::join!(
            posts_fut,
            self.store.get_user_note(&card.portrait),
            self.store.list_archived_posts(&card.portrait),
            self.store.list_forums(),
            self.store.list_loop_bans(None),
            self.store.list_accounts(),
        );
        let local_note = note_res?;
        let is_whitelisted = local_note.as_ref().is_some_and(is_whitelisted_note);
        card.local_note = local_note;

        if !recent_posts.is_empty() {
            self.archive_queue.try_enqueue(
                recent_posts
                    .iter()
                    .map(|snap| (snap.clone(), snap.created_at.timestamp(), String::new()))
                    .collect(),
            );
        }
        if !card.is_hide_posts
            && recent_posts.is_empty()
            && !card.portrait.is_empty()
            && self
                .tieba
                .check_user_posts_hidden(&card.portrait, &bduss)
                .await
                .unwrap_or(false)
        {
            card.is_hide_posts = true;
        }
        card.recent_posts = recent_posts;
        card.local_snapshots = snapshots_res?;

        let forums = forums_res?;
        let loop_bans = loop_bans_res?;
        let accounts = accounts_res?;
        let default_acc_max = accounts
            .iter()
            .find(|a| a.is_default)
            .or_else(|| accounts.first())
            .map(|a| a.max_block_days)
            .unwrap_or(10);

        let managed_forums: Vec<_> = forums
            .into_iter()
            .filter(|f| f.bawu_role != BawuRole::None)
            .collect();
        let target_portrait = card.portrait.clone();
        let target_user_id = card.user_id;
        let target_user_name = card.user_name.clone();
        let target_nick_name = card.nick_name.clone();
        let now_ts = Utc::now().timestamp();
        // 按贴吧归属账号优先准备查询凭据（含最大封禁天数），缺省回退当前调用账号
        let mut account_creds: HashMap<String, (String, Option<String>, u32)> = HashMap::new();
        for f in &managed_forums {
            if let Some(ref mgr_id) = f.managed_by_account_id
                && !account_creds.contains_key(mgr_id)
                && let Ok(Some(mgr)) = self.store.get_account_with_secrets(mgr_id).await
            {
                account_creds.insert(
                    mgr_id.clone(),
                    (mgr.bduss, mgr.stoken, mgr.account.max_block_days),
                );
            }
        }
        let account_creds = Arc::new(account_creds);
        let statuses: Vec<UserForumStatus> = futures_util::stream::iter(managed_forums.into_iter().map(|f| {
            let fallback_bduss = bduss.clone();
            let fallback_stoken = stoken.clone();
            let creds_map = account_creds.clone();
            let target_portrait = target_portrait.clone();
            let target_user_name = target_user_name.clone();
            let target_nick_name = target_nick_name.clone();
            let loop_task_id = loop_bans
                .iter()
                .find(|t| {
                    t.fid == f.fid
                        && t.portrait == target_portrait
                        && t.status == LoopBanStatus::Active
                })
                .map(|t| t.id.clone());
            async move {
                let (_used_acc_id, used_bduss, used_stoken, used_max_days) = match f
                    .managed_by_account_id
                    .as_deref()
                    .and_then(|id| creds_map.get(id).map(|c| (id, c)))
                {
                    Some((id, (b, s, m))) => (id.to_string(), b.as_str(), s.as_deref(), *m),
                    None => (
                        f.managed_by_account_id.clone().unwrap_or_default(),
                        fallback_bduss.as_str(),
                        fallback_stoken.as_deref(),
                        default_acc_max,
                    ),
                };
                let (bawu_res, block_entry) = tokio::join!(
                    self.tieba.get_bawu_info(f.fid),
                    self.find_user_block_entry(
                        used_bduss,
                        used_stoken,
                        f.fid,
                        target_user_id,
                        &target_portrait,
                        &target_user_name,
                        &target_nick_name,
                    ),
                );
                let bawu_members = bawu_res.unwrap_or_default();
                let is_target_bawu = bawu_members.iter().any(|m| {
                    m.portrait == target_portrait
                        || (target_user_id > 0 && m.user_id == target_user_id)
                });
                let block_info = block_entry
                    .as_ref()
                    .map(|b| tieba_prime_tieba::remaining_block_info(b, now_ts));
                UserForumStatus {
                    fid: f.fid,
                    fname: f.fname,
                    bawu_account_id: f
                        .managed_by_account_id
                        .clone()
                        .unwrap_or_else(|| "default".to_string()),
                    bawu_role: f.bawu_role,
                    max_block_days: used_max_days,
                    is_target_bawu,
                    is_blocked: block_entry.is_some(),
                    block_days_left: block_info.and_then(|i| i.days_left),
                    block_total_days: block_info.and_then(|i| i.total_days),
                    block_end_time: block_info.and_then(|i| i.end_time),
                    block_remaining_secs: block_info.and_then(|i| i.remaining_secs),
                    loop_ban_task_id: loop_task_id,
                    is_whitelisted,
                }
            }
        }))
        .buffer_unordered(4)
        .collect()
        .await;
        card.managed_forum_statuses = statuses;
        self.user_card_cache.insert(cache_key, card.clone());
        Ok(card)
    }

    /// Round 9 性能点 7：若本地库中已存在的贴吧关注数与贴子数为 0，调用轻量兜底补齐并安全写回。
    /// 仅更新已存在于 `store.forums` 的记录，绝不把只读浏览的未关注吧写入本地库（避免误标为已关注）。
    pub async fn ensure_forum_meta_populated(&self, fid: i64, fname: &str, bduss: &str) {
        if fid <= 0 || fname.trim().is_empty() {
            return;
        }
        let Some(mut forum) = self.store.get_forum(fid).await.ok().flatten() else {
            return;
        };
        let needs_avatar = forum.avatar_url.trim().is_empty();
        let stats_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
            (forum.post_num > 0).then_some(forum.post_num),
            (forum.thread_num > 0).then_some(forum.thread_num),
        );
        let needs_stats = forum.member_num <= 0
            || forum.post_num <= 0
            || forum.thread_num <= 0
            || stats_placeholder;
        if !needs_avatar && !needs_stats {
            return;
        }
        let mut changed = false;
        if let Ok(detail) = self.tieba.get_forum_detail(fid, bduss).await {
            if forum.fname.trim().is_empty() && !detail.fname.trim().is_empty() {
                forum.fname = detail.fname;
                changed = true;
            }
            if forum.avatar_url.trim().is_empty() && !detail.avatar_url.trim().is_empty() {
                forum.avatar_url = detail.avatar_url;
                changed = true;
            }
            if forum.slogan.trim().is_empty() && !detail.slogan.trim().is_empty() {
                forum.slogan = detail.slogan;
                changed = true;
            }
            if forum.member_num <= 0 && detail.member_num > 0 {
                forum.member_num = detail.member_num;
                changed = true;
            }
            let detail_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
                (detail.post_num > 0).then_some(detail.post_num),
                (detail.thread_num > 0).then_some(detail.thread_num),
            );
            if !detail_placeholder {
                let forum_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
                    (forum.post_num > 0).then_some(forum.post_num),
                    (forum.thread_num > 0).then_some(forum.thread_num),
                );
                if (forum_placeholder || forum.post_num <= 0) && detail.post_num > 0 {
                    forum.post_num = detail.post_num;
                    changed = true;
                }
                if (forum_placeholder || forum.thread_num <= 0) && detail.thread_num > 0 {
                    forum.thread_num = detail.thread_num;
                    changed = true;
                }
            }
            if forum.nav_tabs.is_empty() && !detail.nav_tabs.is_empty() {
                forum.nav_tabs = detail.nav_tabs;
                changed = true;
            }
        }
        let still_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
            (forum.post_num > 0).then_some(forum.post_num),
            (forum.thread_num > 0).then_some(forum.thread_num),
        );
        if forum.member_num <= 0 || forum.post_num <= 0 || forum.thread_num <= 0 || still_placeholder
        {
            let bduss_opt = (!bduss.is_empty()).then_some(bduss);
            if let Ok(Some((member_num, post_num, thread_num, nav_tabs))) =
                self.tieba.get_forum_meta_fallback(fname, bduss_opt).await
                && (member_num > 0 || post_num > 0 || thread_num > 0 || !nav_tabs.is_empty())
            {
                if forum.member_num <= 0 && member_num > 0 {
                    forum.member_num = member_num;
                    changed = true;
                }
                let fb_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
                    (post_num > 0).then_some(post_num),
                    (thread_num > 0).then_some(thread_num),
                );
                if !fb_placeholder {
                    if (still_placeholder || forum.post_num <= 0) && post_num > 0 {
                        forum.post_num = post_num;
                        changed = true;
                    }
                    if (still_placeholder || forum.thread_num <= 0) && thread_num > 0 {
                        forum.thread_num = thread_num;
                        changed = true;
                    }
                }
                if forum.nav_tabs.is_empty() && !nav_tabs.is_empty() {
                    forum.nav_tabs = nav_tabs;
                    changed = true;
                }
            }
        }
        if changed {
            forum.updated_at = Utc::now();
            let _ = self.store.upsert_forum(&forum).await;
        }
    }

    /// Round 9 性能点 2：轻量用户资料卡（跳过耗时的历史发帖与管辖吧并发核查，首屏 < 150ms）。
    pub async fn build_user_card_lite(&self, portrait: &str) -> Result<UserCard> {
        let (_, bduss, _) = self.auth_tuple_or_guest(None).await?;
        let mut card = self.tieba.resolve_user(portrait, &bduss).await?;
        self.hydrate_hidden_user_name(&mut card, &bduss).await;
        // 后台记录用户历史昵称/真名/贴吧号，绝不阻塞轻量资料卡返回
        self.spawn_record_author_aliases(vec![crate::db::ObservedUserAlias {
            portrait: card.portrait.clone(),
            user_id: card.user_id,
            tieba_uid: card.tieba_uid,
            user_name: card.user_name.clone(),
            nick_name: card.nick_name.clone(),
        }]);
        card.local_note = self
            .store
            .get_user_note(&card.portrait)
            .await
            .unwrap_or(None);
        card.managed_forum_statuses = Vec::new();
        card.recent_posts = Vec::new();
        card.local_snapshots = Vec::new();
        Ok(card)
    }

    /// Round 9 性能点 2：独立后台接口，有界 4 路并发核查管辖吧封禁/吧务状态。
    pub async fn build_user_mod_status(&self, portrait: &str) -> Result<UserModStatusResponse> {
        let (_, bduss, stoken) = self.auth_tuple_or_guest(None).await?;
        let card = self.tieba.resolve_user(portrait, &bduss).await?;
        let local_note = self
            .store
            .get_user_note(&normalize_portrait(&card.portrait))
            .await
            .unwrap_or(None);
        let is_whitelisted = local_note.as_ref().is_some_and(is_whitelisted_note);
        let managed_forums: Vec<_> = self
            .store
            .list_forums()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|f| f.bawu_role != BawuRole::None)
            .collect();
        let mut account_creds: HashMap<String, (String, Option<String>, u32)> = HashMap::new();
        for f in &managed_forums {
            if let Some(ref aid) = f.managed_by_account_id
                && !account_creds.contains_key(aid)
                && let Ok(Some(acc)) = self.store.get_account_with_secrets(aid).await
            {
                account_creds.insert(
                    aid.clone(),
                    (acc.bduss, acc.stoken, acc.account.max_block_days),
                );
            }
        }
        let loop_bans = self.store.list_loop_bans(None).await.unwrap_or_default();
        let now_ts = Utc::now().timestamp();
        let target_portrait = card.portrait.clone();
        let target_name = card.user_name.clone();
        let target_nick = card.nick_name.clone();
        let target_uid = card.user_id;
        let statuses: Vec<UserModForumStatus> = futures_util::stream::iter(managed_forums.into_iter().map(|f| {
            let tieba = self.tieba.clone();
            let (fb_bduss, fb_stoken, max_block_days) = f
                .managed_by_account_id
                .as_deref()
                .and_then(|aid| account_creds.get(aid))
                .cloned()
                .unwrap_or_else(|| (bduss.clone(), stoken.clone(), 10));
            let tp = target_portrait.clone();
            let tn = target_name.clone();
            let tnn = target_nick.clone();
            let loop_task_id = loop_bans
                .iter()
                .find(|t| t.fid == f.fid && t.portrait == tp && t.status == LoopBanStatus::Active)
                .map(|t| t.id.clone());
            async move {
                let (bawu_res, block_entry) = tokio::join!(
                    tieba.get_bawu_info(f.fid),
                    Self::find_user_block_entry_with(
                        tieba.as_ref(),
                        &fb_bduss,
                        fb_stoken.as_deref(),
                        f.fid,
                        target_uid,
                        &tp,
                        &tn,
                        &tnn,
                    ),
                );
                let is_target_bawu = bawu_res.ok().is_some_and(|list| {
                    list.iter().any(|m| {
                        (!tp.is_empty() && m.portrait == tp)
                            || (target_uid > 0 && m.user_id == target_uid)
                    })
                });
                let block_info = block_entry
                    .as_ref()
                    .map(|b| tieba_prime_tieba::remaining_block_info(b, now_ts));
                UserModForumStatus {
                    fid: f.fid,
                    fname: f.fname,
                    bawu_account_id: f
                        .managed_by_account_id
                        .clone()
                        .unwrap_or_else(|| "default".to_string()),
                    bawu_role: f.bawu_role,
                    max_block_days,
                    is_target_bawu,
                    is_blocked: block_entry.is_some(),
                    block_days_left: block_info.and_then(|i| i.days_left),
                    block_total_days: block_info.and_then(|i| i.total_days),
                    block_end_time: block_info.and_then(|i| i.end_time),
                    block_remaining_secs: block_info.and_then(|i| i.remaining_secs),
                    loop_ban_task_id: loop_task_id,
                    is_whitelisted,
                }
            }
        }))
        .buffer_unordered(4)
        .collect()
        .await;
        Ok(UserModStatusResponse {
            portrait: card.portrait,
            managed_forum_statuses: statuses,
        })
    }

    pub(crate) fn ban_entry_matches_user(
        entry: &tieba_prime_domain::BanListEntry,
        target_uid: i64,
        target_portrait: &str,
        target_user_name: &str,
        target_nick_name: &str,
    ) -> bool {
        if target_uid > 0 && entry.user_id > 0 && entry.user_id == target_uid {
            return true;
        }
        let tp = tieba_prime_tieba::clean_portrait(target_portrait);
        let ep = tieba_prime_tieba::clean_portrait(&entry.portrait);
        if !tp.is_empty() && !ep.is_empty() && ep == tp {
            return true;
        }
        let tun = target_user_name.trim();
        if !tun.is_empty() && entry.user_name.trim() == tun {
            return true;
        }
        let tnn = target_nick_name.trim();
        !tnn.is_empty() && (entry.nick_name.trim() == tnn || entry.user_name.trim() == tnn)
    }

    #[allow(clippy::too_many_arguments)]
    async fn find_user_block_entry(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        target_uid: i64,
        target_portrait: &str,
        target_user_name: &str,
        target_nick_name: &str,
    ) -> Option<tieba_prime_domain::BanListEntry> {
        Self::find_user_block_entry_with(
            self.tieba.as_ref(),
            bduss,
            stoken,
            fid,
            target_uid,
            target_portrait,
            target_user_name,
            target_nick_name,
        )
        .await
    }

    /// 查询目标用户在指定贴吧的实时封禁条目：
    /// 1) 优先用百度 `/mo/q/bawublock?word=` 按用户名/昵称精准搜索，避免仅看第 1 页（20 条）漏掉较早封禁；
    /// 2) 若关键词未命中或目标无可用关键词，再回查第 1 页兜底；
    /// 3) 统一按 `user_id` / `portrait` / `user_name` / `nick_name` 四重匹配，防止网页端不带 `portrait` 或隐藏 `user_name` 误判“正常”。
    #[allow(clippy::too_many_arguments)]
    async fn find_user_block_entry_with(
        tieba: &dyn tieba_prime_tieba::TiebaGateway,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        target_uid: i64,
        target_portrait: &str,
        target_user_name: &str,
        target_nick_name: &str,
    ) -> Option<tieba_prime_domain::BanListEntry> {
        let mut keywords: Vec<&str> = Vec::with_capacity(2);
        for raw in [target_user_name.trim(), target_nick_name.trim()] {
            if !raw.is_empty() && !raw.starts_with("tb.1.") && !keywords.contains(&raw) {
                keywords.push(raw);
            }
        }
        for kw in &keywords {
            if let Ok(entries) = tieba.search_blocks(bduss, stoken, fid, kw, 1).await
                && let Some(hit) = entries.into_iter().find(|b| {
                    Self::ban_entry_matches_user(
                        b,
                        target_uid,
                        target_portrait,
                        target_user_name,
                        target_nick_name,
                    )
                })
            {
                return Some(hit);
            }
        }
        if let Ok(entries) = tieba.get_blocks(bduss, stoken, fid, 1).await {
            return entries.into_iter().find(|b| {
                Self::ban_entry_matches_user(
                    b,
                    target_uid,
                    target_portrait,
                    target_user_name,
                    target_nick_name,
                )
            });
        }
        None
    }

    /// Round 9 性能点 2：按需懒加载用户历史发帖/回复分页。
    /// 与 `build_user_dossier` 统一规范化 portrait 后共用同一份 60s TTL + 并发单飞缓存。
    pub async fn build_user_posts_page(
        &self,
        portrait: &str,
        page: u32,
        rn: u32,
    ) -> Result<UserPostsPage> {
        let (_, bduss, _) = self.auth_tuple_or_guest(None).await?;
        let trimmed = portrait.trim();
        let card_res = self.tieba.resolve_user(trimmed, &bduss).await;
        let canonical_portrait = if trimmed.starts_with("tb.1.") {
            tieba_prime_tieba::clean_portrait(trimmed)
        } else if let Ok(ref card) = card_res {
            let cp = tieba_prime_tieba::clean_portrait(&card.portrait);
            if !cp.is_empty() {
                cp
            } else {
                trimmed.to_string()
            }
        } else {
            trimmed.to_string()
        };
        let (posts_res, local_snapshots) = tokio::join!(
            self.tieba.get_user_posts(&canonical_portrait, page, &bduss),
            async {
                if page == 1 {
                    self.store
                        .list_archived_posts(&canonical_portrait)
                        .await
                        .unwrap_or_default()
                } else {
                    Vec::new()
                }
            }
        );
        let mut items = posts_res.unwrap_or_default();
        let mut is_hide_posts = card_res.as_ref().is_ok_and(|c| c.is_hide_posts);
        if page == 1 && items.is_empty() {
            if !is_hide_posts {
                is_hide_posts = self
                    .tieba
                    .check_user_posts_hidden(&canonical_portrait, &bduss)
                    .await
                    .unwrap_or(false);
            }
            let post_num = card_res.as_ref().map(|c| c.post_num).unwrap_or(0);
            if is_hide_posts || post_num > 0 {
                let mut seen = HashSet::new();
                for snap in &local_snapshots {
                    if seen.insert(snapshot_dedup_key(snap)) {
                        items.push(snap.clone());
                    }
                }
                let mut tmp_card = card_res.ok().unwrap_or(UserCard {
                    portrait: canonical_portrait.clone(),
                    user_id: 0,
                    tieba_uid: 0,
                    user_name: String::new(),
                    nick_name: String::new(),
                    avatar_url: String::new(),
                    tb_age: String::new(),
                    ip_location: String::new(),
                    intro: String::new(),
                    post_num: 0,
                    fan_num: 0,
                    follow_num: 0,
                    like_forum_num: 0,
                    total_agree_num: 0,
                    is_followed: false,
                    sex: 0,
                    is_svip: false,
                    is_hide_posts,
                    local_note: None,
                    managed_forum_statuses: Vec::new(),
                    recent_posts: Vec::new(),
                    local_snapshots: Vec::new(),
                });
                if tieba_prime_tieba::clean_user_name(&tmp_card.user_name).is_empty() {
                    self.hydrate_hidden_user_name(&mut tmp_card, &bduss).await;
                }
                let query_un = tieba_prime_tieba::clean_user_name(&tmp_card.user_name);
                let query_nick = tmp_card.nick_name.trim().to_string();
                let has_searchable_name = (!query_un.is_empty()
                    && !tieba_prime_tieba::is_visually_blank_name(&query_un))
                    || (!query_nick.is_empty()
                        && query_nick != "-"
                        && !tieba_prime_tieba::is_visually_blank_name(&query_nick));
                if has_searchable_name {
                    let fallback_res = tokio::time::timeout(
                        std::time::Duration::from_millis(2500),
                        self.tieba.search_user_posts_global(
                            &query_un,
                            &query_nick,
                            &canonical_portrait,
                            &bduss,
                        ),
                    )
                    .await;
                    if let Ok(Ok(found)) = fallback_res {
                        for snap in found {
                            if seen.insert(snapshot_dedup_key(&snap)) {
                                items.push(snap);
                            }
                        }
                    }
                }
            }
        }
        let has_more = !is_hide_posts && items.len() >= rn as usize;
        items.truncate(rn as usize);
        Ok(UserPostsPage {
            items,
            local_snapshots,
            is_hide_posts,
            has_more,
            next_page: if has_more { page + 1 } else { page },
        })
    }

    pub async fn build_user_dossier(&self, portrait: &str) -> Result<UserDossier> {
        let (acc_id, bduss, _) = self.auth_tuple_or_guest(None).await?;
        let acc_scope = acc_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("guest")
            .to_string();
        let trimmed = portrait.trim();
        let raw_key = format!("{acc_scope}:{}", trimmed.to_ascii_lowercase());
        if let Some(hit) = self.user_dossier_cache.get(&raw_key) {
            return Ok(hit);
        }
        // 复用已缓存的 `resolve_user` 拿到规范化 portrait 与 user_id，
        // 让主页「动态」与「查成分」共用同一份第 1 页历史发言缓存 + 单飞去重，
        // 并把 `build_user_card` 与 `get_user_follow_forums` 并发执行。
        let base_card = self.tieba.resolve_user(trimmed, &bduss).await.ok();
        let canonical = base_card
            .as_ref()
            .map(|c| c.portrait.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| trimmed.split('?').next().unwrap_or(trimmed).trim())
            .to_string();
        let canonical_key = format!("{acc_scope}:{}", canonical.to_ascii_lowercase());
        let base_uid = base_card.as_ref().map(|c| c.user_id).unwrap_or(0);

        let dossier = self
            .user_dossier_cache
            .get_or_try_build(canonical_key.clone(), || async {
                self.build_user_dossier_uncached(&canonical, base_uid, &bduss)
                    .await
            })
            .await?;

        if raw_key != canonical_key {
            self.user_dossier_cache.put(raw_key, dossier.clone());
        }
        Ok(dossier)
    }

    async fn build_user_dossier_uncached(
        &self,
        canonical_portrait: &str,
        base_uid: i64,
        bduss: &str,
    ) -> Result<UserDossier> {
        let (card_res, pre_follows, pre_aliases) = tokio::join!(
            self.build_user_card(canonical_portrait),
            async {
                if base_uid > 0 || canonical_portrait.starts_with("tb.1.") {
                    Some(
                        self.tieba
                            .get_user_follow_forums(canonical_portrait, base_uid, bduss)
                            .await,
                    )
                } else {
                    None
                }
            },
            self.store.list_aliases_for_portrait(canonical_portrait)
        );
        let card = card_res?;
        let aliases = if card.portrait == canonical_portrait {
            pre_aliases?
        } else {
            self.store.list_aliases_for_portrait(&card.portrait).await?
        };

        // 多源合并足迹：公开关注 + 本机快照 + 历史发言反推
        let mut fp_map: HashMap<i64, UserForumFootprint> = HashMap::new();
        let mut degraded_notes: Vec<String> = Vec::new();
        let (public_follows, follows_failed) = match pre_follows {
            Some(Ok(list))
                if card.portrait == canonical_portrait
                    && (base_uid == card.user_id || !list.is_empty()) =>
            {
                (list, false)
            }
            Some(Err(err)) if card.portrait == canonical_portrait && base_uid == card.user_id => {
                tracing::warn!(
                    portrait = %card.portrait,
                    error = %err,
                    "build_user_dossier: pre_follows failed"
                );
                (Vec::new(), true)
            }
            _ => match self
                .tieba
                .get_user_follow_forums(&card.portrait, card.user_id, bduss)
                .await
            {
                Ok(list) => (list, false),
                Err(err) => {
                    tracing::warn!(
                        portrait = %card.portrait,
                        error = %err,
                        "build_user_dossier: get_user_follow_forums failed"
                    );
                    (Vec::new(), true)
                }
            },
        };
        let like_visibility = if !public_follows.is_empty() {
            "public".to_string()
        } else if follows_failed {
            degraded_notes.push("关注吧列表拉取失败，无法判断对方是否隐藏关注或零关注".to_string());
            "unknown".to_string()
        } else {
            "hidden".to_string()
        };
        for mut fp in public_follows {
            fp_map.insert(fp.fid, fp.clone());
            let _ = self
                .store
                .upsert_user_snapshot(&StoredSnapshot {
                    fid: fp.fid,
                    fname: fp.fname.clone(),
                    portrait: card.portrait.clone(),
                    user_name: card.user_name.clone(),
                    nick_name: card.nick_name.clone(),
                    level: fp.level,
                    level_name: fp.level_name.clone(),
                    is_follow: fp.is_follow,
                    sign_days: fp.sign_days,
                    bawu_role: fp.bawu_role,
                    last_seen_at: Utc::now(),
                })
                .await;
            fp.sources.clear();
        }

        for snap in self.store.list_snapshots_for_portrait(&card.portrait).await? {
            let entry = fp_map.entry(snap.fid).or_insert_with(|| UserForumFootprint {
                fid: snap.fid,
                fname: if snap.fname.is_empty() {
                    format!("fid_{}", snap.fid)
                } else {
                    snap.fname.clone()
                },
                avatar_url: String::new(),
                is_follow: snap.is_follow,
                level: snap.level,
                level_name: snap.level_name.clone(),
                post_count: 0,
                sign_days: snap.sign_days,
                bawu_role: snap.bawu_role,
                sources: Vec::new(),
                last_active_at: Some(snap.last_seen_at),
            });
            entry.level = entry.level.max(snap.level);
            if entry.is_follow.is_none() {
                entry.is_follow = snap.is_follow;
            }
            if !entry.sources.contains(&FootprintSource::LocalArchive) {
                entry.sources.push(FootprintSource::LocalArchive);
            }
        }

        // 时间线去重合并（远端 + 本机留档）
        let mut seen_ids = HashSet::new();
        let mut timeline = Vec::new();
        for item in card
            .recent_posts
            .iter()
            .chain(card.local_snapshots.iter())
        {
            if seen_ids.insert(snapshot_dedup_key(item)) {
                timeline.push(item.clone());
            }
        }

        let mut used_search_fallback = false;
        let mut search_fallback_count: u32 = 0;
        if card.is_hide_posts || timeline.len() < 5 {
            let query_user_name = card.user_name.trim().to_string();
            let query_nick_name = card.nick_name.trim().to_string();
            let query_portrait = card.portrait.trim().to_string();
            let tieba_global = self.tieba.clone();
            let bduss_global = bduss;
            let global_un = tieba_prime_tieba::clean_user_name(&query_user_name);
            let global_nn = query_nick_name.clone();
            let global_p = query_portrait.clone();
            let global_has_name = (!global_un.is_empty()
                && !tieba_prime_tieba::is_visually_blank_name(&global_un))
                || (!global_nn.trim().is_empty()
                    && global_nn.trim() != "-"
                    && !tieba_prime_tieba::is_visually_blank_name(&global_nn));

            let global_fut = async move {
                if !global_has_name {
                    return (Vec::new(), false);
                }
                match tokio::time::timeout(
                    std::time::Duration::from_millis(2500),
                    tieba_global.search_user_posts_global(
                        &global_un,
                        &global_nn,
                        &global_p,
                        bduss_global,
                    ),
                )
                .await
                {
                    Ok(Ok(found)) => (found, false),
                    Ok(Err(err)) => {
                        tracing::warn!(error = %err, "build_user_dossier: global search fallback failed");
                        (Vec::new(), true)
                    }
                    Err(_) => {
                        tracing::warn!("build_user_dossier: global search fallback timed out");
                        (Vec::new(), true)
                    }
                }
            };

            let local_forums = match self.store.list_forums().await {
                Ok(list) => list,
                Err(err) => {
                    tracing::warn!(error = %err, "build_user_dossier: list_forums failed");
                    degraded_notes.push("本地已绑定贴吧列表读取失败，已跳过站内补充检索".to_string());
                    Vec::new()
                }
            };
            let forum_fut = async {
                let mut forum_found = Vec::new();
                let mut forum_failed_count = 0usize;
                let handle = if !query_user_name.is_empty() {
                    query_user_name.as_str()
                } else {
                    query_nick_name.as_str()
                };
                if !handle.is_empty() {
                    for f in local_forums.into_iter().take(5) {
                        match tokio::time::timeout(
                            std::time::Duration::from_secs(5),
                            self.tieba
                                .search_user_posts_in_forum(f.fid, &f.fname, handle, bduss),
                        )
                        .await
                        {
                            Ok(Ok(found)) => forum_found.extend(found),
                            Ok(Err(err)) => {
                                tracing::warn!(fid = f.fid, forum = %f.fname, error = %err, "build_user_dossier: forum search fallback failed");
                                forum_failed_count += 1;
                            }
                            Err(_) => {
                                tracing::warn!(fid = f.fid, forum = %f.fname, "build_user_dossier: forum search fallback timed out");
                                forum_failed_count += 1;
                            }
                        }
                    }
                }
                (forum_found, forum_failed_count)
            };

            let ((forum_found, forum_failed_count), (global_found, global_failed)) =
                tokio::join!(forum_fut, global_fut);
            if global_failed {
                degraded_notes.push("全站公开检索失败或超时，发言记录可能不完整".to_string());
            }
            if forum_failed_count > 0 {
                degraded_notes.push(format!(
                    "{forum_failed_count} 个贴吧的站内检索失败或超时，发言记录可能不完整"
                ));
            }
            if !forum_found.is_empty() || !global_found.is_empty() {
                used_search_fallback = true;
            }
            for item in forum_found.into_iter().chain(global_found) {
                if seen_ids.insert(snapshot_dedup_key(&item)) {
                    search_fallback_count = search_fallback_count.saturating_add(1);
                    timeline.push(item);
                }
            }
        }

        timeline.sort_by_key(|a| std::cmp::Reverse(a.created_at));

        for item in &timeline {
            let map_fid = if item.fid > 0 {
                item.fid
            } else if !item.fname.trim().is_empty() {
                let norm = item.fname.trim().trim_end_matches('吧').to_lowercase();
                fp_map
                    .iter()
                    .find(|(_, v)| v.fname.trim().trim_end_matches('吧').to_lowercase() == norm)
                    .map(|(k, _)| *k)
                    .unwrap_or(0)
            } else {
                0
            };
            if map_fid <= 0 && item.fname.trim().is_empty() {
                continue;
            }
            let entry = if map_fid > 0 {
                fp_map.entry(map_fid).or_insert_with(|| UserForumFootprint {
                    fid: map_fid,
                    fname: item.fname.clone(),
                    avatar_url: String::new(),
                    is_follow: None,
                    level: 0,
                    level_name: String::new(),
                    post_count: 0,
                    sign_days: None,
                    bawu_role: BawuRole::None,
                    sources: Vec::new(),
                    last_active_at: Some(item.created_at),
                })
            } else {
                let mut hash: i64 = 0;
                for b in item.fname.trim().trim_end_matches('吧').as_bytes() {
                    hash = hash.wrapping_mul(131).wrapping_add(i64::from(*b));
                }
                let synthetic_key = -(hash.abs().max(1));
                fp_map
                    .entry(synthetic_key)
                    .or_insert_with(|| UserForumFootprint {
                        fid: 0,
                        fname: item.fname.clone(),
                        avatar_url: String::new(),
                        is_follow: None,
                        level: 0,
                        level_name: String::new(),
                        post_count: 0,
                        sign_days: None,
                        bawu_role: BawuRole::None,
                        sources: Vec::new(),
                        last_active_at: Some(item.created_at),
                    })
            };
            entry.post_count = entry.post_count.saturating_add(1);
            if item.source == "search_fallback"
                && !entry.sources.contains(&FootprintSource::SearchFallback)
            {
                entry.sources.push(FootprintSource::SearchFallback);
            }
            if entry
                .last_active_at
                .is_none_or(|prev| item.created_at > prev)
            {
                entry.last_active_at = Some(item.created_at);
            }
            if !entry.sources.contains(&FootprintSource::HistoryInferred) {
                entry.sources.push(FootprintSource::HistoryInferred);
            }
        }

        let mut forum_footprints: Vec<UserForumFootprint> = fp_map.into_values().collect();
        forum_footprints.sort_by(|a, b| {
            b.post_count
                .cmp(&a.post_count)
                .then_with(|| b.level.cmp(&a.level))
        });

        // 近 12 周（84 天）每日活跃热力图（按北京时间 UTC+8 分桶）
        let cst = FixedOffset::east_opt(8 * 3600).expect("UTC+8 offset valid");
        let today = Utc::now().with_timezone(&cst).date_naive();
        let mut daily_counts: HashMap<String, u32> = HashMap::new();
        let mut hourly_counts = [0u32; 24];

        for item in &timeline {
            let local_dt = item.created_at.with_timezone(&cst);
            let date_key = local_dt.date_naive().format("%Y-%m-%d").to_string();
            *daily_counts.entry(date_key).or_insert(0) += 1;
            let hour = local_dt.hour() as usize;
            if hour < 24 {
                hourly_counts[hour] += 1;
            }
        }

        let mut daily_activity = Vec::with_capacity(84);
        for offset in (0..84).rev() {
            let d = today - Duration::days(offset);
            let ds = d.format("%Y-%m-%d").to_string();
            let count = daily_counts.get(&ds).copied().unwrap_or(0);
            daily_activity.push(DailyActivityBucket { date: ds, count });
        }

        let hourly_activity: Vec<HourlyActivityBucket> = hourly_counts
            .iter()
            .enumerate()
            .map(|(h, c)| HourlyActivityBucket {
                hour: h as u8,
                count: *c,
            })
            .collect();

        let top_keywords = extract_dossier_top_keywords(&timeline, 20);

        let privacy = UserPrivacySummary {
            post_visibility: if card.is_hide_posts {
                "hidden".to_string()
            } else {
                "public".to_string()
            },
            like_visibility,
            like_forum_count_hint: None,
            used_legacy_fallback: false,
            used_search_fallback,
            search_fallback_count,
            summary_note: if card.is_hide_posts {
                Some(format!(
                    "该用户隐藏了主页动态，以下结合公开帖子索引检索到 {search_fallback_count} 条公开足迹"
                ))
            } else {
                None
            },
        };

        Ok(UserDossier {
            card,
            aliases,
            privacy,
            forum_footprints,
            timeline,
            daily_activity,
            hourly_activity,
            top_keywords,
            degraded_notes,
            generated_at: Utc::now(),
        })
    }

    pub async fn probe_user_forums(
        &self,
        portrait: &str,
        req: &ProbeUserForumsRequest,
    ) -> Result<ProbeUserForumsResponse> {
        let (_, bduss, stoken) = self.auth_tuple_or_guest(None).await?;
        let mut targets: Vec<(i64, String)> = Vec::new();
        let mut failed_forums: Vec<String> = Vec::new();
        let mut degraded_notes: Vec<String> = Vec::new();
        for fid in &req.fids {
            let f = self.resolve_forum_by_fid(*fid, &bduss, stoken.as_deref()).await;
            targets.push((*fid, f.fname));
        }
        for name in &req.forum_names {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                continue;
            }
            match self.tieba.resolve_forum(trimmed, &bduss, stoken.as_deref()).await {
                Ok(f) => {
                    if !targets.iter().any(|(id, _)| *id == f.fid) {
                        targets.push((f.fid, f.fname));
                    }
                }
                Err(err) => {
                    tracing::warn!(forum = trimmed, error = %err, "probe_user_forums: resolve_forum failed");
                    failed_forums.push(trimmed.to_string());
                    degraded_notes.push(format!("贴吧「{trimmed}」解析失败：{err}"));
                }
            }
        }

        let mut footprints = Vec::new();
        for (fid, fname) in targets {
            match self
                .tieba
                .probe_user_forum_level(fid, &fname, portrait, &bduss)
                .await
            {
                Ok(Some(fp)) => {
                    if let Err(err) = self
                        .store
                        .upsert_user_snapshot(&StoredSnapshot {
                            fid: fp.fid,
                            fname: fp.fname.clone(),
                            portrait: portrait.to_string(),
                            user_name: String::new(),
                            nick_name: String::new(),
                            level: fp.level,
                            level_name: fp.level_name.clone(),
                            is_follow: fp.is_follow,
                            sign_days: fp.sign_days,
                            bawu_role: fp.bawu_role,
                            last_seen_at: Utc::now(),
                        })
                        .await
                    {
                        tracing::warn!(fid, error = %err, "probe_user_forums: snapshot persist failed");
                    }
                    footprints.push(fp);
                }
                Ok(None) => {}
                Err(err) => {
                    let label = if fname.trim().is_empty() {
                        format!("fid:{fid}")
                    } else {
                        fname.clone()
                    };
                    tracing::warn!(fid, forum = %label, error = %err, "probe_user_forums: probe_user_forum_level failed");
                    failed_forums.push(label.clone());
                    degraded_notes.push(format!("贴吧「{label}」等级探测失败：{err}"));
                }
            }
        }
        Ok(ProbeUserForumsResponse {
            portrait: portrait.to_string(),
            footprints,
            failed_forums,
            degraded_notes,
        })
    }
}


pub(super) fn snapshot_dedup_key(item: &ContentSnapshot) -> (i64, i64, i64) {
    (item.tid, item.pid.unwrap_or(0), item.cid.unwrap_or(0))
}

pub(super) fn is_main_thread_snapshot(item: &ContentSnapshot) -> bool {
    item.pid.is_none()
        && item.cid.is_none()
        && !item.title.trim_start().starts_with("回复")
}

#[cfg(test)]
mod dedup_tests {
    use super::*;

    fn sample_snap(tid: i64, pid: Option<i64>, cid: Option<i64>) -> ContentSnapshot {
        ContentSnapshot {
            id: format!("{tid}-{}-{}", pid.unwrap_or(0), cid.unwrap_or(0)),
            fid: 1,
            fname: "测试".into(),
            tid,
            pid,
            cid,
            floor: Some(1),
            portrait: "tb.1.f348069d.mz_OGAuxmGFpTkByHMzyVA".into(),
            author_name: "u".into(),
            title: "t".into(),
            content: "c".into(),
            images: Vec::new(),
            source: "remote".into(),
            created_at: Utc::now(),
        }
    }

    #[test]
    fn snapshot_dedup_key_distinguishes_sub_post_cid_on_same_floor() {
        let floor = sample_snap(100, Some(200), None);
        let sub_a = sample_snap(100, Some(200), Some(301));
        let sub_b = sample_snap(100, Some(200), Some(302));
        let sub_a_dup = sample_snap(100, Some(200), Some(301));

        let mut seen = HashSet::new();
        assert!(seen.insert(snapshot_dedup_key(&floor)));
        assert!(seen.insert(snapshot_dedup_key(&sub_a)));
        assert!(seen.insert(snapshot_dedup_key(&sub_b)));
        assert!(!seen.insert(snapshot_dedup_key(&sub_a_dup)));
        assert_eq!(seen.len(), 3);
    }

    #[tokio::test]
    async fn probe_user_forums_reports_failed_resolution_and_probe_errors() {
        let gw = Arc::new(crate::state::W1cMockGateway::default());
        gw.fail_probe_level
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let (state, _acc_id) = crate::state::test_make_state(gw).await;

        let res = state
            .probe_user_forums(
                "tb.1.target",
                &ProbeUserForumsRequest {
                    forum_names: vec!["不存在的吧".into()],
                    fids: vec![1001],
                },
            )
            .await
            .expect("probe should degrade gracefully rather than swallow as empty");

        assert!(res.footprints.is_empty());
        assert_eq!(res.failed_forums.len(), 2);
        assert!(res.failed_forums.iter().any(|f| f == "不存在的吧"));
        assert_eq!(res.degraded_notes.len(), 2);
    }

    #[test]
    fn ban_entry_matches_by_uid_or_nickname_when_bawublock_omits_portrait() {
        let entry = tieba_prime_domain::BanListEntry {
            user_id: 3096418125,
            user_name: String::new(),
            nick_name: "我接下来要说".into(),
            portrait: String::new(),
            day: 90,
            block_time: 1_800_000_000,
        };
        // 按 user_id 命中（即便 portrait 和 user_name 都为空）
        assert!(AppState::ban_entry_matches_user(
            &entry,
            3096418125,
            "tb.1.abcdef?t=123",
            "",
            "别的昵称",
        ));
        // 按 nick_name 命中（即便 uid 未知且 portrait 为空）
        assert!(AppState::ban_entry_matches_user(
            &entry,
            0,
            "tb.1.abcdef",
            "",
            "我接下来要说",
        ));
        // 不匹配无关用户
        assert!(!AppState::ban_entry_matches_user(
            &entry,
            999,
            "tb.1.other",
            "other_un",
            "无关用户",
        ));
    }

    #[tokio::test]
    async fn find_user_block_entry_finds_banned_user_via_search_blocks_beyond_page_one() {
        let gw = crate::state::test_support::W1cMockGateway::default();
        gw.search_blocks_entries
            .lock()
            .unwrap()
            .push(tieba_prime_domain::BanListEntry {
                user_id: 3096418125,
                user_name: String::new(),
                nick_name: "我接下来要说".into(),
                portrait: String::new(),
                day: 90,
                block_time: 1_700_000_000,
            });
        let found = AppState::find_user_block_entry_with(
            &gw,
            "bduss",
            Some("stoken"),
            1001,
            3096418125,
            "tb.1.target",
            "",
            "我接下来要说",
        )
        .await;
        let entry = found.expect("should hit banned user via search_blocks even when page 1 is empty");
        assert_eq!(entry.user_id, 3096418125);
        assert_eq!(entry.day, 90);
        assert_eq!(
            gw.search_blocks_words.lock().unwrap().as_slice(),
            &["我接下来要说".to_string()]
        );
    }
}
