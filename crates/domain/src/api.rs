use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::archive::{BatchPlanProgress, ForumSyncProgressEvent};
use crate::moderation::BatchBanJob;
use crate::automation::ThreadBumpTask;
use crate::rules::ReviewQueueItem;
use crate::sign::SignProgressEvent;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SystemHealth {
    pub app_name: String,
    pub version: String,
    pub mode: String, // "desktop_local" | "mobile_local" | "cloud_server"
    pub db_kind: String, // "sqlite" | "postgres"
    pub auth_required: bool,
    pub test_guard_active: bool,
    pub active_patrol_forums: usize,
    pub active_loop_bans: usize,
    pub pending_reviews: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
#[ts(export)]
pub enum WsEvent {
    Ping,
    ReviewAdded(ReviewQueueItem),
    BatchProgress(BatchBanJob),
    PatrolLog {
        fid: i64,
        fname: String,
        level: String,
        message: String,
        tid: Option<i64>,
        pid: Option<i64>,
    },
    NativeNotify {
        title: String,
        body: String,
        deep_link: Option<serde_json::Value>,
        sound: bool,
    },
    AuditRecorded {
        action: String,
        target: String,
        ok: bool,
    },
    ForumSyncProgress(ForumSyncProgressEvent),
    SignProgress(SignProgressEvent),
    BatchPlanProgress(BatchPlanProgress),
    ThreadBumpUpdated(ThreadBumpTask),
    ArchiveSyncProgress {
        tid: i64,
        added_posts: u32,
        floor: i64,
        page: u32,
        done: bool,
    },
    AccountUpdated {
        account_id: String,
        is_svip: bool,
        max_block_days: u32,
    },
    /// 服务端广播通道发生滞后，通知前端重新拉取快照以避免静默漏事件
    ResyncRequired {
        dropped: u64,
    },
}

/// 按 UTC 自然日持久化的模型用量与提示词缓存统计快照
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DailyUsageSnapshot {
    /// UTC 日期（YYYY-MM-DD）
    pub date: String,
    pub used_tokens: u64,
    pub prompt_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_creation_tokens: u64,
    pub completion_tokens: u64,
}

/// 前后端统一的缓存命中与今日用量视图
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CacheStatsView {
    pub prompt_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_creation_tokens: u64,
    pub completion_tokens: u64,
    pub prompt_cache_hit_rate: f64,
    pub decision_cache_hits: u64,
    pub decision_cache_misses: u64,
    pub decision_cache_hit_rate: f64,
    pub read_cache_hits: u64,
    pub read_cache_misses: u64,
    pub read_cache_hit_rate: f64,
    pub daily_used_tokens: u64,
    pub daily_limit_tokens: u64,
    /// 今日用量是否已写入数据库（重启后仍保留）
    #[serde(default)]
    pub persisted: bool,
    /// 今日用量对应的 UTC 日期（YYYY-MM-DD）
    #[serde(default)]
    pub utc_date: String,
    /// 当前已持久化到数据库的冷却退避条目数量（仅聚合计数，不含账号凭据）
    #[serde(default)]
    pub persisted_breaker_count: u32,
}

/// 单个贴吧的自动处置保护刹车状态（与 /api/patrol/status 返回项一致）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CircuitBreakerView {
    pub tripped: bool,
    pub count: usize,
    pub threshold: usize,
    pub window_secs: u64,
}
