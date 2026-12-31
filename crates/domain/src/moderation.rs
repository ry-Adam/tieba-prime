use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LoopBanFlagMode {
    /// 自动：1/3/10 走普通，其他自定义天数（含 30/90）走 SVIP 通道
    Auto,
    ForceStandard,
    ForceSvip,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlockRequest {
    pub account_id: Option<String>,
    pub fids: Vec<i64>,
    /// 支持 portrait / tieba_uid / 分享口令 / 主页链接 / 用户名
    pub target: String,
    pub day: u32,
    pub reason: String,
    pub flag_mode: Option<LoopBanFlagMode>,
    pub also_add_loop_ban: Option<bool>,
    pub loop_interval_hours: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlockResult {
    pub fid: i64,
    pub fname: String,
    pub portrait: String,
    pub nick_name: String,
    pub day: u32,
    pub ok: bool,
    pub error_code: Option<i64>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UnblockRequest {
    pub account_id: Option<String>,
    pub fid: i64,
    pub user_id: i64,
    pub portrait: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeleteContentRequest {
    pub account_id: Option<String>,
    pub fid: i64,
    pub tid: i64,
    pub pid: Option<i64>,
    /// 若作者为楼主，是否连坐删整帖
    pub cascade_thread: Option<bool>,
    pub also_block_days: Option<u32>,
    pub target_portrait: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BatchJobStatus {
    Pending,
    Running,
    Completed,
    PartialFailed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BatchBanItem {
    pub id: String,
    pub raw_input: String,
    pub portrait: String,
    pub nick_name: String,
    pub status: String, // "pending" | "success" | "failed" | "skipped_protected"
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BatchBanJob {
    pub id: String,
    pub account_id: String,
    pub fid: i64,
    pub fname: String,
    pub day: u32,
    pub reason: String,
    pub status: BatchJobStatus,
    pub total: u32,
    pub completed: u32,
    pub failed: u32,
    pub items: Vec<BatchBanItem>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LoopBanStatus {
    Active,
    Paused,
    Completed,
    ErrorPaused,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LoopBanTask {
    pub id: String,
    pub account_id: String,
    pub fid: i64,
    pub fname: String,
    pub portrait: String,
    pub user_id: i64,
    pub nick_name: String,
    pub day: u32,
    /// 提前续封间隔（小时），例如 90 天默认设 2112 小时（88天），1 天默认设 22 小时
    pub interval_hours: u32,
    pub reason: String,
    pub total_rounds: Option<u32>,
    pub executed_rounds: u32,
    pub status: LoopBanStatus,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: DateTime<Utc>,
    pub last_error: Option<String>,
    pub consecutive_failures: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateLoopBanRequest {
    pub account_id: Option<String>,
    pub fid: i64,
    pub target: String,
    pub day: u32,
    pub interval_hours: Option<u32>,
    pub reason: String,
    pub total_rounds: Option<u32>,
    pub run_immediately: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BanListEntry {
    pub user_id: i64,
    pub user_name: String,
    pub nick_name: String,
    pub portrait: String,
    pub day: u32,
    pub block_time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UnblockAppeal {
    pub appeal_id: i64,
    pub user_id: i64,
    pub portrait: String,
    pub nick_name: String,
    pub appeal_reason: String,
    pub punisher_name: String,
    pub punish_day: u32,
    pub punish_reason: String,
    pub appeal_time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BawuLogItem {
    pub id: String,
    pub log_type: String, // "post" | "user"
    pub operator: String,
    pub target: String,
    pub action: String,
    pub detail: String,
    pub operated_at: i64,
}
