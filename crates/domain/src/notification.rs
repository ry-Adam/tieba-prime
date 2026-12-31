use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum NotificationChannelType {
    DesktopNative,
    Feishu,
    Dingtalk,
    Wecom,
    Telegram,
    OneBot,
    ServerChan,
    PushPlus,
    Bark,
    SmtpEmail,
    CustomWebhook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum NotificationEventType {
    ReviewPending,
    AutoModerationExecuted,
    InterestRadarHit,
    LoopBanExecuted,
    LoopBanFailed,
    BatchJobFinished,
    CircuitBreakerTripped,
    AccountExpired,
    SignDailySummary,
    SignFailed,
    ThreadBumpExecuted,
    ThreadBumpHalted,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NotificationChannel {
    pub id: String,
    pub name: String,
    pub channel_type: NotificationChannelType,
    pub enabled: bool,
    /// 脱敏后的公开配置摘要（敏感密钥在服务端加密存储）
    pub config: serde_json::Value,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NotificationRoute {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub event_types: Vec<NotificationEventType>,
    /// 空表示全部贴吧
    pub forum_fids: Vec<i64>,
    pub channel_ids: Vec<String>,
    /// 短时聚合防轰炸窗口（秒），0 表示即时推送
    pub aggregate_window_secs: u32,
    pub quiet_hours_start: Option<String>, // "23:00"
    pub quiet_hours_end: Option<String>,   // "07:30"
    pub sound_enabled: bool,
}
