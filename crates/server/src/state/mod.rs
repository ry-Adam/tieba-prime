//! 统一应用状态、默认种子数据、核心业务编排与 AI 助手全量动作执行器

use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration as StdDuration, Instant};

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use chrono::{DateTime, Duration, FixedOffset, Timelike, Utc};
use futures_util::{Stream, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use tieba_prime_domain::*;
use tieba_prime_engine::{
    AssistantOrchestrator, AssistantToolExecutor, BUILTIN_PLAYBOOK_COUNT, BrowseEvaluation,
    BrowseItemInput, CircuitBreaker, ConfirmStore, DecisionFingerprintCache,
    DefaultNotificationTransport, DynamicToolPolicy, EngineError, EvalContext, LlmClient,
    LlmMessage, LlmResponse, LlmStreamChunk, LlmToolDef, NotificationDispatcher,
    NotificationPayload, PatrolOutcome, ProviderHealthRegistry, ResolvedNotificationChannel,
    ResolvedProvider, RoutedLlmClient, RuleEngine, TokenBudgetTracker, ToolExecutionResult,
    UniversalLlmClient, active_remote_bundle_meta, apply_remote_knowledge_bundle,
    builtin_knowledge_packs, default_cleaners, default_rule_presets, fetch_remote_knowledge_bundle,
    fetch_tieba_images_as_parts, reset_remote_knowledge_bundle,
    sync_active_knowledge_packs_to_entries, validate_knowledge_sync_url,
};
use tieba_prime_tieba::{
    AccountRiskBreaker, CachedTiebaGateway, FixtureTiebaClient, ModeratorCheck,
    PersistedBreakerEntry, RealTiebaClient, TestWriteGuard, TiebaError, TiebaGateway,
    loop_ban_flag, validate_block_request,
};
use tokio::sync::{Mutex, Notify, Semaphore};
use uuid::Uuid;

use crate::ServerConfig;
use crate::auth::{AuthManager, hash_secret};
use crate::db::{
    AccountWithSecrets, NotificationDeliveryRecord, PatrolRunRecord, ReviewEnrichment, Store,
    StoredSnapshot,
};
use crate::ws::WsHub;


mod accounts;
mod assistant_config;
mod assistant_exec;
mod assistant_moderation;
mod assistant_read;
mod assistant_web;
mod assistant_rp_tools;
mod assistant_social;
mod batch_loop_ban;
mod caches;
mod dossier;
mod dossier_keywords;
mod forums;
mod harvest;
mod init;
mod knowledge_rules;
mod moderation;
mod patrol;

#[cfg(test)]
mod svip_self_heal_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod unobserved_forum_resolve_tests;

pub use assistant_exec::ServerAssistantExecutor;
pub use caches::{
    BatchJobGuard, LocatePidCache, ModerationRemindersCache, REMINDERS_FORCE_REFRESH_COOLDOWN,
};
#[allow(unused_imports)]
pub(crate) use harvest::sanitize_harvest_text;
#[cfg(test)]
pub(crate) use test_support::{W1cMockGateway, test_make_state};

use accounts::is_svip_block_limit_error;
use assistant_exec::{
    INVOKE_APP_API_MAX_READ_BYTES, INVOKE_APP_API_MAX_RESPONSE_BYTES,
    build_user_posts_tool_payload, build_user_profile_tool_payload, encode_query_component,
    truncate_utf8_bytes, unwrap_api_result,
};
use batch_loop_ban::{
    BatchLoopTargetInput, extract_excluded_targets, is_target_excluded,
    parse_batch_loop_ban_targets,
};
use dossier::is_main_thread_snapshot;
use dossier_keywords::extract_dossier_top_keywords;
use harvest::normalize_harvest_portrait;
use knowledge_rules::merge_rule_preset;

pub const APP_NAME: &str = "贴吧 Prime";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_LOOP_BAN_FAILURES: u32 = 5;
/// 领取循封任务后的占用时长：执行进程异常退出时，任务会在此之后重新到期
const LOOP_BAN_LEASE_MINUTES: i64 = 10;
/// 登录后核对吧务身份的并发数（极低并发，绝不抢占交互读通道）
const FORUM_ROLE_CHECK_CONCURRENCY: usize = 2;
/// 登录后后台吧务身份同步的持久化冷却键与有效期（6 小时内重启不重复扫描全量关注吧）
const MOD_CHECK_LAST_SYNC_KEY: &str = "mod_check_last_full_sync_v1";
const MOD_CHECK_PERSISTED_COOLDOWN_SECS: i64 = 6 * 3600;
/// 登录后延迟启动后台同步，让首屏与即时交互先完整通过（测试环境置 0 保持单测极速）
#[cfg(not(test))]
const LOGIN_SYNC_INITIAL_DELAY_SECS: u64 = 3;
#[cfg(test)]
const LOGIN_SYNC_INITIAL_DELAY_SECS: u64 = 0;


/// 同一贴吧两次批量回放的最短间隔
pub const REPLAY_COOLDOWN_SECS: i64 = 15;
const REPLAY_COOLDOWN_KEY: &str = "replay_cooldowns";
const REMOVED_FORUMS_KEY: &str = "removed_forum_ids";
pub const TEST_GUARD_REQUIRED_KEY: &str = "test_guard_required";
const BREAKER_STATE_KEY: &str = "runtime_breaker_cooldowns";
const DESKTOP_BRIDGE_SECRET_MIN_LEN: usize = 32;

fn is_demo_account(account_id: &str, bduss: &str) -> bool {
    account_id.starts_with("demo-")
        || bduss.starts_with("fixture-")
        || bduss.starts_with("fixture_")
}

fn read_desktop_bridge_secret_hash() -> Option<[u8; 32]> {
    let raw = std::env::var("TIEBA_PRIME_DESKTOP_BRIDGE_SECRET").ok()?;
    let trimmed = raw.trim();
    if trimmed.len() < DESKTOP_BRIDGE_SECRET_MIN_LEN {
        return None;
    }
    Some(hash_secret(trimmed))
}

/// 判断列表页摘要是否可能被截断（长文或带省略号），用于克制地触发 1F 正文补拉。
pub(crate) fn looks_like_truncated_snippet(snippet: &str) -> bool {
    let trimmed = snippet.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed.ends_with("...") || trimmed.ends_with('…') || trimmed.chars().count() >= 45
}

/// 返回东八区（中国标准时间 UTC+8）当前 `HH:MM` 字符串，用于免打扰时段判断。
pub fn china_now_hhmm() -> String {
    let offset = FixedOffset::east_opt(8 * 3600).expect("UTC+8 fixed offset is valid");
    Utc::now().with_timezone(&offset).format("%H:%M").to_string()
}


/// 计量型模型客户端包装器：透传请求并记录 Prompt Cache 命中与每日 Token 用量。
struct MeteredLlmClient {
    inner: Arc<UniversalLlmClient>,
    budget: Arc<TokenBudgetTracker>,
}

#[async_trait]
impl LlmClient for MeteredLlmClient {
    async fn complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        let resp = self.inner.complete(provider, messages, tools).await?;
        self.budget.record_usage_with_cache(&resp.usage, Utc::now());
        Ok(resp)
    }

    async fn stream_complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>
    {
        let stream = self.inner.stream_complete(provider, messages, tools).await?;
        let budget = self.budget.clone();
        let wrapped = stream.map(move |chunk_res| {
            if let Ok(chunk) = &chunk_res
                && let Some(usage) = &chunk.usage
            {
                budget.record_usage_with_cache(usage, Utc::now());
            }
            chunk_res
        });
        Ok(Box::pin(wrapped))
    }
}

/// 基于 `RoutedLlmClient` 的角色路由适配器：自动完成主备容灾切换与预算预扣/结算。
struct RoleRoutedLlmAdapter {
    routed: Arc<RoutedLlmClient>,
    role: String,
}

#[async_trait]
impl LlmClient for RoleRoutedLlmAdapter {
    async fn complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        self.routed
            .complete_for_role_as(&self.role, provider, messages, tools)
            .await
    }

    async fn stream_complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>
    {
        self.routed
            .stream_complete_for_role_as(&self.role, provider, messages, tools)
            .await
    }
}

/// 用量账本与数据库的同步进度：`last` 是双方上次一致时的当日总数
#[derive(Default)]
struct UsageSync {
    last: DailyUsageSnapshot,
}

/// 批量回放的并发与冷却闸门（按贴吧）
#[derive(Default)]
pub struct ReplayGate {
    in_flight: HashSet<i64>,
    last_started: Option<HashMap<i64, DateTime<Utc>>>,
}

/// 登录后自动导入贴吧的结果
#[derive(Debug, Clone, Default, Serialize)]
pub struct ForumSyncReport {
    /// 账号关注的贴吧总数
    pub followed: usize,
    /// 本次新加入的贴吧数
    pub imported: usize,
    /// 确认有吧务身份的贴吧数
    pub managed: usize,
    /// 身份核对失败、保留原状的贴吧数
    pub unverified: usize,
}

/// 单条循封任务的执行结果
pub enum LoopBanRun {
    Executed(Box<LoopBanTask>),
    /// 已被其他进程领取、尚未到期或已停用
    Skipped,
}

/// 回放进行中的凭证；无论成功、失败还是连接断开，释放后同吧才能再次回放
pub struct ReplayPermit {
    fid: i64,
    gate: Arc<Mutex<ReplayGate>>,
}

impl Drop for ReplayPermit {
    fn drop(&mut self) {
        let fid = self.fid;
        if let Ok(mut gate) = self.gate.try_lock() {
            gate.in_flight.remove(&fid);
            return;
        }
        let gate = self.gate.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                gate.lock().await.in_flight.remove(&fid);
            });
        }
    }
}

fn usage_delta(newer: &DailyUsageSnapshot, older: &DailyUsageSnapshot) -> DailyUsageSnapshot {
    DailyUsageSnapshot {
        date: newer.date.clone(),
        used_tokens: newer.used_tokens.saturating_sub(older.used_tokens),
        prompt_tokens: newer.prompt_tokens.saturating_sub(older.prompt_tokens),
        cached_input_tokens: newer
            .cached_input_tokens
            .saturating_sub(older.cached_input_tokens),
        cache_creation_tokens: newer
            .cache_creation_tokens
            .saturating_sub(older.cache_creation_tokens),
        completion_tokens: newer
            .completion_tokens
            .saturating_sub(older.completion_tokens),
    }
}

fn usage_is_zero(u: &DailyUsageSnapshot) -> bool {
    u.used_tokens == 0
        && u.prompt_tokens == 0
        && u.cached_input_tokens == 0
        && u.cache_creation_tokens == 0
        && u.completion_tokens == 0
}

/// 保存方案前检查其中的正则：写错或过于复杂时直接告知，而不是留到巡检时静默失效
pub fn validate_preset_regexes(preset: &RulePreset) -> std::result::Result<(), String> {
    const MAX_PATTERNS: usize = 50;
    let patterns = &preset.quick_condition.regex_patterns;
    if patterns.len() > MAX_PATTERNS {
        return Err(format!("单个方案最多 {MAX_PATTERNS} 条正则"));
    }
    for pattern in patterns.iter().filter(|p| !p.trim().is_empty()) {
        tieba_prime_engine::validate_user_regex(pattern)
            .map_err(|e| format!("方案「{}」中的正则无法使用：{e}", preset.name))?;
    }
    Ok(())
}


#[derive(Clone)]
pub struct AppState {
    pub config: ServerConfig,
    /// 落盘资产目录（角色卡 PNG 等）；内存库与 PostgreSQL 且未指定目录时为 `None`
    pub data_dir: Option<std::path::PathBuf>,
    pub store: Store,
    pub tieba: Arc<dyn TiebaGateway>,
    pub read_cache: Arc<CachedTiebaGateway>,
    /// 主动浏览接口的短时热读缓存（20 秒）
    pub hot_reads: crate::hot_cache::HotReadCache,
    pub risk_breaker: Arc<AccountRiskBreaker>,
    pub rule_engine: Arc<RuleEngine>,
    pub llm_raw: Arc<UniversalLlmClient>,
    pub llm: Arc<dyn LlmClient>,
    llm_default: Arc<dyn LlmClient>,
    pub orchestrator: Arc<AssistantOrchestrator>,
    pub confirm_store: Arc<ConfirmStore>,
    pub breaker: Arc<CircuitBreaker>,
    pub budget: Arc<TokenBudgetTracker>,
    pub provider_health: Arc<ProviderHealthRegistry>,
    pub notifier: Arc<NotificationDispatcher>,
    pub ws: WsHub,
    pub auth: AuthManager,
    pub test_guard_active: bool,
    pub(crate) test_guard_override: Option<TestWriteGuard>,
    pub loop_ban_notify: Arc<Notify>,
    pub thread_bump_notify: Arc<Notify>,
    pub bump_write_limiter: crate::bump::BumpWriteLimiter,
    pub patrol_notify: Arc<Notify>,
    pub patrol_paused: Arc<AtomicBool>,
    pub loop_ban_in_flight: Arc<Mutex<HashSet<String>>>,
    pub active_batch_jobs: Arc<std::sync::Mutex<HashSet<String>>>,
    pub cancelled_batch_jobs: Arc<std::sync::Mutex<HashSet<String>>>,
    pub assistant_permissions: Arc<std::sync::RwLock<AssistantPermissions>>,
    pub started_at: DateTime<Utc>,
    /// 本进程是否已核对过内置红莉栖世界书版本
    pub(crate) kurisu_upgrade_checked: Arc<AtomicBool>,
    /// 「验一下」与批量回放专用的结论缓存，不与真实巡检互相挤占
    pub replay_cache: Arc<DecisionFingerprintCache>,
    replay_gate: Arc<Mutex<ReplayGate>>,
    usage_sync: Arc<Mutex<UsageSync>>,
    usage_persisted: Arc<AtomicBool>,
    /// 桌面端单向凭据预注入密钥的 SHA-256 摘要（永不保留或打印明文）
    pub desktop_bridge_secret_hash: Option<[u8; 32]>,
    pub locate_pid_cache: Arc<LocatePidCache>,
    pub moderation_reminders_cache: Arc<ModerationRemindersCache>,
    pub batch_plans: crate::ops::BatchPlanStore,
    pub archive_queue: crate::ops::ArchiveQueue,
    pub user_card_cache: crate::ops::UserCardCache,
    /// 封禁名单头像补查缓存（百度网页端名单不下发 `portrait`）
    pub ban_portraits: crate::ban_portraits::BanPortraitCache,
    pub user_dossier_cache: crate::ops::UserDossierCache,
    pub official_notices_cache: crate::ops::OfficialNoticesCache,
    pub user_search_cache: crate::ops::UserSearchCache,
    pub private_contacts_cache: crate::ops::PrivateContactsCache,
    pub sync_in_flight: crate::ops::SyncInFlight,
    pub patrol_in_flight: crate::ops::InFlightSet<i64>,
    pub sign_in_flight: crate::ops::InFlightSet<String>,
    radar_dedup: Arc<std::sync::Mutex<HashMap<(i64, i64), Instant>>>,
    pub qr_scanner: tieba_prime_engine::QrScanService,
    pub author_floor_window: Arc<Mutex<tieba_prime_engine::AuthorFloorWindow>>,
    persisted_breaker_count: Arc<std::sync::atomic::AtomicU32>,
    /// Round 9 性能点 6：低等级非吧务贴吧 24h 核对冷却表（`(account_id, fid) -> next_check_after`）
    mod_check_cooldown: ModCheckCooldownMap,
}

type ModCheckCooldownMap = Arc<Mutex<HashMap<(String, i64), DateTime<Utc>>>>;

/// 统一归一化 Tieba portrait（去除首尾空白及 `?t=...` 缓存参数）。
pub(crate) fn normalize_portrait(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .split('?')
        .next()
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

/// 统一判定用户本地备注是否命中白名单（兼容布尔 `is_whitelisted` 与 `"白名单"` 标签）。
pub(crate) fn is_whitelisted_note(note: &UserLocalNote) -> bool {
    note.is_whitelisted || note.tags.iter().any(|t| t.trim() == "白名单")
}

/// 安全解析上游 Unix 秒级时间戳；仅当 `ts > 0` 时调用 `from_timestamp`，杜绝落库 `1970-01-01`。
pub(crate) fn timestamp_or_now(ts: i64) -> DateTime<Utc> {
    if ts > 0 {
        DateTime::from_timestamp(ts, 0).unwrap_or_else(Utc::now)
    } else {
        Utc::now()
    }
}

/// 校验循封/批封参数上下界并安全计算下一轮执行时间（杜绝 `Duration::hours` 溢出 panic）。
pub(crate) fn validate_ban_schedule_params(
    day_raw: Option<i64>,
    interval_hours_raw: Option<i64>,
    total_rounds_raw: Option<i64>,
    default_day: i64,
    default_interval_hours: i64,
) -> Result<(u32, u32, Option<u32>)> {
    let day = u32::try_from(day_raw.unwrap_or(default_day))
        .ok()
        .filter(|d| (1..=90).contains(d))
        .ok_or_else(|| anyhow!("封禁天数必须在 1 至 90 天之间"))?;
    let interval_hours = u32::try_from(interval_hours_raw.unwrap_or(default_interval_hours))
        .ok()
        .filter(|h| (1..=8760).contains(h))
        .ok_or_else(|| anyhow!("间隔小时数必须在 1 至 8760 之间"))?;
    let total_rounds = match total_rounds_raw {
        None => None,
        Some(v) => Some(
            u32::try_from(v)
                .ok()
                .filter(|r| (1..=1000).contains(r))
                .ok_or_else(|| anyhow!("总轮次必须在 1 至 1000 之间"))?,
        ),
    };
    Ok((day, interval_hours, total_rounds))
}

pub(crate) fn checked_next_run_at(now: DateTime<Utc>, interval_hours: u32) -> Result<DateTime<Utc>> {
    if !(1..=8760).contains(&interval_hours) {
        return Err(anyhow!("间隔小时数必须在 1 至 8760 之间"));
    }
    now.checked_add_signed(chrono::Duration::hours(i64::from(interval_hours)))
        .ok_or_else(|| anyhow!("下次执行时间计算溢出"))
}


#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct PatrolRunSummary {
    pub fid: i64,
    pub fname: String,
    pub scanned: u32,
    pub scanned_replies: u32,
    pub scanned_images: u32,
    pub cache_hits: u32,
    pub llm_calls: u32,
    pub skipped_seen: u32,
    pub review_added: u32,
    pub auto_executed: u32,
    pub dry_run_matched: u32,
    pub circuit_tripped: u32,
    pub radar_alerts: u32,
    pub duration_ms: u64,
}


impl AppState {
    pub async fn record_audit(
        &self,
        actor: &str,
        action: &str,
        target: &str,
        ok: bool,
        detail: &str,
    ) {
        let ev = AuditEvent {
            id: Uuid::new_v4().to_string(),
            actor: actor.to_string(),
            action: action.to_string(),
            target: target.to_string(),
            ok,
            detail: detail.to_string(),
            created_at: Utc::now(),
        };
        let _ = self.store.append_audit_event(&ev).await;
        self.ws.publish(WsEvent::AuditRecorded {
            action: ev.action,
            target: ev.target,
            ok: ev.ok,
        });
    }

    pub fn is_patrol_paused(&self) -> bool {
        self.patrol_paused.load(Ordering::Relaxed)
    }

    pub async fn set_patrol_paused(&self, paused: bool) -> Result<()> {
        self.patrol_paused.store(paused, Ordering::Relaxed);
        self.store
            .set_system_setting("patrol_paused", &Value::Bool(paused))
            .await?;
        Ok(())
    }

    pub fn set_assistant_permissions(&self, perms: AssistantPermissions) {
        if let Ok(mut guard) = self.assistant_permissions.write() {
            *guard = perms;
        }
    }

    /// 热读缓存版本戳：贴吧写操作、切换账号或浏览设置变更后都会改变。
    pub fn hot_read_stamp(&self) -> crate::hot_cache::HotStamp {
        (self.read_cache.content_version(), self.store.browse_revision())
    }


    pub(crate) fn effective_test_guard(&self) -> TestWriteGuard {
        self.test_guard_override
            .clone()
            .unwrap_or_else(TestWriteGuard::from_env)
    }

}

fn default_loop_interval(day: u32) -> u32 {
    if day >= 90 {
        2112
    } else if day >= 30 {
        696
    } else if day >= 10 {
        216
    } else if day >= 3 {
        66
    } else {
        22
    }
}

/// CR-30: 闭集巡检自动动作解析，严禁子串匹配放行未知或组合越权指令
/// 将规则/巡检内部动作标识格式化为面向用户的自然中文说明（R2-03）
pub fn format_action_label(action: &str) -> &str {
    match action.trim() {
        "dry_run_match" => "仅试跑命中，未实际处置",
        "review" | "send_to_review" | "queue_review" => "转入人工复核",
        "delete" | "delete_only" | "delete_post" => "删除内容",
        "block" | "ban" | "block_user" | "block_only" => "封禁用户",
        "delete_and_block" | "delete+block" | "ban_and_delete" => "删帖并封禁",
        "add_loop_ban" | "loop_ban" => "加入循环封禁",
        "pass" | "allow" | "ignore" | "skip" | "none" | "" => "放行，无需处置",
        other => other,
    }
}

pub fn parse_patrol_action(action: &str) -> (bool, bool) {
    match action.trim().to_ascii_lowercase().as_str() {
        "delete" | "del" | "delete_thread" | "delete_post" | "delete_only" | "auto_delete"
        | "delete_and_review" => (true, false),
        "block" | "ban" | "block_user" | "block_only" | "auto_block" | "add_loop_ban"
        | "loop_ban" => (false, true),
        "delete_and_block" | "delete+block" | "ban_and_delete" | "auto_delete_and_block" => {
            (true, true)
        }
        _ => (false, false),
    }
}

