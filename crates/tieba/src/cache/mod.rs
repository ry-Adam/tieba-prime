//! 贴吧读接口 TTL + 请求合并缓存与账号风控冷却退避器。
use crate::{gateway::*, parse};
use async_trait::async_trait;
use sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tieba_prime_domain::*;
use tokio::sync::watch;

mod breaker;
mod gateway_ops;
mod gateway_reads;
mod store;

pub use breaker::{AccountRiskBreaker, PersistedBreakerEntry};
pub use store::{
    DEFAULT_BAWU_LOG_TTL, DEFAULT_BLACKLIST_TTL, DEFAULT_COMMENTS_TTL, DEFAULT_FORUM_META_TTL,
    DEFAULT_HOT_TOPICS_TTL, DEFAULT_MAX_CACHE_ENTRIES, DEFAULT_MESSAGE_LIST_TTL,
    DEFAULT_MESSAGE_UNREAD_TTL, DEFAULT_MOD_LIST_TTL, DEFAULT_OFFICIAL_NOTICES_TTL,
    DEFAULT_PERSONALIZED_FEED_TTL, DEFAULT_POSTS_TTL, DEFAULT_RECYCLE_BIN_TTL,
    DEFAULT_SEARCH_THREADS_TTL, DEFAULT_THREADS_TTL, DEFAULT_USER_READ_TTL,
    MESSAGE_BACKOFF_STEPS, MIN_FORCED_REFRESH_INTERVAL, ReadCacheConfig, ReadCacheStats,
};
use store::*;

/// 北京时间（UTC+8）自然日键（`YYYY-MM-DD`），用于隔离贴吧每日零点重置的签到状态缓存。
pub(super) fn beijing_cst_date_key_for(ts: chrono::DateTime<chrono::Utc>) -> String {
    (ts + chrono::Duration::hours(8))
        .format("%Y-%m-%d")
        .to_string()
}

pub(super) fn beijing_cst_date_key() -> String {
    beijing_cst_date_key_for(chrono::Utc::now())
}

/// 写操作透传至底层网关并在成功后主动失效受影响的贴吧与用户缓存条目。
pub struct CachedTiebaGateway<G: TiebaGateway + ?Sized = dyn TiebaGateway> {
    inner: Arc<G>,
    config: ReadCacheConfig,
    state: Arc<Mutex<CacheState>>,
    next_flight_id: Arc<AtomicU64>,
    /// 每次写操作使内容失效时递增，供上层热读缓存判断自身结果是否过期
    content_version: AtomicU64,
    /// 消息接口独立退避：按账号隔离，首次命中安全限制即暂停
    message_breaker: AccountRiskBreaker,
}


#[async_trait]
#[allow(clippy::too_many_arguments)]
impl<G: TiebaGateway + ?Sized + 'static> TiebaGateway for CachedTiebaGateway<G> {
    async fn get_self_info(&self, bduss: &str, stoken: Option<&str>) -> Result<SelfInfo> {
        self.get_self_info_impl(bduss, stoken).await
    }

    async fn qr_login_start(&self) -> Result<QrLoginSession> {
        self.qr_login_start_impl().await
    }

    async fn qr_login_poll(&self, sign: &str) -> Result<QrLoginPoll> {
        self.qr_login_poll_impl(sign).await
    }

    async fn resolve_forum(&self, fname: &str, bduss: &str, stoken: Option<&str>) -> Result<Forum> {
        self.resolve_forum_impl(fname, bduss, stoken).await
    }

    async fn get_forum_detail(&self, fid: i64, bduss: &str) -> Result<Forum> {
        self.get_forum_detail_impl(fid, bduss).await
    }

    async fn resolve_forum_checked(
        &self,
        fname: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<(Forum, ModeratorCheck)> {
        self.resolve_forum_checked_impl(fname, bduss, stoken).await
    }

    async fn get_message_unread(
        &self,
        bduss: &str,
        force_refresh: bool,
    ) -> Result<MessageUnreadSummary> {
        self.get_message_unread_impl(bduss, force_refresh).await
    }

    async fn get_reply_me(
        &self,
        bduss: &str,
        page: u32,
        force_refresh: bool,
    ) -> Result<TiebaMessagePage> {
        self.get_reply_me_impl(bduss, page, force_refresh).await
    }

    async fn get_at_me(
        &self,
        bduss: &str,
        page: u32,
        force_refresh: bool,
    ) -> Result<TiebaMessagePage> {
        self.get_at_me_impl(bduss, page, force_refresh).await
    }

    async fn get_private_contacts(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        offset: u32,
    ) -> Result<PrivateMessageContactsResponse> {
        self.get_private_contacts_impl(bduss, stoken, offset).await
    }

    async fn get_private_messages(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        self_uid: i64,
        chat_uid: i64,
        cursor: i64,
    ) -> Result<PrivateMessageHistoryResponse> {
        self.get_private_messages_impl(bduss, stoken, self_uid, chat_uid, cursor).await
    }

    async fn mark_private_read(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        self_uid: i64,
        chat_uid: i64,
    ) -> Result<()> {
        self.mark_private_read_impl(bduss, stoken, self_uid, chat_uid).await
    }

    async fn get_follow_forums(&self, bduss: &str) -> Result<Vec<Forum>> {
        self.get_follow_forums_impl(bduss).await
    }

    async fn get_bawu_info(&self, fid: i64) -> Result<Vec<BawuMember>> {
        self.get_bawu_info_impl(fid).await
    }

    async fn get_threads_with_query(
        &self,
        fid: i64,
        fname: &str,
        page: u32,
        sort: i32,
        query: &crate::gateway::ForumThreadsQuery,
        bduss: &str,
    ) -> Result<crate::gateway::ForumFeedResult> {
        self.get_threads_with_query_impl(fid, fname, page, sort, query, bduss).await
    }

    async fn get_threads(
        &self,
        fid: i64,
        fname: &str,
        page: u32,
        sort: i32,
        bduss: &str,
    ) -> Result<Page<ThreadSummary>> {
        self.get_threads_impl(fid, fname, page, sort, bduss).await
    }

    async fn get_posts(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
        bduss: &str,
    ) -> Result<ThreadDetail> {
        self.get_posts_impl(tid, page, lz_only, bduss).await
    }

    async fn get_posts_sorted(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
        sort: PostSort,
        bduss: &str,
    ) -> Result<ThreadDetail> {
        self.get_posts_sorted_impl(tid, page, lz_only, sort, bduss).await
    }

    async fn get_comments(
        &self,
        tid: i64,
        pid: i64,
        page: u32,
        bduss: &str,
    ) -> Result<Page<CommentItem>> {
        self.get_comments_impl(tid, pid, page, bduss).await
    }

    async fn resolve_user(&self, query: &str, bduss: &str) -> Result<UserCard> {
        self.resolve_user_impl(query, bduss).await
    }

    async fn get_user_posts(
        &self,
        portrait_or_uid: &str,
        page: u32,
        bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        self.get_user_posts_impl(portrait_or_uid, page, bduss).await
    }

    async fn block(
        &self,
        bduss: &str,
        fid: i64,
        fname: &str,
        portrait: &str,
        day: u32,
        reason: &str,
        flag_mode: LoopBanFlagMode,
    ) -> Result<()> {
        self.block_impl(bduss, fid, fname, portrait, day, reason, flag_mode).await
    }

    async fn unblock(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.unblock_impl(bduss, stoken, fid, user_id, portrait).await
    }

    async fn get_blocks(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BanListEntry>> {
        self.get_blocks_impl(bduss, stoken, fid, page).await
    }

    async fn search_blocks(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        word: &str,
        page: u32,
    ) -> Result<Vec<BanListEntry>> {
        self.inner.search_blocks(bduss, stoken, fid, word, page).await
    }

    async fn del_thread(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> Result<()> {
        self.del_thread_impl(bduss, stoken, fid, tid).await
    }

    async fn del_post(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.del_post_impl(bduss, stoken, fid, tid, pid).await
    }

    async fn recover_thread(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> Result<()> {
        self.recover_thread_impl(bduss, stoken, fid, tid).await
    }

    async fn recover_post(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.recover_post_impl(bduss, stoken, fid, tid, pid).await
    }

    async fn get_unblock_appeals(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<UnblockAppeal>> {
        self.get_unblock_appeals_impl(bduss, stoken, fid, page).await
    }

    async fn handle_unblock_appeals(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        appeal_ids: &[i64],
        refuse: bool,
    ) -> Result<()> {
        self.handle_unblock_appeals_impl(bduss, stoken, fid, appeal_ids, refuse).await
    }

    async fn get_bawu_postlogs(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.get_bawu_postlogs_impl(bduss, stoken, fid, page).await
    }

    async fn get_bawu_userlogs(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.get_bawu_userlogs_impl(bduss, stoken, fid, page).await
    }

    async fn search_users(&self, query: &str, bduss: &str) -> Result<Vec<UserSearchItem>> {
        self.search_users_impl(query, bduss).await
    }

    async fn discover_portraits_by_nickname(
        &self,
        nickname: &str,
        bduss: Option<&str>,
    ) -> Result<Vec<(String, String, bool)>> {
        self.discover_portraits_by_nickname_impl(nickname, bduss).await
    }

    async fn discover_portraits_by_nickname_with_exact_hint(
        &self,
        nickname: &str,
        bduss: Option<&str>,
        external_exact_hit: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<Vec<(String, String, bool)>> {
        self.discover_portraits_by_nickname_with_exact_hint_impl(nickname, bduss, external_exact_hit).await
    }

    async fn get_user_follow_forums(
        &self,
        portrait: &str,
        user_id: i64,
        bduss: &str,
    ) -> Result<Vec<UserForumFootprint>> {
        self.get_user_follow_forums_impl(portrait, user_id, bduss).await
    }

    async fn probe_user_forum_level(
        &self,
        fid: i64,
        fname: &str,
        portrait: &str,
        bduss: &str,
    ) -> Result<Option<UserForumFootprint>> {
        self.probe_user_forum_level_impl(fid, fname, portrait, bduss).await
    }

    async fn search_user_posts_in_forum(
        &self,
        fid: i64,
        fname: &str,
        user_name: &str,
        bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        self.search_user_posts_in_forum_impl(fid, fname, user_name, bduss).await
    }

    async fn sign_forum(
        &self,
        fid: i64,
        fname: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<SignForumOutcome> {
        self.sign_forum_impl(fid, fname, bduss, stoken).await
    }

    async fn get_forum_list_for_sign(&self, bduss: &str) -> Result<SignForumListSnapshot> {
        self.get_forum_list_for_sign_impl(bduss).await
    }

    async fn msign_forums(
        &self,
        fids: &[i64],
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<Vec<tieba_prime_domain::sign::SignForumOutcome>> {
        self.msign_forums_impl(fids, bduss, stoken).await
    }

    async fn get_forum_meta_fallback(
        &self,
        fname: &str,
        bduss: Option<&str>,
    ) -> Result<Option<(i64, i64, i64, Vec<ForumNavTab>)>> {
        self.get_forum_meta_fallback_impl(fname, bduss).await
    }

    async fn search_posts(
        &self,
        word: &str,
        fname: Option<&str>,
        only_thread: bool,
        page: u32,
        rn: u32,
        bduss: Option<&str>,
    ) -> Result<ForumSearchPage> {
        self.search_posts_impl(word, fname, only_thread, page, rn, bduss).await
    }

    async fn get_personalized_feed(
        &self,
        bduss: Option<&str>,
        load_type: u8,
        page: u32,
        rn: u32,
    ) -> Result<PersonalizedFeedPage> {
        self.get_personalized_feed_impl(bduss, load_type, page, rn).await
    }

    async fn get_agree_messages(&self, bduss: &str, page: u32) -> Result<TiebaAgreePage> {
        self.get_agree_messages_impl(bduss, page).await
    }

    async fn get_official_bookmarks(
        &self,
        bduss: &str,
        offset: u32,
        rn: u32,
    ) -> Result<OfficialBookmarkPage> {
        self.get_official_bookmarks_impl(bduss, offset, rn).await
    }

    async fn send_private_message(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        chat_uid: i64,
        content: &str,
    ) -> Result<SendPrivateMessageResponse> {
        self.send_private_message_impl(bduss, stoken, chat_uid, content).await
    }

    async fn set_thread_good(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        fname: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.set_thread_good_impl(bduss, stoken, fid, fname, tid, cancel).await
    }

    async fn set_thread_top(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        fname: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.set_thread_top_impl(bduss, stoken, fid, fname, tid, cancel).await
    }

    async fn get_recycle_bin(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Page<RecycleBinItem>> {
        self.get_recycle_bin_impl(bduss, stoken, fid, page).await
    }

    async fn get_blacklist(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Page<ForumBlacklistEntry>> {
        self.get_blacklist_impl(bduss, stoken, fid, page).await
    }

    async fn add_blacklist(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.add_blacklist_impl(bduss, stoken, fid, user_id, portrait).await
    }

    async fn remove_blacklist(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.remove_blacklist_impl(bduss, stoken, fid, user_id, portrait).await
    }

    async fn search_threads(
        &self,
        query: &str,
        fid: Option<i64>,
        fname: Option<&str>,
        sort: ThreadSearchSort,
        page: u32,
        only_thread: bool,
        bduss: &str,
    ) -> Result<Page<ThreadSearchResultItem>> {
        self.search_threads_impl(query, fid, fname, sort, page, only_thread, bduss).await
    }

    async fn unfollow_forum(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        fname: &str,
    ) -> Result<()> {
        self.unfollow_forum_impl(bduss, stoken, fid, fname).await
    }

    async fn reply_thread(
        &self,
        fid: i64,
        fname: &str,
        tid: i64,
        content: &str,
        bduss: &str,
        stoken: &str,
    ) -> Result<i64> {
        self.reply_thread_impl(fid, fname, tid, content, bduss, stoken).await
    }

    async fn create_thread(
        &self,
        fid: i64,
        fname: &str,
        title: &str,
        content: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<CreateThreadResult> {
        self.create_thread_impl(fid, fname, title, content, bduss, stoken).await
    }

    async fn agree(
        &self,
        fid: i64,
        tid: i64,
        pid: Option<i64>,
        is_comment: bool,
        cancel: bool,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<AgreeResult> {
        self.agree_impl(fid, tid, pid, is_comment, cancel, bduss, stoken).await
    }

    async fn reply_post(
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
        self.reply_post_impl(fid, fname, tid, content, quote_id, floor_num, reply_uid, bduss, stoken).await
    }

    async fn set_forum_follow(
        &self,
        fid: i64,
        fname: &str,
        follow: bool,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<ForumFollowResult> {
        self.set_forum_follow_impl(fid, fname, follow, bduss, stoken).await
    }

    async fn get_hot_topics(&self, bduss: Option<&str>) -> Result<Vec<HotTopicItem>> {
        self.get_hot_topics_impl(bduss).await
    }

    async fn get_hot_topic_detail(
        &self,
        topic_name: &str,
        topic_id: Option<i64>,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<HotTopicDetail> {
        self.get_hot_topic_detail_impl(topic_name, topic_id, page, bduss).await
    }

    async fn search_forums(
        &self,
        query: &str,
        bduss: Option<&str>,
    ) -> Result<Vec<ForumSearchItem>> {
        self.search_forums_impl(query, bduss).await
    }

    async fn get_user_follows(
        &self,
        user_id: i64,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        self.get_user_follows_impl(user_id, page, bduss).await
    }

    async fn get_user_fans(
        &self,
        user_id: i64,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        self.get_user_fans_impl(user_id, page, bduss).await
    }

    async fn follow_user(
        &self,
        bduss: &str,
        target_portrait: &str,
        follow: bool,
    ) -> Result<()> {
        self.follow_user_impl(bduss, target_portrait, follow).await
    }

    async fn get_official_notices(
        &self,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<OfficialNoticesPage> {
        self.get_official_notices_impl(bduss, stoken).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn list_keyword_results(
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
        self.list_keyword_results_impl(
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

    async fn get_keyword_auto_config(
        &self,
        fid: i64,
        auth_bduss: &str,
        auth_stoken: Option<&str>,
    ) -> Result<KeywordAutoConfig> {
        self.get_keyword_auto_config_impl(fid, auth_bduss, auth_stoken).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn commit_keyword_results(
        &self,
        fid: i64,
        deal_type: i32,
        call_from: i32,
        items: &[KeywordCommitItem],
        del_reason: Option<&str>,
        auth_bduss: &str,
        auth_stoken: Option<&str>,
    ) -> Result<()> {
        self.commit_keyword_results_impl(fid, deal_type, call_from, items, del_reason, auth_bduss, auth_stoken).await
    }

    async fn search_user_posts_global(
        &self,
        user_name: &str,
        nick_name: &str,
        portrait: &str,
        bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        self.search_user_posts_global_impl(user_name, nick_name, portrait, bduss).await
    }

    async fn get_user_panel(
        &self,
        portrait: &str,
        bduss: &str,
    ) -> Result<Option<UserPanelInfo>> {
        self.get_user_panel_impl(portrait, bduss).await
    }

    async fn lookup_user_portrait(
        &self,
        user_id: i64,
        user_name: &str,
        bduss: &str,
    ) -> Result<Option<String>> {
        self.inner
            .lookup_user_portrait(user_id, user_name, bduss)
            .await
    }

    async fn lookup_user_name_by_tieba_uid(
        &self,
        tieba_uid: i64,
        bduss: &str,
    ) -> Result<Option<String>> {
        self.lookup_user_name_by_tieba_uid_impl(tieba_uid, bduss).await
    }

    async fn check_user_posts_hidden(&self, portrait_or_uid: &str, bduss: &str) -> Result<bool> {
        self.check_user_posts_hidden_impl(portrait_or_uid, bduss).await
    }

    fn invalidate_thread_cache(&self, tid: i64) {
        self.invalidate_thread_cache_impl(tid)
    }

    fn seed_forum_name_cache(&self, fid: i64, fname: &str) {
        self.seed_forum_name_cache_impl(fid, fname)
    }

    fn clear_read_cache(&self) {
        self.clear_read_cache_impl()
    }

    fn invalidate_forum_cache(&self, fid: i64) {
        self.invalidate_forum_cache_impl(fid)
    }

    fn invalidate_user_cache(&self, portrait: &str, user_id: Option<i64>) {
        self.invalidate_user_cache_impl(portrait, user_id)
    }
}

#[cfg(test)]
mod tests;
