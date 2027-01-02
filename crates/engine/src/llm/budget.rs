//! Token 预算预占结算跟踪器（含缓存命中指标统计）

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{DateTime, FixedOffset, NaiveDate, Utc};

use crate::EngineError;
use crate::rules::estimate_tokens;

use super::discovery::{is_retryable_reqwest_error, is_retryable_status};
use super::{CacheMetricsSnapshot, LlmMessage, LlmToolDef, LlmUsage, lock_unpoisoned};

#[derive(Debug)]
struct BudgetState {
    date: NaiveDate,
    used: u64,
    reserved: u64,
    prompt_tokens: u64,
    cached_input_tokens: u64,
    cache_creation_tokens: u64,
    completion_tokens: u64,
    next_reservation_id: u64,
    reservations: HashMap<u64, u64>,
}

/// 原子预算预占票据（结算或释放时使用）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetReservation {
    id: u64,
    date: NaiveDate,
    pub(super) amount: u64,
}

/// 按 UTC 自然日统计的模型用量预算跟踪器（支持并发安全的预占 -> 结算 / 释放与缓存命中统计）
#[derive(Debug)]
pub struct TokenBudgetTracker {
    state: Mutex<BudgetState>,
    usage_changed: tokio::sync::Notify,
}

impl Default for TokenBudgetTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenBudgetTracker {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(BudgetState {
                // 由首次读写推进到真实日期；此后日期只允许前进
                date: NaiveDate::MIN,
                used: 0,
                reserved: 0,
                prompt_tokens: 0,
                cached_input_tokens: 0,
                cache_creation_tokens: 0,
                completion_tokens: 0,
                next_reservation_id: 1,
                reservations: HashMap::new(),
            }),
            usage_changed: tokio::sync::Notify::new(),
        }
    }

    /// 等待下一次用量变化，供持久化任务使用（未被等待时会保留一次通知）
    pub async fn usage_changed(&self) {
        self.usage_changed.notified().await;
    }

    /// 按北京时间（UTC+8）自然日切日；日期只前进不后退，避免跨零点结束的旧请求回拨账本
    fn quota_date(now: DateTime<Utc>) -> NaiveDate {
        let beijing = FixedOffset::east_opt(8 * 3600).expect("valid UTC+8 offset");
        now.with_timezone(&beijing).date_naive()
    }

    /// 日期只前进不后退：跨零点才结束的旧请求不得把账本拨回昨天并清空今日用量
    fn roll_date(state: &mut BudgetState, now: DateTime<Utc>) {
        let today = Self::quota_date(now);
        if today > state.date {
            state.date = today;
            state.used = 0;
            state.reserved = 0;
            state.prompt_tokens = 0;
            state.cached_input_tokens = 0;
            state.cache_creation_tokens = 0;
            state.completion_tokens = 0;
            state.reservations.clear();
        }
    }

    pub fn check_budget(
        &self,
        daily_limit: Option<u64>,
        now: DateTime<Utc>,
    ) -> Result<(), EngineError> {
        let Some(limit) = daily_limit else {
            return Ok(());
        };
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        let effective = state.used.saturating_add(state.reserved);
        if effective >= limit {
            return Err(EngineError::BudgetExceeded {
                used: effective,
                limit,
            });
        }
        Ok(())
    }

    /// 原子检查并预占 `estimated_tokens`，避免并发请求同时穿透日预算上限
    pub fn try_reserve(
        &self,
        estimated_tokens: u64,
        daily_limit: Option<u64>,
        now: DateTime<Utc>,
    ) -> Result<BudgetReservation, EngineError> {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        let effective = state.used.saturating_add(state.reserved);
        if let Some(limit) = daily_limit
            && (effective >= limit || effective.saturating_add(estimated_tokens) > limit)
        {
            return Err(EngineError::BudgetExceeded {
                used: effective,
                limit,
            });
        }
        let id = state.next_reservation_id;
        state.next_reservation_id = state.next_reservation_id.saturating_add(1);
        state.reserved = state.reserved.saturating_add(estimated_tokens);
        state.reservations.insert(id, estimated_tokens);
        Ok(BudgetReservation {
            id,
            date: state.date,
            amount: estimated_tokens,
        })
    }

    /// 将预占票据按真实消耗量结算
    pub fn settle_reservation(&self, reservation: BudgetReservation, actual_tokens: u64, now: DateTime<Utc>) {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        if state.date == reservation.date
            && let Some(held) = state.reservations.remove(&reservation.id)
        {
            state.reserved = state.reserved.saturating_sub(held);
        }
        state.used = state.used.saturating_add(actual_tokens);
        drop(state);
        self.usage_changed.notify_one();
    }

    /// 调用失败时释放预占额度
    pub fn release_reservation(&self, reservation: BudgetReservation, now: DateTime<Utc>) {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        if state.date == reservation.date
            && let Some(held) = state.reservations.remove(&reservation.id)
        {
            state.reserved = state.reserved.saturating_sub(held);
        }
    }

    pub fn record_usage(&self, tokens: u64, now: DateTime<Utc>) {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        state.used = state.used.saturating_add(tokens);
        drop(state);
        self.usage_changed.notify_one();
    }

    /// 记录完整用量及提示词缓存明细（同步累加今日总消耗 `used`）
    pub fn record_usage_with_cache(&self, usage: &LlmUsage, now: DateTime<Utc>) {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        state.used = state.used.saturating_add(usage.total_tokens);
        state.prompt_tokens = state.prompt_tokens.saturating_add(usage.prompt_tokens);
        state.cached_input_tokens = state
            .cached_input_tokens
            .saturating_add(usage.cached_input_tokens);
        state.cache_creation_tokens = state
            .cache_creation_tokens
            .saturating_add(usage.cache_creation_tokens);
        state.completion_tokens = state
            .completion_tokens
            .saturating_add(usage.completion_tokens);
        drop(state);
        self.usage_changed.notify_one();
    }

    /// 将预占票据按完整 `LlmUsage` 结算并累加缓存命中统计
    pub fn settle_reservation_with_usage(
        &self,
        reservation: BudgetReservation,
        usage: &LlmUsage,
        now: DateTime<Utc>,
    ) {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        if state.date == reservation.date
            && let Some(held) = state.reservations.remove(&reservation.id)
        {
            state.reserved = state.reserved.saturating_sub(held);
        }
        state.used = state.used.saturating_add(usage.total_tokens);
        state.prompt_tokens = state.prompt_tokens.saturating_add(usage.prompt_tokens);
        state.cached_input_tokens = state
            .cached_input_tokens
            .saturating_add(usage.cached_input_tokens);
        state.cache_creation_tokens = state
            .cache_creation_tokens
            .saturating_add(usage.cache_creation_tokens);
        state.completion_tokens = state
            .completion_tokens
            .saturating_add(usage.completion_tokens);
        drop(state);
        self.usage_changed.notify_one();
    }

    /// 返回当日累计提示词缓存命中统计快照
    pub fn cache_snapshot(&self, now: DateTime<Utc>) -> CacheMetricsSnapshot {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        let prompt_cache_hit_rate = if state.prompt_tokens > 0 {
            state.cached_input_tokens as f64 / state.prompt_tokens as f64
        } else {
            0.0
        };
        CacheMetricsSnapshot {
            prompt_tokens: state.prompt_tokens,
            cached_input_tokens: state.cached_input_tokens,
            cache_creation_tokens: state.cache_creation_tokens,
            completion_tokens: state.completion_tokens,
            prompt_cache_hit_rate,
        }
    }

    pub fn used_today(&self, now: DateTime<Utc>) -> u64 {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        state.used
    }

    pub fn reserved_today(&self, now: DateTime<Utc>) -> u64 {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        state.reserved
    }

    /// 导出当日累计用量与提示词缓存明细快照，供持久化存储
    pub fn export_daily_snapshot(&self) -> tieba_prime_domain::DailyUsageSnapshot {
        self.export_daily_snapshot_at(Utc::now())
    }

    /// 按指定时间戳导出当日累计用量快照（便于跨日滚动测试）
    pub fn export_daily_snapshot_at(
        &self,
        now: DateTime<Utc>,
    ) -> tieba_prime_domain::DailyUsageSnapshot {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        tieba_prime_domain::DailyUsageSnapshot {
            date: state.date.format("%Y-%m-%d").to_string(),
            used_tokens: state.used,
            prompt_tokens: state.prompt_tokens,
            cached_input_tokens: state.cached_input_tokens,
            cache_creation_tokens: state.cache_creation_tokens,
            completion_tokens: state.completion_tokens,
        }
    }

    /// 从持久化快照恢复今日用量与提示词缓存明细（过期或无效日期快照会被自动忽略）。
    /// 逐项取较大值，已经记到内存里的用量不会被较旧的快照减少。
    pub fn hydrate_daily_snapshot(&self, snap: tieba_prime_domain::DailyUsageSnapshot) {
        let _ = self.hydrate_daily_snapshot_at(snap, Utc::now());
    }

    /// 按指定时间戳恢复当日快照；仅当快照日期匹配当前 UTC 自然日时生效并返回 `true`
    pub fn hydrate_daily_snapshot_at(
        &self,
        snap: tieba_prime_domain::DailyUsageSnapshot,
        now: DateTime<Utc>,
    ) -> bool {
        let mut state = lock_unpoisoned(&self.state);
        Self::roll_date(&mut state, now);
        let Ok(snap_date) = NaiveDate::parse_from_str(snap.date.trim(), "%Y-%m-%d") else {
            return false;
        };
        if snap_date != state.date {
            return false;
        }
        state.used = state.used.max(snap.used_tokens);
        state.prompt_tokens = state.prompt_tokens.max(snap.prompt_tokens);
        state.cached_input_tokens = state.cached_input_tokens.max(snap.cached_input_tokens);
        state.cache_creation_tokens = state.cache_creation_tokens.max(snap.cache_creation_tokens);
        state.completion_tokens = state.completion_tokens.max(snap.completion_tokens);
        true
    }

    /// 并入其他进程（例如定时唤醒任务）当天写入数据库的用量增量；日期不是当前账期时忽略
    pub fn add_external_usage(&self, delta: &tieba_prime_domain::DailyUsageSnapshot) -> bool {
        let mut state = lock_unpoisoned(&self.state);
        if state.date.format("%Y-%m-%d").to_string() != delta.date {
            return false;
        }
        state.used = state.used.saturating_add(delta.used_tokens);
        state.prompt_tokens = state.prompt_tokens.saturating_add(delta.prompt_tokens);
        state.cached_input_tokens = state
            .cached_input_tokens
            .saturating_add(delta.cached_input_tokens);
        state.cache_creation_tokens = state
            .cache_creation_tokens
            .saturating_add(delta.cache_creation_tokens);
        state.completion_tokens = state
            .completion_tokens
            .saturating_add(delta.completion_tokens);
        true
    }
}

pub(super) fn estimate_request_tokens(messages: &[LlmMessage], tools: &[LlmToolDef]) -> u64 {
    let mut total: u64 = 0;
    for m in messages {
        total = total.saturating_add(u64::from(estimate_tokens(&m.content)));
        for tc in &m.tool_calls {
            total = total.saturating_add(u64::from(estimate_tokens(&tc.arguments.to_string())));
        }
    }
    for t in tools {
        total = total.saturating_add(u64::from(estimate_tokens(&t.name)));
        total = total.saturating_add(u64::from(estimate_tokens(&t.description)));
    }
    total.max(1)
}

pub(super) const COOLDOWN_FAILURE_THRESHOLD: u32 = 3;
pub(super) const COOLDOWN_DURATION_SECS: i64 = 60;

#[derive(Debug, Clone)]
pub(super) struct CooldownEntry {
    pub(super) consecutive_failures: u32,
    pub(super) cooldown_until: Option<DateTime<Utc>>,
}

pub(super) fn is_transient_engine_error(err: &EngineError) -> bool {
    match err {
        EngineError::Http(req_err) => {
            is_retryable_reqwest_error(req_err)
                || req_err.status().is_some_and(is_retryable_status)
        }
        // 请求超出上下文是请求自身的问题，不代表模型服务不健康
        EngineError::Llm(msg) if crate::assistant::is_context_length_exceeded_error(msg) => false,
        EngineError::Llm(msg) => {
            let lower = msg.to_ascii_lowercase();
            const TRANSIENT_PHRASES: &[&str] = &[
                "请求超时",
                "无法连接",
                "网络请求失败",
                "timed out",
                "timeout",
                "connection",
                "rate limit",
                "overloaded",
                "service unavailable",
                "bad gateway",
                "gateway timeout",
                "primary down",
            ];
            if TRANSIENT_PHRASES.iter().any(|p| lower.contains(p)) {
                return true;
            }
            const CODES: &[&str] = &["408", "429", "500", "502", "503", "504", "529"];
            msg.split(|c: char| !c.is_ascii_digit())
                .any(|tok| CODES.contains(&tok))
        }
        _ => false,
    }
}

