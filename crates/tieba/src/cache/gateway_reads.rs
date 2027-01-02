use super::*;

impl<G: TiebaGateway + ?Sized + 'static> CachedTiebaGateway<G> {
    pub(super) async fn get_self_info_impl(&self, bduss: &str, stoken: Option<&str>) -> Result<SelfInfo> {
        self.inner.get_self_info(bduss, stoken).await
    }

    pub(super) async fn qr_login_start_impl(&self) -> Result<QrLoginSession> {
        self.inner.qr_login_start().await
    }

    pub(super) async fn qr_login_poll_impl(&self, sign: &str) -> Result<QrLoginPoll> {
        self.inner.qr_login_poll(sign).await
    }

    pub(super) async fn resolve_forum_impl(&self, fname: &str, bduss: &str, stoken: Option<&str>) -> Result<Forum> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("forum:{auth}:{}", fname.trim());
        let val = self
            .get_or_fetch(
                key,
                self.config.forum_detail_ttl,
                CacheTags::default(),
                || async {
                    self.inner
                        .resolve_forum(fname, bduss, stoken)
                        .await
                        .map(CachedValue::Forum)
                },
                |value, tags| {
                    if let CachedValue::Forum(forum) = value
                        && forum.fid > 0
                    {
                        tags.forum_fid = Some(forum.fid);
                    }
                },
            )
            .await?;
        match val {
            CachedValue::Forum(forum) => Ok(forum),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_forum_detail_impl(&self, fid: i64, bduss: &str) -> Result<Forum> {
        let auth = auth_fingerprint(bduss, None);
        let key = format!("forum_detail:{auth}:{fid}");
        let val = self
            .get_or_fetch(
                key,
                self.config.forum_detail_ttl,
                CacheTags {
                    forum_fid: Some(fid),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_forum_detail(fid, bduss)
                        .await
                        .map(CachedValue::Forum)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::Forum(forum) => Ok(forum),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn resolve_forum_checked_impl(
        &self,
        fname: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<(Forum, ModeratorCheck)> {
        self.inner.resolve_forum_checked(fname, bduss, stoken).await
    }

    pub(super) async fn get_message_unread_impl(
        &self,
        bduss: &str,
        force_refresh: bool,
    ) -> Result<MessageUnreadSummary> {
        let auth = auth_fingerprint(bduss, None);
        let val = self
            .fetch_message(
                format!("msg_unread:{auth}"),
                self.config.message_unread_ttl,
                &auth,
                force_refresh,
                || async {
                    self.inner
                        .get_message_unread(bduss, force_refresh)
                        .await
                        .map(CachedValue::MessageUnread)
                },
            )
            .await?;
        match val {
            CachedValue::MessageUnread(summary) => Ok(summary),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_reply_me_impl(
        &self,
        bduss: &str,
        page: u32,
        force_refresh: bool,
    ) -> Result<TiebaMessagePage> {
        let auth = auth_fingerprint(bduss, None);
        let val = self
            .fetch_message(
                format!("msg_reply:{auth}:{page}"),
                self.config.message_list_ttl,
                &auth,
                force_refresh,
                || async {
                    self.inner
                        .get_reply_me(bduss, page, force_refresh)
                        .await
                        .map(CachedValue::MessagePage)
                },
            )
            .await?;
        match val {
            CachedValue::MessagePage(list) => Ok(list),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_at_me_impl(
        &self,
        bduss: &str,
        page: u32,
        force_refresh: bool,
    ) -> Result<TiebaMessagePage> {
        let auth = auth_fingerprint(bduss, None);
        let val = self
            .fetch_message(
                format!("msg_at:{auth}:{page}"),
                self.config.message_list_ttl,
                &auth,
                force_refresh,
                || async {
                    self.inner
                        .get_at_me(bduss, page, force_refresh)
                        .await
                        .map(CachedValue::MessagePage)
                },
            )
            .await?;
        match val {
            CachedValue::MessagePage(list) => Ok(list),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_private_contacts_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        offset: u32,
    ) -> Result<PrivateMessageContactsResponse> {
        self.inner
            .get_private_contacts(bduss, stoken, offset)
            .await
    }

    pub(super) async fn get_private_messages_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        self_uid: i64,
        chat_uid: i64,
        cursor: i64,
    ) -> Result<PrivateMessageHistoryResponse> {
        self.inner
            .get_private_messages(bduss, stoken, self_uid, chat_uid, cursor)
            .await
    }

    pub(super) async fn mark_private_read_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        self_uid: i64,
        chat_uid: i64,
    ) -> Result<()> {
        self.inner
            .mark_private_read(bduss, stoken, self_uid, chat_uid)
            .await
    }

    pub(super) async fn get_follow_forums_impl(&self, bduss: &str) -> Result<Vec<Forum>> {
        self.inner.get_follow_forums(bduss).await
    }

    pub(super) async fn get_bawu_info_impl(&self, fid: i64) -> Result<Vec<BawuMember>> {
        let key = format!("bawu:anon:{fid}");
        let val = self
            .get_or_fetch(
                key,
                self.config.bawu_info_ttl,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_bawu_info(fid)
                        .await
                        .map(CachedValue::BawuInfo)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::BawuInfo(members) => Ok(members),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_threads_with_query_impl(
        &self,
        fid: i64,
        fname: &str,
        page: u32,
        sort: i32,
        query: &crate::gateway::ForumThreadsQuery,
        bduss: &str,
    ) -> Result<crate::gateway::ForumFeedResult> {
        self.inner
            .get_threads_with_query(fid, fname, page, sort, query, bduss)
            .await
    }

    pub(super) async fn get_threads_impl(
        &self,
        fid: i64,
        fname: &str,
        page: u32,
        sort: i32,
        bduss: &str,
    ) -> Result<Page<ThreadSummary>> {
        let auth = auth_fingerprint(bduss, None);
        let key = format!("threads:{auth}:{fid}:{fname}:{page}:{sort}");
        let inner = Arc::clone(&self.inner);
        let fname_owned = fname.to_string();
        let bduss_owned = bduss.to_string();
        let val = self
            .get_or_fetch_swr(
                key,
                self.config.threads_ttl,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    ..Default::default()
                },
                move || async move {
                    inner
                        .get_threads(fid, &fname_owned, page, sort, &bduss_owned)
                        .await
                        .map(CachedValue::Threads)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::Threads(page_data) => Ok(page_data),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_posts_impl(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
        bduss: &str,
    ) -> Result<ThreadDetail> {
        self.get_posts_sorted_impl(tid, page, lz_only, PostSort::Asc, bduss)
            .await
    }

    pub(super) async fn get_posts_sorted_impl(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
        sort: PostSort,
        bduss: &str,
    ) -> Result<ThreadDetail> {
        let auth = auth_fingerprint(bduss, None);
        let key = format!(
            "posts:{auth}:{tid}:{page}:{}:{}",
            if lz_only { 1 } else { 0 },
            sort.as_str()
        );
        let inner = Arc::clone(&self.inner);
        let bduss_owned = bduss.to_string();
        let val = self
            .get_or_fetch_swr(
                key,
                DEFAULT_POSTS_TTL,
                CacheTags::default(),
                move || async move {
                    inner
                        .get_posts_sorted(tid, page, lz_only, sort, &bduss_owned)
                        .await
                        .map(|d| CachedValue::Posts(Box::new(d)))
                },
                |value, tags| {
                    if let CachedValue::Posts(detail) = value
                        && detail.thread.fid > 0
                    {
                        tags.forum_fid = Some(detail.thread.fid);
                    }
                },
            )
            .await?;
        match val {
            CachedValue::Posts(detail) => Ok(*detail),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_comments_impl(
        &self,
        tid: i64,
        pid: i64,
        page: u32,
        bduss: &str,
    ) -> Result<Page<CommentItem>> {
        let auth = auth_fingerprint(bduss, None);
        let key = format!("comments:{auth}:{tid}:{pid}:{page}");
        let inner = Arc::clone(&self.inner);
        let bduss_owned = bduss.to_string();
        let val = self
            .get_or_fetch_swr(
                key,
                DEFAULT_COMMENTS_TTL,
                CacheTags::default(),
                move || async move {
                    inner
                        .get_comments(tid, pid, page, &bduss_owned)
                        .await
                        .map(CachedValue::Comments)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::Comments(page_data) => Ok(page_data),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn resolve_user_impl(&self, query: &str, bduss: &str) -> Result<UserCard> {
        let auth = auth_fingerprint(bduss, None);
        let key = format!("user_profile:{auth}:{}", query.trim());
        let val = self
            .get_or_fetch(
                key,
                self.config.user_read_ttl,
                CacheTags::default(),
                || async {
                    self.inner
                        .resolve_user(query, bduss)
                        .await
                        .map(|card| CachedValue::UserProfile(Box::new(card)))
                },
                |value, tags| {
                    if let CachedValue::UserProfile(card) = value {
                        let norm = normalize_portrait(&card.portrait);
                        if !norm.is_empty() {
                            tags.user_portrait = Some(norm);
                        }
                        if card.user_id > 0 {
                            tags.user_id = Some(card.user_id);
                        }
                    }
                },
            )
            .await?;
        match val {
            CachedValue::UserProfile(card) => Ok(*card),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_user_posts_impl(
        &self,
        portrait_or_uid: &str,
        page: u32,
        bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        let auth = auth_fingerprint(bduss, None);
        let norm = normalize_portrait(portrait_or_uid);
        let key = format!("user_posts:{auth}:{norm}:{page}");
        let parsed_uid = norm.parse::<i64>().ok().filter(|id| *id > 0);
        let initial_tags = CacheTags {
            forum_fid: None,
            user_portrait: (!norm.is_empty() && parsed_uid.is_none()).then_some(norm),
            user_id: parsed_uid,
        };
        let val = self
            .get_or_fetch(
                key,
                self.config.user_read_ttl,
                initial_tags,
                || async {
                    self.inner
                        .get_user_posts(portrait_or_uid, page, bduss)
                        .await
                        .map(CachedValue::UserPosts)
                },
                |value, tags| {
                    if tags.user_portrait.is_none()
                        && let CachedValue::UserPosts(posts) = value
                        && let Some(first) = posts.iter().find(|p| !p.portrait.is_empty())
                    {
                        tags.user_portrait = Some(normalize_portrait(&first.portrait));
                    }
                },
            )
            .await?;
        match val {
            CachedValue::UserPosts(posts) => Ok(posts),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn block_impl(
        &self,
        bduss: &str,
        fid: i64,
        fname: &str,
        portrait: &str,
        day: u32,
        reason: &str,
        flag_mode: LoopBanFlagMode,
    ) -> Result<()> {
        self.inner
            .block(bduss, fid, fname, portrait, day, reason, flag_mode)
            .await?;
        self.invalidate_blocks(fid);
        self.invalidate_forum(fid);
        self.invalidate_user(portrait, None);
        Ok(())
    }

    pub(super) async fn unblock_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.inner
            .unblock(bduss, stoken, fid, user_id, portrait)
            .await?;
        self.invalidate_blocks(fid);
        self.invalidate_forum(fid);
        self.invalidate_user(portrait, (user_id > 0).then_some(user_id));
        Ok(())
    }

    pub(super) async fn get_blocks_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BanListEntry>> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("blocks:{auth}:{fid}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_MOD_LIST_TTL,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_blocks(bduss, stoken, fid, page)
                        .await
                        .map(CachedValue::Blocks)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::Blocks(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn del_thread_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> Result<()> {
        self.inner.del_thread(bduss, stoken, fid, tid).await?;
        self.invalidate_thread(tid);
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn del_post_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.inner.del_post(bduss, stoken, fid, tid, pid).await?;
        self.invalidate_thread(tid);
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn recover_thread_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> Result<()> {
        self.inner.recover_thread(bduss, stoken, fid, tid).await?;
        self.invalidate_thread(tid);
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn recover_post_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.inner.recover_post(bduss, stoken, fid, tid, pid).await?;
        self.invalidate_thread(tid);
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn get_unblock_appeals_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<UnblockAppeal>> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("appeals:{auth}:{fid}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_MOD_LIST_TTL,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_unblock_appeals(bduss, stoken, fid, page)
                        .await
                        .map(CachedValue::Appeals)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::Appeals(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn handle_unblock_appeals_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        appeal_ids: &[i64],
        refuse: bool,
    ) -> Result<()> {
        self.inner
            .handle_unblock_appeals(bduss, stoken, fid, appeal_ids, refuse)
            .await?;
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn get_bawu_postlogs_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("bawu_logs:post:{auth}:{fid}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_BAWU_LOG_TTL,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_bawu_postlogs(bduss, stoken, fid, page)
                        .await
                        .map(CachedValue::BawuLogs)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::BawuLogs(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_bawu_userlogs_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("bawu_logs:user:{auth}:{fid}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_BAWU_LOG_TTL,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_bawu_userlogs(bduss, stoken, fid, page)
                        .await
                        .map(CachedValue::BawuLogs)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::BawuLogs(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn search_users_impl(&self, query: &str, bduss: &str) -> Result<Vec<UserSearchItem>> {
        let auth = auth_fingerprint(bduss, None);
        let key = format!("search_users:{auth}:{}", query.trim());
        let val = self
            .get_or_fetch(
                key,
                self.config.user_read_ttl,
                CacheTags::default(),
                || async {
                    self.inner
                        .search_users(query, bduss)
                        .await
                        .map(CachedValue::SearchUsers)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::SearchUsers(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn discover_portraits_by_nickname_impl(
        &self,
        nickname: &str,
        bduss: Option<&str>,
    ) -> Result<Vec<(String, String, bool)>> {
        self.discover_portraits_by_nickname_with_exact_hint(nickname, bduss, None)
            .await
    }

    pub(super) async fn discover_portraits_by_nickname_with_exact_hint_impl(
        &self,
        nickname: &str,
        bduss: Option<&str>,
        external_exact_hit: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<Vec<(String, String, bool)>> {
        let trimmed = nickname.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let key = format!("nick_discover:{}", trimmed.to_lowercase());
        let val = self
            .get_or_fetch(
                key,
                Duration::from_secs(300),
                CacheTags::default(),
                || async {
                    self.inner
                        .discover_portraits_by_nickname_with_exact_hint(
                            trimmed,
                            bduss,
                            external_exact_hit,
                        )
                        .await
                        .map(CachedValue::NickDiscover)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::NickDiscover(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_user_follow_forums_impl(
        &self,
        portrait: &str,
        user_id: i64,
        bduss: &str,
    ) -> Result<Vec<UserForumFootprint>> {
        let auth = auth_fingerprint(bduss, None);
        let norm = normalize_portrait(portrait);
        let key = format!("user_follows:{auth}:{norm}:{user_id}");
        let val = self
            .get_or_fetch(
                key,
                self.config.user_read_ttl,
                CacheTags {
                    forum_fid: None,
                    user_portrait: (!norm.is_empty()).then_some(norm),
                    user_id: (user_id > 0).then_some(user_id),
                },
                || async {
                    self.inner
                        .get_user_follow_forums(portrait, user_id, bduss)
                        .await
                        .map(CachedValue::UserFollows)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::UserFollows(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn probe_user_forum_level_impl(
        &self,
        fid: i64,
        fname: &str,
        portrait: &str,
        bduss: &str,
    ) -> Result<Option<UserForumFootprint>> {
        let auth = auth_fingerprint(bduss, None);
        let norm = normalize_portrait(portrait);
        let key = format!("user_forum_level:{auth}:{fid}:{fname}:{norm}");
        let val = self
            .get_or_fetch(
                key,
                self.config.user_read_ttl,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    user_portrait: (!norm.is_empty()).then_some(norm),
                    user_id: None,
                },
                || async {
                    self.inner
                        .probe_user_forum_level(fid, fname, portrait, bduss)
                        .await
                        .map(CachedValue::UserForumLevel)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::UserForumLevel(item) => Ok(item),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn search_user_posts_in_forum_impl(
        &self,
        fid: i64,
        fname: &str,
        user_name: &str,
        bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        self.inner
            .search_user_posts_in_forum(fid, fname, user_name, bduss)
            .await
    }

    pub(super) async fn sign_forum_impl(
        &self,
        fid: i64,
        fname: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<SignForumOutcome> {
        let out = self.inner.sign_forum(fid, fname, bduss, stoken).await?;
        self.invalidate_sign_list();
        Ok(out)
    }

    pub(super) async fn get_forum_list_for_sign_impl(&self, bduss: &str) -> Result<SignForumListSnapshot> {
        let auth = auth_fingerprint(bduss, None);
        let cst_day = beijing_cst_date_key();
        let key = format!("sign_forum_list:{auth}:{cst_day}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_USER_READ_TTL,
                CacheTags::default(),
                || async {
                    self.inner
                        .get_forum_list_for_sign(bduss)
                        .await
                        .map(CachedValue::SignForumList)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::SignForumList(snap) => Ok(snap),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn msign_forums_impl(
        &self,
        fids: &[i64],
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<Vec<tieba_prime_domain::sign::SignForumOutcome>> {
        let out = self.inner.msign_forums(fids, bduss, stoken).await?;
        self.invalidate_sign_list();
        Ok(out)
    }

    pub(super) async fn get_forum_meta_fallback_impl(
        &self,
        fname: &str,
        bduss: Option<&str>,
    ) -> Result<Option<(i64, i64, i64, Vec<ForumNavTab>)>> {
        let auth = bduss.map(|b| auth_fingerprint(b, None)).unwrap_or_default();
        let key = format!("forum_meta_fb:{auth}:{}", fname.trim().to_lowercase());
        let val = self
            .get_or_fetch(
                key,
                Duration::from_secs(1800),
                CacheTags::default(),
                || async {
                    self.inner
                        .get_forum_meta_fallback(fname, bduss)
                        .await
                        .map(CachedValue::ForumMetaFallback)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::ForumMetaFallback(meta) => Ok(meta),
            _ => unreachable!("cache value kind mismatch"),
        }
    }
}
