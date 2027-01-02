use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BawuRole {
    None,
    /// 大吧主
    Admin,
    /// 小吧主
    Manager,
    /// 图片小编 / 视频小编等其他吧务
    Assistant,
}

/// 吧务身份是否已核对成功
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ModCheckStatus {
    /// `bawu_role` 来自一次成功的核对
    #[default]
    Confirmed,
    /// 最近一次核对失败；`bawu_role` 保留上次结果，不能解读为「不是吧务」
    Unknown,
}

/// 贴吧导航分类页签（如 全部 / 精华 / 图片 / 贴吧自定义分类）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumNavTab {
    pub tab_id: i64,
    pub tab_name: String,
    #[serde(default)]
    pub tab_type: i32,
    #[serde(default)]
    pub is_general_tab: bool,
}

/// 贴吧精华子分类（源自 `ForumInfo.good_classify`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumGoodClassify {
    pub class_id: i32,
    pub class_name: String,
}

/// 当前账号在本吧的等级与经验信息（源自 `ForumInfo`）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumUserLevel {
    pub level_id: i32,
    #[serde(default)]
    pub level_name: String,
    #[serde(default)]
    pub cur_score: i32,
    #[serde(default)]
    pub levelup_score: i32,
}

/// 吧内帖子流附带的原生吧元信息（导航分类 / 精华分类 / 等级经验 / 统计）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumFeedMeta {
    #[serde(default)]
    pub nav_tabs: Vec<ForumNavTab>,
    #[serde(default)]
    pub good_classifies: Vec<ForumGoodClassify>,
    #[serde(default)]
    pub member_num: Option<i64>,
    #[serde(default)]
    pub post_num: Option<i64>,
    #[serde(default)]
    pub thread_num: Option<i64>,
    #[serde(default)]
    pub slogan: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub user_level: Option<ForumUserLevel>,
}

/// 上游 `/c/f/frs/page` 对部分贴吧会返回固定占位统计（post_num=100000, thread_num=12000）。
pub fn is_placeholder_forum_stats(post_num: Option<i64>, thread_num: Option<i64>) -> bool {
    matches!((post_num, thread_num), (Some(100_000), Some(12_000)))
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Forum {
    pub fid: i64,
    pub fname: String,
    pub avatar_url: String,
    pub slogan: String,
    pub member_num: i64,
    pub post_num: i64,
    #[serde(default)]
    pub thread_num: i64,
    #[serde(default)]
    pub nav_tabs: Vec<ForumNavTab>,
    pub bawu_role: BawuRole,
    #[serde(default)]
    pub mod_check_status: ModCheckStatus,
    pub managed_by_account_id: Option<String>,
    pub is_pinned: bool,
    pub patrol_enabled: bool,
    pub active_preset_id: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ContentBadge {
    pub label: String,
    pub tone: String, // "neutral" | "info" | "warn" | "danger" | "success"
    pub source: String, // "local_note" | "rule" | "ai" | "status"
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MediaItem {
    pub thumb_url: String,
    pub origin_url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AuthorBrief {
    pub portrait: String,
    pub user_id: i64,
    pub tieba_uid: i64,
    pub user_name: String,
    pub nick_name: String,
    pub avatar_url: String,
    pub level: u32,
    pub ip_location: String,
    pub is_bawu: bool,
    pub local_note: Option<UserLocalNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadSummary {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub snippet: String,
    pub author: AuthorBrief,
    pub reply_num: i64,
    pub view_num: i64,
    pub agree_num: i64,
    pub create_time: i64,
    pub last_time: i64,
    pub is_top: bool,
    pub is_good: bool,
    pub is_ad: bool,
    pub images: Vec<MediaItem>,
    pub badges: Vec<ContentBadge>,
    /// 由逛吧全规则控制引擎给出的前端展示提示
    pub display_mode: DisplayMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DisplayMode {
    Normal,
    Dimmed,
    Collapsed,
    Hidden,
    Highlighted,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CommentItem {
    pub cid: i64,
    pub pid: i64,
    pub tid: i64,
    pub author: AuthorBrief,
    pub content: String,
    pub create_time: i64,
    pub reply_to_portrait: Option<String>,
    pub reply_to_name: Option<String>,
    pub badges: Vec<ContentBadge>,
}

/// 帖子内嵌视频媒体信息（真实流地址 + 封面图）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VideoMedia {
    pub url: String,
    pub cover_url: String,
    #[serde(default)]
    pub duration: Option<u32>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PostItem {
    pub pid: i64,
    pub tid: i64,
    pub fid: i64,
    pub floor: i64,
    pub author: AuthorBrief,
    pub content: String,
    pub images: Vec<MediaItem>,
    #[serde(default)]
    pub videos: Vec<VideoMedia>,
    pub create_time: i64,
    pub agree_num: i64,
    pub sub_comment_num: i64,
    pub comments: Vec<CommentItem>,
    pub is_thread_author: bool,
    pub badges: Vec<ContentBadge>,
    pub display_mode: DisplayMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadDetail {
    pub thread: ThreadSummary,
    pub posts: Vec<PostItem>,
    #[serde(default)]
    pub video: Option<VideoMedia>,
    pub page: u32,
    pub total_pages: u32,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserLocalNote {
    pub portrait: String,
    pub alias: String,
    pub tags: Vec<String>,
    pub color: String,
    pub is_whitelisted: bool,
    pub memo: String,
    pub violation_count: u32,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserForumStatus {
    pub fid: i64,
    pub fname: String,
    pub bawu_account_id: String,
    pub bawu_role: BawuRole,
    pub max_block_days: u32,
    pub is_target_bawu: bool,
    pub is_blocked: bool,
    pub block_days_left: Option<u32>,
    #[serde(default)]
    pub block_total_days: Option<u32>,
    #[serde(default)]
    pub block_end_time: Option<i64>,
    #[serde(default)]
    pub block_remaining_secs: Option<i64>,
    pub loop_ban_task_id: Option<String>,
    pub is_whitelisted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserCard {
    pub portrait: String,
    pub user_id: i64,
    pub tieba_uid: i64,
    pub user_name: String,
    pub nick_name: String,
    pub avatar_url: String,
    pub tb_age: String,
    pub ip_location: String,
    #[serde(default)]
    pub intro: String,
    pub post_num: i64,
    pub fan_num: i64,
    pub follow_num: i64,
    #[serde(default)]
    pub like_forum_num: i64,
    #[serde(default)]
    pub total_agree_num: i64,
    #[serde(default)]
    pub is_followed: bool,
    #[serde(default)]
    pub sex: u8,
    #[serde(default)]
    pub is_svip: bool,
    pub is_hide_posts: bool,
    pub local_note: Option<UserLocalNote>,
    /// 点进头像时直接展示：我在哪些管辖吧可以处置 TA 及 TA 在各吧的当前状态
    pub managed_forum_statuses: Vec<UserForumStatus>,
    pub recent_posts: Vec<ContentSnapshot>,
    pub local_snapshots: Vec<ContentSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ContentSnapshot {
    pub id: String,
    pub fid: i64,
    pub fname: String,
    pub tid: i64,
    pub pid: Option<i64>,
    pub cid: Option<i64>,
    pub floor: Option<i64>,
    pub portrait: String,
    pub author_name: String,
    pub title: String,
    pub content: String,
    pub images: Vec<String>,
    pub source: String, // "remote" | "patrol" | "browse"
    pub created_at: DateTime<Utc>,
}

/// 吧内/全站帖子检索单条结果（对应 `/api/search/posts`）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumSearchPostItem {
    pub tid: i64,
    pub pid: i64,
    pub cid: Option<i64>,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub content: String,
    pub author_name: String,
    pub author_portrait: String,
    pub is_floor: bool,
    pub is_reply: bool,
    pub create_time: i64,
}

/// 吧内/全站帖子检索分页响应
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumSearchPage {
    #[serde(default)]
    pub items: Vec<ForumSearchPostItem>,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub total_num: u32,
}

/// 官方手机端风格纯净「首页个性化推荐流」单条卡片（零广告 / 零直播）
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PersonalizedFeedItem {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub excerpt: String,
    pub author_name: String,
    pub author_portrait: String,
    pub author_avatar: String,
    pub reply_num: i64,
    pub agree_num: i64,
    pub view_num: i64,
    pub create_time: i64,
    pub last_time: i64,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub is_good: bool,
    #[serde(default)]
    pub forum_avatar: String,
    #[serde(default)]
    pub forum_member_num: i64,
    #[serde(default)]
    pub forum_post_num: i64,
    #[serde(default)]
    pub is_forum_followed: bool,
    #[serde(default)]
    pub share_num: i64,
    #[serde(default)]
    pub hot_topic_id: i64,
    #[serde(default)]
    pub hot_topic_name: String,
    #[serde(default)]
    pub hot_topic_rank: u32,
    #[serde(default)]
    pub hot_topic_tag: String,
}

/// 贴吧热点榜单条话题
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HotTopicItem {
    pub topic_id: i64,
    pub topic_name: String,
    #[serde(default)]
    pub topic_desc: String,
    #[serde(default)]
    pub rank: u32,
    #[serde(default)]
    pub discuss_num: i64,
    #[serde(default)]
    pub heat_score: i64,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub forum_name: String,
    #[serde(default)]
    pub fid: i64,
}

/// 热点话题详情：话题简介、热议贴与相关讨论吧
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HotTopicDetail {
    pub topic: HotTopicItem,
    pub threads: Vec<PersonalizedFeedItem>,
    #[serde(default)]
    pub related_forums: Vec<ForumSearchItem>,
    pub has_more: bool,
}

/// 首页个性化推荐流分页响应
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PersonalizedFeedPage {
    #[serde(default)]
    pub items: Vec<PersonalizedFeedItem>,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub page: u32,
}

/// 帖内原生点赞 / 取消点赞请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgreeRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    pub fid: i64,
    #[serde(default)]
    pub pid: Option<i64>,
    #[serde(default)]
    pub is_comment: bool,
    #[serde(default)]
    pub cancel: bool,
}

/// 帖内原生点赞 / 取消点赞结果
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgreeResult {
    pub agreed: bool,
    pub tid: i64,
    #[serde(default)]
    pub pid: Option<i64>,
    pub message: String,
}

/// 帖内原生回帖 / 楼中楼回复请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReplyThreadRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    pub fid: i64,
    #[serde(default)]
    pub fname: String,
    pub content: String,
    #[serde(default)]
    pub quote_id: Option<i64>,
    #[serde(default)]
    pub floor_num: Option<u32>,
    #[serde(default)]
    pub reply_uid: Option<i64>,
}

/// 帖内原生回帖 / 楼中楼回复结果
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReplyThreadResult {
    pub tid: i64,
    #[serde(default)]
    pub pid: Option<i64>,
    #[serde(default)]
    pub floor: Option<u32>,
    pub message: String,
    #[serde(default)]
    pub needs_captcha: bool,
}

/// 吧内原生关注 / 取关贴吧请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumFollowRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub fname: String,
    pub follow: bool,
}

/// 吧内原生关注 / 取关贴吧结果
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumFollowResult {
    pub fid: i64,
    pub fname: String,
    pub followed: bool,
    pub message: String,
}

/// 全站原生搜吧单条结果
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumSearchItem {
    pub fid: i64,
    pub fname: String,
    pub avatar_url: String,
    pub slogan: String,
    pub member_num: i64,
    pub post_num: i64,
    #[serde(default)]
    pub is_followed: bool,
}

/// 全站原生搜吧响应
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumSearchResponse {
    pub query: String,
    #[serde(default)]
    pub items: Vec<ForumSearchItem>,
}
