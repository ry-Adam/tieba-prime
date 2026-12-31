use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AccountRole {
    /// 可读写（逛贴 + 吧务处置）
    Moderator,
    /// 仅逛贴 / 巡检抓取（读写分离保护主号）
    Crawler,
    /// 通用逛贴账号
    Reader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AccountHealth {
    Active,
    Expired,
    RateLimited,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub role: AccountRole,
    pub portrait: String,
    pub user_id: i64,
    pub tieba_uid: i64,
    pub user_name: String,
    pub nick_name: String,
    pub avatar_url: String,
    pub is_svip: bool,
    pub max_block_days: u32,
    pub has_stoken: bool,
    pub health: AccountHealth,
    pub is_default: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateAccountRequest {
    pub label: Option<String>,
    pub role: AccountRole,
    pub bduss: String,
    pub stoken: Option<String>,
    pub is_default: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct QrLoginSession {
    pub sign: String,
    pub qr_url: String,
    pub status: QrLoginStatus,
    pub message: Option<String>,
    pub account: Option<Account>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum QrLoginStatus {
    Pending,
    Scanned,
    Confirmed,
    Expired,
    Failed,
}
