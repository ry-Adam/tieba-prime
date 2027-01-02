use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{BawuRole, ContentSnapshot};

/// 单个管辖吧内目标用户的管理状态（供个人页 `/api/users/:id/mod-status` 懒加载）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserModForumStatus {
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

/// 个人页管辖吧管理状态汇总响应
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserModStatusResponse {
    pub portrait: String,
    #[serde(default)]
    pub managed_forum_statuses: Vec<UserModForumStatus>,
}

/// 个人页发言记录分页响应（供 `/api/users/:id/posts` 懒加载）
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserPostsPage {
    #[serde(default)]
    pub items: Vec<ContentSnapshot>,
    #[serde(default)]
    pub local_snapshots: Vec<ContentSnapshot>,
    #[serde(default)]
    pub is_hide_posts: bool,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub next_page: u32,
}
