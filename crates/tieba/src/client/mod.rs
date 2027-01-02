use crate::{
    TestWriteGuard, UserTarget, dossier,
    gateway::*,
    html,
    parse::{self, num, string},
    parse_user_target, qr,
    sign::{Form, sign_app, sign_web},
    wire as w,
};
use async_trait::async_trait;
use chrono::Utc;
use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};
use md5::{Digest, Md5};
use sha2::Sha256;
use prost::Message;
use reqwest::{
    Client, RequestBuilder, Response,
    header::{COOKIE, HeaderValue},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU32,
    sync::Arc,
    time::{Duration, Instant},
};
use tieba_prime_domain::*;
use tokio::sync::Mutex;

macro_rules! form {
    ($($k:expr => $v:expr),* $(,)?) => { vec![$(($k.to_string(), $v.to_string())),*] };
}

mod auth;
mod browse_forum;
mod browse_user;
mod helpers;
mod keywords;
mod moderation;
mod search_hot;
mod sign;
mod social;
mod transport;
mod write;

pub use helpers::{MAX_PRIVATE_MESSAGE_CHARS, decode_web_text};
pub(super) use helpers::{bytes, bytes_limited, http, send};
use auth::*;
use helpers::*;
use moderation::*;
use social::*;

pub struct RealTiebaClient {
    http: Client,
    guard: TestWriteGuard,
    reads_interactive: DefaultDirectRateLimiter,
    reads_background: DefaultDirectRateLimiter,
    reads_total: DefaultDirectRateLimiter,
    login: DefaultDirectRateLimiter,
    bans: DefaultDirectRateLimiter,
    edits: DefaultDirectRateLimiter,
    // 独立轻量互动限流桶（点赞 / 取消点赞 / 签到 / 关注 / 私信），避免被删帖封禁限流拖慢。
    interactions: DefaultDirectRateLimiter,
    // 独立回帖/发帖限流桶，保障人类连续回复流畅同时防脚本洪泛。
    replies: DefaultDirectRateLimiter,
    appeals: DefaultDirectRateLimiter,
    tokens: Mutex<HashMap<String, (Instant, String)>>,
    // 按 BDUSS 摘要缓存 tieba.baidu.com 专属 STOKEN（30 分钟 TTL，上限 512 条）。
    stoken_cache: Arc<std::sync::Mutex<HashMap<String, (String, Instant)>>>,
    // 后台 STOKEN 预热去重集合（singleflight），避免并发重复握手。
    stoken_inflight: Arc<std::sync::Mutex<HashSet<String>>>,
    // 缓存账号的服务端映射，让回滚与解封校验减少重复查询。
    verified: Mutex<HashMap<String, i64>>,
    // 有界本地 fid -> fname 缓存（4096 项 / 1 小时 TTL），消除重复 getforumdetail 往返。
    forum_names: std::sync::Mutex<HashMap<i64, (String, Instant)>>,
    // 有界本地 fid -> 完整贴吧元信息缓存（2048 项 / 15 分钟 TTL，不完整结果 60 秒 TTL）。
    forum_details: std::sync::Mutex<HashMap<i64, (Forum, Instant)>>,
    // 有界本地 fid -> 吧务名单缓存（512 项 / 5 分钟 TTL），供申诉操作人乱码还原复用。
    bawu_members_cache: std::sync::Mutex<HashMap<i64, (Vec<BawuMember>, Instant)>>,
    // 主题帖 tid -> 主楼 first_post_id 轻量缓存（上限 4096 条），消除点赞前的额外详情查询。
    first_post_cache: std::sync::Mutex<HashMap<i64, i64>>,
    // 主题帖点赞通道偏好记忆（30 分钟 TTL），命中后 1 RTT 直达。
    agree_thread_strategy: std::sync::Mutex<Option<(AgreeThreadStrategy, Instant)>>,
    // 公开用户面板 `home/get/panel?id=` 短时缓存（5 分钟 TTL，上限 2048 条），用于还原隐藏用户名。
    panel_cache: std::sync::Mutex<HashMap<String, (Option<UserPanelInfo>, Instant)>>,
    // 用户主页隐藏状态缓存（60 秒 TTL，上限 2048 条），由 `/c/u/feed/userpost` JSON `hide_post` 字段填充。
    hidden_posts_cache: std::sync::Mutex<HashMap<String, (bool, Instant)>>,
    // 按账号记录 App 回帖通道短期冷却（5 分钟 TTL），冷却期内直走网页快速通道。
    reply_app_cooldown: std::sync::Mutex<HashMap<String, Instant>>,
    // 按账号记录原生 IM 传输故障短期冷却（3 分钟 TTL），冷却期内跳过故障长连接直走网页通道。
    im_transport_cooldown: std::sync::Mutex<HashMap<String, Instant>>,
    // 真号测试仅允许同一执行账号恢复已确认删除成功的内容。
    deleted: Mutex<DeleteLedger>,
    qr: qr::Sessions,
}

#[async_trait]
impl TiebaGateway for RealTiebaClient {
    async fn get_self_info(&self, b: &str, s: Option<&str>) -> Result<SelfInfo> {
        self.get_self_info_impl(b, s).await
    }

    async fn qr_login_start(&self) -> Result<QrLoginSession> {
        self.qr_login_start_impl().await
    }

    async fn qr_login_poll(&self, sign: &str) -> Result<QrLoginPoll> {
        self.qr_login_poll_impl(sign).await
    }

    async fn resolve_forum(&self, name: &str, b: &str, s: Option<&str>) -> Result<Forum> {
        self.resolve_forum_impl(name, b, s).await
    }

    async fn get_forum_detail(&self, fid: i64, _b: &str) -> Result<Forum> {
        self.get_forum_detail_impl(fid, _b).await
    }

    async fn resolve_forum_checked(
        &self,
        name: &str,
        b: &str,
        s: Option<&str>,
    ) -> Result<(Forum, ModeratorCheck)> {
        self.resolve_forum_checked_impl(name, b, s).await
    }

    async fn get_message_unread(&self, b: &str, _arg2: bool) -> Result<MessageUnreadSummary> {
        self.get_message_unread_impl(b, _arg2).await
    }

    async fn get_reply_me(&self, b: &str, p: u32, _arg3: bool) -> Result<TiebaMessagePage> {
        self.get_reply_me_impl(b, p, _arg3).await
    }

    async fn get_at_me(&self, b: &str, p: u32, _arg3: bool) -> Result<TiebaMessagePage> {
        self.get_at_me_impl(b, p, _arg3).await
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

    async fn send_private_message(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        chat_uid: i64,
        content: &str,
    ) -> Result<SendPrivateMessageResponse> {
        self.send_private_message_impl(bduss, stoken, chat_uid, content).await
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
        page_num: u32,
        rn: u32,
        bduss: Option<&str>,
    ) -> Result<ForumSearchPage> {
        self.search_posts_impl(word, fname, only_thread, page_num, rn, bduss).await
    }

    async fn get_personalized_feed(
        &self,
        bduss: Option<&str>,
        load_type: u8,
        page_num: u32,
        rn: u32,
    ) -> Result<PersonalizedFeedPage> {
        self.get_personalized_feed_impl(bduss, load_type, page_num, rn).await
    }

    async fn get_agree_messages(&self, bduss: &str, page_num: u32) -> Result<TiebaAgreePage> {
        self.get_agree_messages_impl(bduss, page_num).await
    }

    async fn get_official_bookmarks(
        &self,
        bduss: &str,
        offset: u32,
        rn: u32,
    ) -> Result<OfficialBookmarkPage> {
        self.get_official_bookmarks_impl(bduss, offset, rn).await
    }

    async fn get_follow_forums(&self, b: &str) -> Result<Vec<Forum>> {
        self.get_follow_forums_impl(b).await
    }

    async fn get_bawu_info(&self, fid: i64) -> Result<Vec<BawuMember>> {
        self.get_bawu_info_impl(fid).await
    }

    async fn get_threads(
        &self,
        fid: i64,
        name: &str,
        p: u32,
        sort: i32,
        b: &str,
    ) -> Result<Page<ThreadSummary>> {
        self.get_threads_impl(fid, name, p, sort, b).await
    }

    async fn get_threads_with_query(
        &self,
        fid: i64,
        name: &str,
        p: u32,
        sort: i32,
        query: &crate::gateway::ForumThreadsQuery,
        b: &str,
    ) -> Result<crate::gateway::ForumFeedResult> {
        self.get_threads_with_query_impl(fid, name, p, sort, query, b).await
    }

    async fn get_posts(&self, tid: i64, p: u32, lz: bool, b: &str) -> Result<ThreadDetail> {
        self.get_posts_impl(tid, p, lz, b).await
    }

    async fn get_posts_sorted(
        &self,
        tid: i64,
        p: u32,
        lz: bool,
        sort: PostSort,
        b: &str,
    ) -> Result<ThreadDetail> {
        self.get_posts_sorted_impl(tid, p, lz, sort, b).await
    }

    async fn get_comments(&self, tid: i64, pid: i64, p: u32, b: &str) -> Result<Page<CommentItem>> {
        self.get_comments_impl(tid, pid, p, b).await
    }

    async fn resolve_user(&self, q: &str, b: &str) -> Result<UserCard> {
        self.resolve_user_impl(q, b).await
    }

    async fn get_user_posts(&self, q: &str, p: u32, b: &str) -> Result<Vec<ContentSnapshot>> {
        self.get_user_posts_impl(q, p, b).await
    }

    async fn search_users(&self, query: &str, b: &str) -> Result<Vec<UserSearchItem>> {
        self.search_users_impl(query, b).await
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
        b: &str,
    ) -> Result<Vec<UserForumFootprint>> {
        self.get_user_follow_forums_impl(portrait, user_id, b).await
    }

    async fn probe_user_forum_level(
        &self,
        fid: i64,
        fname: &str,
        portrait: &str,
        b: &str,
    ) -> Result<Option<UserForumFootprint>> {
        self.probe_user_forum_level_impl(fid, fname, portrait, b).await
    }

    async fn search_user_posts_in_forum(
        &self,
        fid: i64,
        fname: &str,
        user_name: &str,
        b: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        self.search_user_posts_in_forum_impl(fid, fname, user_name, b).await
    }

    async fn block(
        &self,
        b: &str,
        fid: i64,
        _name: &str,
        portrait: &str,
        day: u32,
        reason: &str,
        mode: LoopBanFlagMode,
    ) -> Result<()> {
        self.block_impl(b, fid, _name, portrait, day, reason, mode).await
    }

    async fn unblock(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.unblock_impl(b, s, fid, user_id, portrait).await
    }

    async fn get_blocks(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BanListEntry>> {
        self.get_blocks_impl(b, s, fid, p).await
    }

    async fn search_blocks(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        word: &str,
        p: u32,
    ) -> Result<Vec<BanListEntry>> {
        Ok(self.blocks_page_with_word(b, s, fid, word, p).await?.items)
    }

    async fn del_thread(&self, b: &str, s: Option<&str>, fid: i64, tid: i64) -> Result<()> {
        self.del_thread_impl(b, s, fid, tid).await
    }

    async fn del_post(&self, b: &str, s: Option<&str>, fid: i64, tid: i64, pid: i64) -> Result<()> {
        self.del_post_impl(b, s, fid, tid, pid).await
    }

    async fn recover_thread(&self, b: &str, s: Option<&str>, fid: i64, tid: i64) -> Result<()> {
        self.recover_thread_impl(b, s, fid, tid).await
    }

    async fn recover_post(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.recover_post_impl(b, s, fid, tid, pid).await
    }

    async fn get_unblock_appeals(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<UnblockAppeal>> {
        self.get_unblock_appeals_impl(b, s, fid, p).await
    }

    async fn handle_unblock_appeals(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        ids: &[i64],
        refuse: bool,
    ) -> Result<()> {
        self.handle_unblock_appeals_impl(b, s, fid, ids, refuse).await
    }

    async fn get_bawu_postlogs(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.get_bawu_postlogs_impl(b, s, fid, p).await
    }

    async fn get_bawu_userlogs(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.get_bawu_userlogs_impl(b, s, fid, p).await
    }

    async fn sign_forum(
        &self,
        fid: i64,
        fname: &str,
        b: &str,
        s: Option<&str>,
    ) -> Result<SignForumOutcome> {
        self.sign_forum_impl(fid, fname, b, s).await
    }

    async fn set_thread_good(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        fname: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.set_thread_good_impl(b, s, fid, fname, tid, cancel).await
    }

    async fn set_thread_top(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        fname: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.set_thread_top_impl(b, s, fid, fname, tid, cancel).await
    }

    async fn get_recycle_bin(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Page<RecycleBinItem>> {
        self.get_recycle_bin_impl(b, s, fid, p).await
    }

    async fn get_blacklist(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Page<ForumBlacklistEntry>> {
        self.get_blacklist_impl(b, s, fid, p).await
    }

    async fn add_blacklist(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.add_blacklist_impl(b, s, fid, user_id, portrait).await
    }

    async fn remove_blacklist(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.remove_blacklist_impl(b, s, fid, user_id, portrait).await
    }

    async fn search_threads(
        &self,
        query: &str,
        fid: Option<i64>,
        fname: Option<&str>,
        sort: ThreadSearchSort,
        p: u32,
        only_thread: bool,
        b: &str,
    ) -> Result<Page<ThreadSearchResultItem>> {
        self.search_threads_impl(query, fid, fname, sort, p, only_thread, b).await
    }

    async fn unfollow_forum(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        fname: &str,
    ) -> Result<()> {
        self.unfollow_forum_impl(b, s, fid, fname).await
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

    async fn search_user_posts_global(
        &self,
        user_name: &str,
        nick_name: &str,
        portrait: &str,
        b: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        self.search_user_posts_global_impl(user_name, nick_name, portrait, b).await
    }

    async fn get_user_panel(
        &self,
        portrait: &str,
        b: &str,
    ) -> Result<Option<UserPanelInfo>> {
        self.get_user_panel_impl(portrait, b).await
    }

    async fn lookup_user_portrait(
        &self,
        user_id: i64,
        user_name: &str,
        bduss: &str,
    ) -> Result<Option<String>> {
        self.lookup_user_portrait_impl(user_id, user_name, bduss)
            .await
    }

    async fn lookup_user_name_by_tieba_uid(
        &self,
        tieba_uid: i64,
        b: &str,
    ) -> Result<Option<String>> {
        self.lookup_user_name_by_tieba_uid_impl(tieba_uid, b).await
    }

    async fn check_user_posts_hidden(&self, portrait_or_uid: &str, b: &str) -> Result<bool> {
        self.check_user_posts_hidden_impl(portrait_or_uid, b).await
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
        page_num: u32,
        bduss: Option<&str>,
    ) -> Result<HotTopicDetail> {
        self.get_hot_topic_detail_impl(topic_name, topic_id, page_num, bduss).await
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
        page_num: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        self.get_user_follows_impl(user_id, page_num, bduss).await
    }

    async fn get_user_fans(
        &self,
        user_id: i64,
        page_num: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        self.get_user_fans_impl(user_id, page_num, bduss).await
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

    fn seed_forum_name_cache(&self, fid: i64, fname: &str) {
        self.seed_forum_name_cache_impl(fid, fname)
    }
}

#[cfg(test)]
mod tests;
