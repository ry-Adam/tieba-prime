use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::forum::BawuRole;

// -----------------------------------------------------------------------------
// 后台同步进度
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumSyncProgressEvent {
    pub account_id: String,
    /// "fetching_follows" | "importing_follows" | "checking_roles" | "done" | "failed"
    pub phase: String,
    pub followed: u32,
    pub imported: u32,
    pub checked: u32,
    pub total_to_check: u32,
    pub managed: u32,
    pub unverified: u32,
    pub done: bool,
    pub message: Option<String>,
}

// -----------------------------------------------------------------------------
// 整帖本地存档导出
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ThreadExportFormat {
    Markdown,
    Html,
    Json,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadExportRequest {
    pub format: ThreadExportFormat,
    #[serde(default)]
    pub include_comments: bool,
    #[serde(default)]
    pub lz_only: bool,
    #[serde(default)]
    pub inline_images: bool,
    pub max_pages: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadExportResult {
    pub tid: i64,
    pub title: String,
    pub format: ThreadExportFormat,
    pub filename: String,
    pub content_type: String,
    pub content: String,
    pub pages_fetched: u32,
    pub posts_count: u32,
    pub inlined_images: u32,
    pub degraded_images: u32,
    pub warnings: Vec<String>,
}

// -----------------------------------------------------------------------------
// 原生搜帖
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ThreadSearchSort {
    #[default]
    Relevance,
    TimeDesc,
    ReplyDesc,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadSearchResultItem {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub snippet: String,
    pub author_name: String,
    pub author_portrait: String,
    pub reply_num: i64,
    pub created_at: i64,
    /// "online" | "local"
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadSearchResponse {
    pub query: String,
    pub fid: Option<i64>,
    pub page: u32,
    pub has_more: bool,
    pub items: Vec<ThreadSearchResultItem>,
    pub local_hits: u32,
}

// -----------------------------------------------------------------------------
// 本地收藏夹与浏览足迹
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BookmarkItem {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub author_name: String,
    pub author_portrait: String,
    pub last_floor: i64,
    pub last_page: u32,
    pub note: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpsertBookmarkRequest {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub author_portrait: String,
    #[serde(default)]
    pub last_floor: i64,
    pub last_page: Option<u32>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateBookmarkRequest {
    pub last_floor: Option<i64>,
    pub last_page: Option<u32>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReadHistoryItem {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub author_name: String,
    pub last_page: u32,
    pub last_floor: i64,
    pub viewed_at: DateTime<Utc>,
}

// -----------------------------------------------------------------------------
// 1 键屏蔽用户 / 相似词
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum QuickMuteKind {
    User,
    Keyword,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct QuickMuteRequest {
    pub kind: QuickMuteKind,
    pub value: String,
    pub fid: Option<i64>,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct QuickMuteResult {
    pub rule_preset_id: String,
    pub kind: QuickMuteKind,
    pub value: String,
    pub added: bool,
    pub entry_key: String,
}

// -----------------------------------------------------------------------------
// 大吧主与吧务闭环（加精置顶、回收站、黑名单、统计导出、批量动作计划）
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadModFlagRequest {
    #[serde(default)]
    pub cancel: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecycleBinItem {
    pub fid: i64,
    pub tid: i64,
    pub pid: Option<i64>,
    pub title: String,
    pub content: String,
    pub author_name: String,
    pub author_portrait: String,
    pub operator: String,
    pub deleted_at: i64,
    pub is_thread: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecycleBinRecoverItem {
    pub tid: i64,
    pub pid: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecycleBinRecoverRequest {
    pub items: Vec<RecycleBinRecoverItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecycleBinRecoverItemResult {
    pub tid: i64,
    pub pid: Option<i64>,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecycleBinRecoverResponse {
    pub total: u32,
    pub succeeded: u32,
    pub failed: u32,
    pub results: Vec<RecycleBinRecoverItemResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumBlacklistEntry {
    pub user_id: i64,
    pub user_name: String,
    pub nick_name: String,
    pub portrait: String,
    pub added_at: i64,
    pub operator: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumBlacklistModifyRequest {
    pub target: String,
    pub portrait: Option<String>,
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlacklistSyncPreviewRequest {
    pub source_fid: i64,
    pub target_fids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlacklistSyncTargetDiff {
    pub target_fid: i64,
    pub target_fname: String,
    pub to_add: Vec<ForumBlacklistEntry>,
    pub skipped_existing: u32,
    pub skipped_exempt: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlacklistSyncPreviewResponse {
    pub plan_id: String,
    pub source_fid: i64,
    pub source_fname: String,
    pub source_count: u32,
    pub targets: Vec<BlacklistSyncTargetDiff>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlacklistSyncExecuteRequest {
    pub plan_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlacklistSyncExecuteResult {
    pub plan_id: String,
    pub target_fid: i64,
    pub target_fname: String,
    pub added: u32,
    pub failed: u32,
    pub skipped: u32,
    pub stopped_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BatchPlanTarget {
    pub tid: i64,
    pub pid: Option<i64>,
    #[serde(default)]
    #[ts(optional)]
    pub cid: Option<i64>,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub snippet: String,
    pub author_name: String,
    pub author_portrait: String,
    pub is_thread: bool,
    pub exempt_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BatchPlanProgress {
    pub plan_id: String,
    /// "purge_user" | "self_clean" | "unfollow" | "blacklist_sync"
    pub kind: String,
    /// "running" | "completed" | "partial_failed" | "aborted" | "cancelled"
    pub status: String,
    pub total: u32,
    pub succeeded: u32,
    pub failed: u32,
    pub skipped: u32,
    pub stopped_reason: Option<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PurgeUserPreviewRequest {
    pub target: String,
    pub max_pages: Option<u32>,
    #[serde(default = "default_true")]
    pub include_threads: bool,
    #[serde(default = "default_true")]
    pub include_posts: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PurgeUserPreviewResponse {
    pub plan_id: String,
    pub fid: i64,
    pub fname: String,
    pub target_portrait: String,
    pub target_nick_name: String,
    pub target_user_id: i64,
    pub threads_count: u32,
    pub posts_count: u32,
    pub exempt_count: u32,
    pub exempt_reason: Option<String>,
    pub sample_items: Vec<BatchPlanTarget>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PurgeUserExecuteRequest {
    pub plan_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BawuOperatorStat {
    pub operator: String,
    pub post_deletes: u32,
    pub user_bans: u32,
    pub recovers: u32,
    pub goods_and_tops: u32,
    pub other_actions: u32,
    pub total_actions: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BawuStatsResponse {
    pub fid: i64,
    pub fname: String,
    pub sample_pages: u32,
    pub total_post_logs: u32,
    pub total_user_logs: u32,
    pub operators: Vec<BawuOperatorStat>,
    pub generated_at: DateTime<Utc>,
}

// -----------------------------------------------------------------------------
// 账号自主清理（批量取关 / 清理自己历史发帖）
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UnfollowPreviewRequest {
    pub fids: Vec<i64>,
    #[serde(default = "default_true")]
    pub exclude_managed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UnfollowPreviewItem {
    pub fid: i64,
    pub fname: String,
    pub member_num: i64,
    pub bawu_role: BawuRole,
    pub exempt_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UnfollowPreviewResponse {
    pub plan_id: String,
    pub account_id: String,
    pub items: Vec<UnfollowPreviewItem>,
    pub eligible_count: u32,
    pub excluded_count: u32,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UnfollowExecuteRequest {
    pub plan_id: String,
    #[serde(default)]
    #[ts(optional)]
    pub selected_fids: Option<Vec<i64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SelfPostsScanRequest {
    pub fid: Option<i64>,
    pub max_pages: Option<u32>,
    #[serde(default = "default_true")]
    pub include_threads: bool,
    #[serde(default = "default_true")]
    pub include_posts: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SelfPostsScanResponse {
    pub plan_id: String,
    pub account_id: String,
    pub portrait: String,
    pub threads_count: u32,
    pub posts_count: u32,
    pub sample_items: Vec<BatchPlanTarget>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SelfPostsDeleteRequest {
    pub plan_id: String,
}
