//! 脱敏协议回放。导入时与网络客户端共用转换函数，写操作仅修改实例持有的状态。
use crate::{TestWriteGuard, UserTarget, dossier, gateway::*, parse, parse_user_target, wire as w};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tieba_prime_domain::*;
use tokio::sync::RwLock;

mod art;
mod browse;
mod moderation;
mod seed;
mod social_write;

use art::*;
use seed::*;

#[derive(Clone)]
pub struct FixtureTiebaClient {
    state: Arc<RwLock<State>>,
    guard: TestWriteGuard,
}


#[async_trait]
impl TiebaGateway for FixtureTiebaClient {
    async fn get_self_info(&self, bduss: &str, _arg2: Option<&str>) -> Result<SelfInfo> {
        self.get_self_info_impl(bduss, _arg2).await
    }

    async fn get_message_unread(&self, bduss: &str, _arg2: bool) -> Result<MessageUnreadSummary> {
        self.get_message_unread_impl(bduss, _arg2).await
    }

    async fn get_reply_me(&self, bduss: &str, p: u32, _arg3: bool) -> Result<TiebaMessagePage> {
        self.get_reply_me_impl(bduss, p, _arg3).await
    }

    async fn get_at_me(&self, bduss: &str, p: u32, _arg3: bool) -> Result<TiebaMessagePage> {
        self.get_at_me_impl(bduss, p, _arg3).await
    }

    async fn get_private_contacts(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        offset: u32,
    ) -> Result<PrivateMessageContactsResponse> {
        self.get_private_contacts_impl(_bduss, _stoken, offset).await
    }

    async fn get_private_messages(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        self_uid: i64,
        chat_uid: i64,
        cursor: i64,
    ) -> Result<PrivateMessageHistoryResponse> {
        self.get_private_messages_impl(_bduss, _stoken, self_uid, chat_uid, cursor).await
    }

    async fn mark_private_read(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _self_uid: i64,
        _chat_uid: i64,
    ) -> Result<()> {
        self.mark_private_read_impl(_bduss, _stoken, _self_uid, _chat_uid).await
    }

    async fn qr_login_start(&self) -> Result<QrLoginSession> {
        self.qr_login_start_impl().await
    }

    async fn qr_login_poll(&self, sign: &str) -> Result<QrLoginPoll> {
        self.qr_login_poll_impl(sign).await
    }

    async fn resolve_forum(&self, name: &str, _arg2: &str, _arg3: Option<&str>) -> Result<Forum> {
        self.resolve_forum_impl(name, _arg2, _arg3).await
    }

    async fn get_forum_detail(&self, fid: i64, _arg2: &str) -> Result<Forum> {
        self.get_forum_detail_impl(fid, _arg2).await
    }

    async fn get_follow_forums(&self, _arg1: &str) -> Result<Vec<Forum>> {
        self.get_follow_forums_impl(_arg1).await
    }

    async fn get_bawu_info(&self, fid: i64) -> Result<Vec<BawuMember>> {
        self.get_bawu_info_impl(fid).await
    }

    async fn get_threads(&self, fid: i64, name: &str, p: u32, sort: i32, _arg5: &str) -> Result<Page<ThreadSummary>> {
        self.get_threads_impl(fid, name, p, sort, _arg5).await
    }

    async fn get_threads_with_query(&self, fid: i64, name: &str, p: u32, sort: i32, query: &crate::gateway::ForumThreadsQuery, _arg6: &str) -> Result<crate::gateway::ForumFeedResult> {
        self.get_threads_with_query_impl(fid, name, p, sort, query, _arg6).await
    }

    async fn get_posts(&self, tid: i64, p: u32, lz: bool, _arg4: &str) -> Result<ThreadDetail> {
        self.get_posts_impl(tid, p, lz, _arg4).await
    }

    async fn get_posts_sorted(&self, tid: i64, p: u32, lz: bool, sort: PostSort, _arg5: &str) -> Result<ThreadDetail> {
        self.get_posts_sorted_impl(tid, p, lz, sort, _arg5).await
    }

    async fn get_comments(&self, tid: i64, pid: i64, p: u32, _arg4: &str) -> Result<Page<CommentItem>> {
        self.get_comments_impl(tid, pid, p, _arg4).await
    }

    async fn resolve_user(&self, q: &str, _arg2: &str) -> Result<UserCard> {
        self.resolve_user_impl(q, _arg2).await
    }

    async fn get_user_posts(&self, q: &str, p: u32, _arg3: &str) -> Result<Vec<ContentSnapshot>> {
        self.get_user_posts_impl(q, p, _arg3).await
    }

    async fn check_user_posts_hidden(&self, q: &str, _arg2: &str) -> Result<bool> {
        self.check_user_posts_hidden_impl(q, _arg2).await
    }

    async fn search_users(&self, query: &str, _arg2: &str) -> Result<Vec<UserSearchItem>> {
        self.search_users_impl(query, _arg2).await
    }

    async fn get_user_follow_forums(&self, portrait: &str, user_id: i64, _arg3: &str) -> Result<Vec<UserForumFootprint>> {
        self.get_user_follow_forums_impl(portrait, user_id, _arg3).await
    }

    async fn probe_user_forum_level(&self, fid: i64, fname: &str, portrait: &str, _arg4: &str) -> Result<Option<UserForumFootprint>> {
        self.probe_user_forum_level_impl(fid, fname, portrait, _arg4).await
    }

    async fn search_user_posts_in_forum(&self, fid: i64, fname: &str, user_name: &str, _arg4: &str) -> Result<Vec<ContentSnapshot>> {
        self.search_user_posts_in_forum_impl(fid, fname, user_name, _arg4).await
    }

    async fn block(&self, _arg1: &str, fid: i64, _arg3: &str, portrait: &str, day: u32, reason: &str, mode: LoopBanFlagMode) -> Result<()> {
        self.block_impl(_arg1, fid, _arg3, portrait, day, reason, mode).await
    }

    async fn unblock(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, id: i64, portrait: &str) -> Result<()> {
        self.unblock_impl(_arg1, _arg2, fid, id, portrait).await
    }

    async fn get_blocks(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, p: u32) -> Result<Vec<BanListEntry>> {
        self.get_blocks_impl(_arg1, _arg2, fid, p).await
    }

    async fn del_thread(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, tid: i64) -> Result<()> {
        self.del_thread_impl(_arg1, _arg2, fid, tid).await
    }

    async fn del_post(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, tid: i64, pid: i64) -> Result<()> {
        self.del_post_impl(_arg1, _arg2, fid, tid, pid).await
    }

    async fn recover_thread(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, tid: i64) -> Result<()> {
        self.recover_thread_impl(_arg1, _arg2, fid, tid).await
    }

    async fn recover_post(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, tid: i64, pid: i64) -> Result<()> {
        self.recover_post_impl(_arg1, _arg2, fid, tid, pid).await
    }

    async fn get_unblock_appeals(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, p: u32) -> Result<Vec<UnblockAppeal>> {
        self.get_unblock_appeals_impl(_arg1, _arg2, fid, p).await
    }

    async fn handle_unblock_appeals(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, ids: &[i64], refuse: bool) -> Result<()> {
        self.handle_unblock_appeals_impl(_arg1, _arg2, fid, ids, refuse).await
    }

    async fn get_bawu_postlogs(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, p: u32) -> Result<Vec<BawuLogItem>> {
        self.get_bawu_postlogs_impl(_arg1, _arg2, fid, p).await
    }

    async fn get_bawu_userlogs(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, p: u32) -> Result<Vec<BawuLogItem>> {
        self.get_bawu_userlogs_impl(_arg1, _arg2, fid, p).await
    }

    async fn sign_forum(&self, fid: i64, _fname: &str, b: &str, _arg4: Option<&str>) -> Result<SignForumOutcome> {
        self.sign_forum_impl(fid, _fname, b, _arg4).await
    }

    async fn set_thread_good(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, _arg4: &str, tid: i64, cancel: bool) -> Result<()> {
        self.set_thread_good_impl(_arg1, _arg2, fid, _arg4, tid, cancel).await
    }

    async fn set_thread_top(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, _arg4: &str, tid: i64, cancel: bool) -> Result<()> {
        self.set_thread_top_impl(_arg1, _arg2, fid, _arg4, tid, cancel).await
    }

    async fn get_recycle_bin(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, p: u32) -> Result<Page<RecycleBinItem>> {
        self.get_recycle_bin_impl(_arg1, _arg2, fid, p).await
    }

    async fn get_blacklist(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, p: u32) -> Result<Page<ForumBlacklistEntry>> {
        self.get_blacklist_impl(_arg1, _arg2, fid, p).await
    }

    async fn add_blacklist(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, user_id: i64, portrait: &str) -> Result<()> {
        self.add_blacklist_impl(_arg1, _arg2, fid, user_id, portrait).await
    }

    async fn remove_blacklist(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, user_id: i64, portrait: &str) -> Result<()> {
        self.remove_blacklist_impl(_arg1, _arg2, fid, user_id, portrait).await
    }

    async fn search_threads(&self, query: &str, fid: Option<i64>, _fname: Option<&str>, sort: ThreadSearchSort, p: u32, only_thread: bool, _arg7: &str) -> Result<Page<ThreadSearchResultItem>> {
        self.search_threads_impl(query, fid, _fname, sort, p, only_thread, _arg7).await
    }

    async fn unfollow_forum(&self, _arg1: &str, _arg2: Option<&str>, fid: i64, _arg4: &str) -> Result<()> {
        self.unfollow_forum_impl(_arg1, _arg2, fid, _arg4).await
    }

    async fn reply_thread(
        &self,
        fid: i64,
        _fname: &str,
        tid: i64,
        content: &str,
        bduss: &str,
        _stoken: &str,
    ) -> Result<i64> {
        self.reply_thread_impl(fid, _fname, tid, content, bduss, _stoken).await
    }

    async fn create_thread(
        &self,
        fid: i64,
        fname: &str,
        title: &str,
        content: &str,
        bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<CreateThreadResult> {
        self.create_thread_impl(fid, fname, title, content, bduss, _stoken).await
    }

    async fn agree(
        &self,
        fid: i64,
        tid: i64,
        pid: Option<i64>,
        _is_comment: bool,
        cancel: bool,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<AgreeResult> {
        self.agree_impl(fid, tid, pid, _is_comment, cancel, _bduss, _stoken).await
    }

    async fn reply_post(
        &self,
        fid: i64,
        _fname: &str,
        tid: i64,
        content: &str,
        quote_id: Option<i64>,
        floor_num: Option<u32>,
        _reply_uid: Option<i64>,
        bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<ReplyThreadResult> {
        self.reply_post_impl(fid, _fname, tid, content, quote_id, floor_num, _reply_uid, bduss, _stoken).await
    }

    async fn set_forum_follow(
        &self,
        fid: i64,
        fname: &str,
        follow: bool,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<ForumFollowResult> {
        self.set_forum_follow_impl(fid, fname, follow, _bduss, _stoken).await
    }

    async fn get_hot_topics(&self, _bduss: Option<&str>) -> Result<Vec<HotTopicItem>> {
        self.get_hot_topics_impl(_bduss).await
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
        _bduss: Option<&str>,
    ) -> Result<Vec<ForumSearchItem>> {
        self.search_forums_impl(query, _bduss).await
    }

    async fn search_user_posts_global(
        &self,
        user_name: &str,
        nick_name: &str,
        portrait: &str,
        _bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        self.search_user_posts_global_impl(user_name, nick_name, portrait, _bduss).await
    }

    async fn get_forum_list_for_sign(&self, bduss: &str) -> Result<SignForumListSnapshot> {
        self.get_forum_list_for_sign_impl(bduss).await
    }

    async fn msign_forums(
        &self,
        fids: &[i64],
        bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<Vec<tieba_prime_domain::sign::SignForumOutcome>> {
        self.msign_forums_impl(fids, bduss, _stoken).await
    }

    async fn get_forum_meta_fallback(
        &self,
        fname: &str,
        _bduss: Option<&str>,
    ) -> Result<Option<(i64, i64, i64, Vec<ForumNavTab>)>> {
        self.get_forum_meta_fallback_impl(fname, _bduss).await
    }

    async fn search_posts(
        &self,
        word: &str,
        fname: Option<&str>,
        only_thread: bool,
        page: u32,
        rn: u32,
        _bduss: Option<&str>,
    ) -> Result<ForumSearchPage> {
        self.search_posts_impl(word, fname, only_thread, page, rn, _bduss).await
    }

    async fn get_personalized_feed(
        &self,
        _bduss: Option<&str>,
        load_type: u8,
        page: u32,
        rn: u32,
    ) -> Result<PersonalizedFeedPage> {
        self.get_personalized_feed_impl(_bduss, load_type, page, rn).await
    }

    async fn get_agree_messages(&self, _bduss: &str, page: u32) -> Result<TiebaAgreePage> {
        self.get_agree_messages_impl(_bduss, page).await
    }

    async fn get_official_bookmarks(
        &self,
        _bduss: &str,
        offset: u32,
        rn: u32,
    ) -> Result<OfficialBookmarkPage> {
        self.get_official_bookmarks_impl(_bduss, offset, rn).await
    }

    async fn send_private_message(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        chat_uid: i64,
        content: &str,
    ) -> Result<SendPrivateMessageResponse> {
        self.send_private_message_impl(_bduss, _stoken, chat_uid, content).await
    }

    async fn get_user_follows(
        &self,
        user_id: i64,
        page: u32,
        _bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        self.get_user_follows_impl(user_id, page, _bduss).await
    }

    async fn get_user_fans(
        &self,
        user_id: i64,
        page: u32,
        _bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        self.get_user_fans_impl(user_id, page, _bduss).await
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
        _stoken: Option<&str>,
    ) -> Result<OfficialNoticesPage> {
        self.get_official_notices_impl(bduss, _stoken).await
    }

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
        _auth_stoken: Option<&str>,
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
            _auth_stoken,
        )
        .await
    }

    async fn get_keyword_auto_config(
        &self,
        fid: i64,
        auth_bduss: &str,
        _auth_stoken: Option<&str>,
    ) -> Result<KeywordAutoConfig> {
        self.get_keyword_auto_config_impl(fid, auth_bduss, _auth_stoken).await
    }

    async fn commit_keyword_results(
        &self,
        fid: i64,
        deal_type: i32,
        _call_from: i32,
        items: &[KeywordCommitItem],
        _del_reason: Option<&str>,
        auth_bduss: &str,
        _auth_stoken: Option<&str>,
    ) -> Result<()> {
        self.commit_keyword_results_impl(fid, deal_type, _call_from, items, _del_reason, auth_bduss, _auth_stoken).await
    }
}

#[cfg(test)]
mod tests;
