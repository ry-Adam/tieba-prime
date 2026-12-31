use super::*;

impl<G: TiebaGateway + ?Sized + 'static> CachedTiebaGateway<G> {
    pub(super) async fn search_posts_impl(
        &self,
        word: &str,
        fname: Option<&str>,
        only_thread: bool,
        page: u32,
        rn: u32,
        bduss: Option<&str>,
    ) -> Result<ForumSearchPage> {
        let auth = bduss.map(|b| auth_fingerprint(b, None)).unwrap_or_default();
        let key = format!(
            "search_posts:{auth}:{}:{}:{page}:{rn}:{}",
            fname.unwrap_or("").trim().to_lowercase(),
            word.trim(),
            if only_thread { 1 } else { 0 }
        );
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_SEARCH_THREADS_TTL,
                CacheTags::default(),
                || async {
                    self.inner
                        .search_posts(word, fname, only_thread, page, rn, bduss)
                        .await
                        .map(CachedValue::SearchPosts)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::SearchPosts(res) => Ok(res),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_personalized_feed_impl(
        &self,
        bduss: Option<&str>,
        load_type: u8,
        page: u32,
        rn: u32,
    ) -> Result<PersonalizedFeedPage> {
        let p = page.max(1);
        if p != 1 || load_type != 1 {
            return self
                .inner
                .get_personalized_feed(bduss, load_type, p, rn)
                .await;
        }
        let auth = bduss
            .filter(|s| !s.is_empty())
            .map(|b| auth_fingerprint(b, None))
            .unwrap_or_else(|| "guest".to_string());
        let key = format!("personalized_feed:{auth}:{rn}");
        let inner = Arc::clone(&self.inner);
        let bduss_owned = bduss.map(str::to_string);
        let val = self
            .get_or_fetch_swr(
                key,
                DEFAULT_PERSONALIZED_FEED_TTL,
                CacheTags::default(),
                move || async move {
                    inner
                        .get_personalized_feed(bduss_owned.as_deref(), load_type, p, rn)
                        .await
                        .map(CachedValue::PersonalizedFeed)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::PersonalizedFeed(res) => Ok(res),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_agree_messages_impl(&self, bduss: &str, page: u32) -> Result<TiebaAgreePage> {
        let auth = auth_fingerprint(bduss, None);
        let key = format!("agree_messages:{auth}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_MESSAGE_LIST_TTL,
                CacheTags::default(),
                || async {
                    self.inner
                        .get_agree_messages(bduss, page)
                        .await
                        .map(CachedValue::AgreeMessages)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::AgreeMessages(res) => Ok(res),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_official_bookmarks_impl(
        &self,
        bduss: &str,
        offset: u32,
        rn: u32,
    ) -> Result<OfficialBookmarkPage> {
        let auth = auth_fingerprint(bduss, None);
        let key = format!("official_bookmarks:{auth}:{offset}:{rn}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_USER_READ_TTL,
                CacheTags::default(),
                || async {
                    self.inner
                        .get_official_bookmarks(bduss, offset, rn)
                        .await
                        .map(CachedValue::OfficialBookmarks)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::OfficialBookmarks(res) => Ok(res),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn send_private_message_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        chat_uid: i64,
        content: &str,
    ) -> Result<SendPrivateMessageResponse> {
        let res = self
            .inner
            .send_private_message(bduss, stoken, chat_uid, content)
            .await?;
        if res.sent {
            self.invalidate_prefix("message_unread:");
            self.invalidate_prefix("agree_messages:");
        }
        Ok(res)
    }

    pub(super) async fn set_thread_good_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        fname: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.inner
            .set_thread_good(bduss, stoken, fid, fname, tid, cancel)
            .await?;
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn set_thread_top_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        fname: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.inner
            .set_thread_top(bduss, stoken, fid, fname, tid, cancel)
            .await?;
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn get_recycle_bin_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Page<RecycleBinItem>> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("recycle:{auth}:{fid}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_RECYCLE_BIN_TTL,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_recycle_bin(bduss, stoken, fid, page)
                        .await
                        .map(CachedValue::RecycleBin)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::RecycleBin(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_blacklist_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Page<ForumBlacklistEntry>> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("blacklist:{auth}:{fid}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_BLACKLIST_TTL,
                CacheTags {
                    forum_fid: (fid > 0).then_some(fid),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_blacklist(bduss, stoken, fid, page)
                        .await
                        .map(CachedValue::Blacklist)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::Blacklist(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn add_blacklist_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.inner
            .add_blacklist(bduss, stoken, fid, user_id, portrait)
            .await?;
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn remove_blacklist_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.inner
            .remove_blacklist(bduss, stoken, fid, user_id, portrait)
            .await?;
        self.invalidate_forum(fid);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn search_threads_impl(
        &self,
        query: &str,
        fid: Option<i64>,
        fname: Option<&str>,
        sort: ThreadSearchSort,
        page: u32,
        only_thread: bool,
        bduss: &str,
    ) -> Result<Page<ThreadSearchResultItem>> {
        let auth = auth_fingerprint(bduss, None);
        let sort_k = match sort {
            ThreadSearchSort::Relevance => "rel",
            ThreadSearchSort::TimeDesc => "time",
            ThreadSearchSort::ReplyDesc => "reply",
        };
        let key = format!(
            "search_threads:{auth}:{}:{}:{sort_k}:{page}:{}",
            fid.unwrap_or(0),
            query.trim(),
            if only_thread { 1 } else { 0 }
        );
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_SEARCH_THREADS_TTL,
                CacheTags {
                    forum_fid: fid.filter(|id| *id > 0),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .search_threads(query, fid, fname, sort, page, only_thread, bduss)
                        .await
                        .map(CachedValue::SearchThreads)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::SearchThreads(page_data) => Ok(page_data),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn unfollow_forum_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        fname: &str,
    ) -> Result<()> {
        self.inner.unfollow_forum(bduss, stoken, fid, fname).await?;
        self.record_follow_change(bduss, fid, false);
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn reply_thread_impl(
        &self,
        fid: i64,
        fname: &str,
        tid: i64,
        content: &str,
        bduss: &str,
        stoken: &str,
    ) -> Result<i64> {
        let pid = self
            .inner
            .reply_thread(fid, fname, tid, content, bduss, stoken)
            .await?;
        self.invalidate_thread(tid);
        self.invalidate_forum(fid);
        Ok(pid)
    }

    pub(super) async fn create_thread_impl(
        &self,
        fid: i64,
        fname: &str,
        title: &str,
        content: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<CreateThreadResult> {
        let result = self
            .inner
            .create_thread(fid, fname, title, content, bduss, stoken)
            .await?;
        self.invalidate_forum(fid);
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn agree_impl(
        &self,
        fid: i64,
        tid: i64,
        pid: Option<i64>,
        is_comment: bool,
        cancel: bool,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<AgreeResult> {
        let res = self
            .inner
            .agree(fid, tid, pid, is_comment, cancel, bduss, stoken)
            .await?;
        self.invalidate_thread(tid);
        Ok(res)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn reply_post_impl(
        &self,
        fid: i64,
        fname: &str,
        tid: i64,
        content: &str,
        quote_id: Option<i64>,
        floor_num: Option<u32>,
        reply_uid: Option<i64>,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<ReplyThreadResult> {
        let res = self
            .inner
            .reply_post(
                fid, fname, tid, content, quote_id, floor_num, reply_uid, bduss, stoken,
            )
            .await?;
        if !res.needs_captcha {
            self.invalidate_thread(tid);
            self.invalidate_forum(fid);
        }
        Ok(res)
    }

    pub(super) async fn set_forum_follow_impl(
        &self,
        fid: i64,
        fname: &str,
        follow: bool,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<ForumFollowResult> {
        let res = self
            .inner
            .set_forum_follow(fid, fname, follow, bduss, stoken)
            .await?;
        self.invalidate_forum(fid);
        self.record_follow_change(bduss, fid, res.followed);
        self.invalidate_prefix("user_follow:");
        Ok(res)
    }

    pub(super) async fn get_hot_topics_impl(&self, bduss: Option<&str>) -> Result<Vec<HotTopicItem>> {
        let auth = auth_fingerprint(bduss.unwrap_or_default(), None);
        let val = self
            .get_or_fetch(
                format!("hot_topics:{auth}"),
                DEFAULT_HOT_TOPICS_TTL,
                CacheTags::default(),
                || async {
                    self.inner
                        .get_hot_topics(bduss)
                        .await
                        .map(CachedValue::HotTopics)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::HotTopics(items) => Ok(items),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_hot_topic_detail_impl(
        &self,
        topic_name: &str,
        topic_id: Option<i64>,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<HotTopicDetail> {
        let auth = auth_fingerprint(bduss.unwrap_or_default(), None);
        let key = format!(
            "hot_topic_detail:{auth}:{}:{page}:{}",
            topic_id.unwrap_or(0),
            topic_name.trim()
        );
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_HOT_TOPICS_TTL,
                CacheTags::default(),
                || async {
                    self.inner
                        .get_hot_topic_detail(topic_name, topic_id, page, bduss)
                        .await
                        .map(|d| CachedValue::HotTopicDetail(Box::new(d)))
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::HotTopicDetail(detail) => Ok(*detail),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn search_forums_impl(
        &self,
        query: &str,
        bduss: Option<&str>,
    ) -> Result<Vec<ForumSearchItem>> {
        self.inner.search_forums(query, bduss).await
    }

    pub(super) async fn get_user_follows_impl(
        &self,
        user_id: i64,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        let auth = bduss
            .map(|b| auth_fingerprint(b, None))
            .unwrap_or_else(|| "guest".into());
        let key = format!("user_follows_list:{auth}:{user_id}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_MESSAGE_LIST_TTL,
                CacheTags {
                    user_id: (user_id > 0).then_some(user_id),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_user_follows(user_id, page, bduss)
                        .await
                        .map(CachedValue::UserSearchPage)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::UserSearchPage(res) => Ok(res),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_user_fans_impl(
        &self,
        user_id: i64,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        let auth = bduss
            .map(|b| auth_fingerprint(b, None))
            .unwrap_or_else(|| "guest".into());
        let key = format!("user_fans:{auth}:{user_id}:{page}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_MESSAGE_LIST_TTL,
                CacheTags {
                    user_id: (user_id > 0).then_some(user_id),
                    ..Default::default()
                },
                || async {
                    self.inner
                        .get_user_fans(user_id, page, bduss)
                        .await
                        .map(CachedValue::UserSearchPage)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::UserSearchPage(res) => Ok(res),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn follow_user_impl(
        &self,
        bduss: &str,
        target_portrait: &str,
        follow: bool,
    ) -> Result<()> {
        self.inner
            .follow_user(bduss, target_portrait, follow)
            .await?;
        let cleaned = parse::clean(target_portrait);
        self.invalidate_user(&cleaned, None);
        self.invalidate_prefix("user_follows_list:");
        self.invalidate_prefix("user_fans:");
        Ok(())
    }

    pub(super) async fn get_official_notices_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<OfficialNoticesPage> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("official_notices:{auth}");
        let val = self
            .get_or_fetch(
                key,
                DEFAULT_OFFICIAL_NOTICES_TTL,
                CacheTags::default(),
                || async {
                    self.inner
                        .get_official_notices(bduss, stoken)
                        .await
                        .map(CachedValue::OfficialNotices)
                },
                |_, _| {},
            )
            .await?;
        match val {
            CachedValue::OfficialNotices(res) => Ok(res),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn list_keyword_results_impl(
        &self,
        fid: i64,
        page: u32,
        rn: u32,
        item_type: i32,
        keywords: &[String],
        history: bool,
        time_days: Option<u32>,
        auth_bduss: &str,
        auth_stoken: Option<&str>,
    ) -> Result<KeywordIdentifyPage> {
        self.inner
            .list_keyword_results(
                fid,
                page,
                rn,
                item_type,
                keywords,
                history,
                time_days,
                auth_bduss,
                auth_stoken,
            )
            .await
    }

    pub(super) async fn get_keyword_auto_config_impl(
        &self,
        fid: i64,
        auth_bduss: &str,
        auth_stoken: Option<&str>,
    ) -> Result<KeywordAutoConfig> {
        self.inner
            .get_keyword_auto_config(fid, auth_bduss, auth_stoken)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn commit_keyword_results_impl(
        &self,
        fid: i64,
        deal_type: i32,
        call_from: i32,
        items: &[KeywordCommitItem],
        del_reason: Option<&str>,
        auth_bduss: &str,
        auth_stoken: Option<&str>,
    ) -> Result<()> {
        self.inner
            .commit_keyword_results(
                fid,
                deal_type,
                call_from,
                items,
                del_reason,
                auth_bduss,
                auth_stoken,
            )
            .await?;
        self.invalidate_forum(fid);
        Ok(())
    }

    pub(super) async fn search_user_posts_global_impl(
        &self,
        user_name: &str,
        nick_name: &str,
        portrait: &str,
        bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        let auth = auth_fingerprint(bduss, None);
        let norm_p = normalize_portrait(portrait);
        let key = format!(
            "user_posts_global:{auth}:{}:{}:{}",
            norm_p,
            user_name.trim().to_lowercase(),
            nick_name.trim().to_lowercase()
        );
        let val = self
            .get_or_fetch(
                key,
                Duration::from_secs(60),
                CacheTags::default(),
                || async {
                    self.inner
                        .search_user_posts_global(user_name, nick_name, portrait, bduss)
                        .await
                        .map(CachedValue::UserPosts)
                },
                |_, tags| {
                    if !norm_p.is_empty() {
                        tags.user_portrait = Some(norm_p.clone());
                    }
                },
            )
            .await?;
        match val {
            CachedValue::UserPosts(posts) => Ok(posts),
            _ => unreachable!("cache value kind mismatch"),
        }
    }

    pub(super) async fn get_user_panel_impl(
        &self,
        portrait: &str,
        bduss: &str,
    ) -> Result<Option<UserPanelInfo>> {
        self.inner.get_user_panel(portrait, bduss).await
    }

    pub(super) async fn lookup_user_name_by_tieba_uid_impl(
        &self,
        tieba_uid: i64,
        bduss: &str,
    ) -> Result<Option<String>> {
        self.inner
            .lookup_user_name_by_tieba_uid(tieba_uid, bduss)
            .await
    }

    pub(super) async fn check_user_posts_hidden_impl(&self, portrait_or_uid: &str, bduss: &str) -> Result<bool> {
        self.inner.check_user_posts_hidden(portrait_or_uid, bduss).await
    }

    pub(super) fn invalidate_thread_cache_impl(&self, tid: i64) {
        self.invalidate_thread(tid);
    }

    pub(super) fn seed_forum_name_cache_impl(&self, fid: i64, fname: &str) {
        self.inner.seed_forum_name_cache(fid, fname);
    }

    pub(super) fn clear_read_cache_impl(&self) {
        self.clear();
    }

    pub(super) fn invalidate_forum_cache_impl(&self, fid: i64) {
        self.invalidate_forum(fid);
    }

    pub(super) fn invalidate_user_cache_impl(&self, portrait: &str, user_id: Option<i64>) {
        self.invalidate_user(portrait, user_id);
    }
}
