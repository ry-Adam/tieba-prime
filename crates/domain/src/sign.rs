use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SignForumStatus {
    Success,
    AlreadySigned,
    RiskControl,
    AuthExpired,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignConfig {
    pub account_id: String,
    pub auto_sign_enabled: bool,
    pub daily_hour_cst: u32,
    pub daily_minute_cst: u32,
    pub retry_on_failure: bool,
    pub max_retries: u32,
    pub jitter_secs: u32,
    pub excluded_fids: Vec<i64>,
    pub notify_daily_summary: bool,
    pub notify_on_failure: bool,
    pub updated_at: DateTime<Utc>,
}

impl SignConfig {
    pub fn default_for(account_id: String) -> Self {
        Self {
            account_id,
            auto_sign_enabled: false,
            daily_hour_cst: 8,
            daily_minute_cst: 10,
            retry_on_failure: true,
            max_retries: 2,
            jitter_secs: 3,
            excluded_fids: Vec::new(),
            notify_daily_summary: true,
            notify_on_failure: true,
            updated_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateSignConfigRequest {
    pub auto_sign_enabled: Option<bool>,
    pub daily_hour_cst: Option<u32>,
    pub daily_minute_cst: Option<u32>,
    pub retry_on_failure: Option<bool>,
    pub max_retries: Option<u32>,
    pub jitter_secs: Option<u32>,
    pub excluded_fids: Option<Vec<i64>>,
    pub notify_daily_summary: Option<bool>,
    pub notify_on_failure: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignLogEntry {
    pub id: String,
    pub account_id: String,
    pub sign_date_cst: String,
    pub fid: i64,
    pub fname: String,
    pub status: SignForumStatus,
    pub exp_gain: i64,
    pub continuous_days: i64,
    pub rank: i64,
    pub attempt: u32,
    pub message: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignAccountStatus {
    pub account_id: String,
    pub account_label: String,
    pub nick_name: String,
    pub sign_date_cst: String,
    pub total_forums: u32,
    pub signed_count: u32,
    pub already_signed_count: u32,
    pub failed_count: u32,
    pub pending_count: u32,
    pub stopped_reason: Option<String>,
    pub config: SignConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignForumRequest {
    pub account_id: Option<String>,
    pub fid: i64,
    pub fname: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignAllRequest {
    pub account_id: Option<String>,
    #[serde(default)]
    pub force_retry_failed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignProgressEvent {
    pub account_id: String,
    pub sign_date_cst: String,
    pub total: u32,
    pub done: u32,
    pub signed: u32,
    pub already_signed: u32,
    pub failed: u32,
    pub current_fid: Option<i64>,
    pub current_fname: Option<String>,
    pub status: SignForumStatus,
    pub stopped_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignRunResult {
    pub account_id: String,
    pub sign_date_cst: String,
    pub total: u32,
    pub signed: u32,
    pub already_signed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub stopped_reason: Option<String>,
    pub entries: Vec<SignLogEntry>,
}

/// 批量签到关注吧清单条目（来自 `/c/f/forum/getforumlist`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignForumItem {
    pub fid: i64,
    pub fname: String,
    pub is_sign_in: bool,
    pub user_level: u32,
    pub user_exp: i64,
    pub need_exp: i64,
    pub cont_sign_num: u32,
    pub avatar: String,
    pub user_level_name: String,
}

/// 批量签到前一次性拉取的全量关注吧与已签状态快照
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignForumListSnapshot {
    pub can_use: bool,
    pub msign_step_num: u32,
    pub svip_is_sign: bool,
    pub today_exp: i64,
    #[serde(default)]
    pub forums: Vec<SignForumItem>,
}

/// 批量签到单个贴吧的回执结果（对应 `/c/c/forum/msign`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SignForumOutcome {
    pub fid: i64,
    pub fname: String,
    pub ok: bool,
    pub already_signed: bool,
    pub exp_gained: i64,
    pub message: String,
}
