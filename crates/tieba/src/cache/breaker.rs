use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedBreakerEntry {
    pub key: String,
    pub cooldown_until_unix_ms: i64,
    pub backoff_level: u32,
}

/// 连续命中 3 次限流/验证错误后，将对应账号标记为冷却状态，
/// 冷却窗口按 `60s -> 180s -> 600s` 指数递增并叠加轻度正向抖动。
pub struct AccountRiskBreaker {
    threshold: u32,
    cooldown_steps: Vec<Duration>,
    reset_window: Duration,
    jitter_ratio: f64,
    nonce: AtomicU64,
    accounts: Mutex<HashMap<String, AccountRiskState>>,
}

struct AccountRiskState {
    consecutive_risks: u32,
    last_risk_at: Option<Instant>,
    cooldown_until: Option<Instant>,
    backoff_level: u32,
}

impl Default for AccountRiskBreaker {
    fn default() -> Self {
        Self::new()
    }
}

impl AccountRiskBreaker {
    /// 创建默认熔断器（阈值 3 次，冷却阶梯 60s -> 180s -> 600s，叠加最多 10% 正向抖动）。
    pub fn new() -> Self {
        Self::with_policy(
            3,
            vec![
                Duration::from_secs(60),
                Duration::from_secs(180),
                Duration::from_secs(600),
            ],
            Duration::from_secs(900),
            0.10,
        )
    }

    /// 以自定义阈值、退避阶梯、安静重置窗口与抖动比例创建熔断器。
    pub fn with_policy(
        threshold: u32,
        cooldown_steps: Vec<Duration>,
        reset_window: Duration,
        jitter_ratio: f64,
    ) -> Self {
        let steps = if cooldown_steps.is_empty() {
            vec![
                Duration::from_secs(60),
                Duration::from_secs(180),
                Duration::from_secs(600),
            ]
        } else {
            cooldown_steps
        };
        Self {
            threshold: threshold.max(1),
            cooldown_steps: steps,
            reset_window,
            jitter_ratio: jitter_ratio.clamp(0.0, 1.0),
            nonce: AtomicU64::new(0),
            accounts: Mutex::new(HashMap::new()),
        }
    }

    /// 判断指定账号当前是否处于风控冷却窗口内。
    pub fn is_cooling_down(&self, account_id: &str) -> bool {
        self.remaining_cooldown(account_id).is_some()
    }

    /// 返回指定账号当前剩余冷却时长；未冷却返回 `None`。
    pub fn remaining_cooldown(&self, account_id: &str) -> Option<Duration> {
        let now = Instant::now();
        let mut guard = lock_unpoisoned(&self.accounts);
        let state = guard.get_mut(account_id)?;
        match state.cooldown_until {
            Some(until) if now < until => Some(until - now),
            Some(_) => {
                state.cooldown_until = None;
                None
            }
            None => None,
        }
    }

    /// 记录一次限流或风控命中。若本次触发或延长冷却，则返回实际冷却时长。
    pub fn record_risk(&self, account_id: &str) -> Option<Duration> {
        let now = Instant::now();
        let mut guard = lock_unpoisoned(&self.accounts);
        let state = guard
            .entry(account_id.to_string())
            .or_insert(AccountRiskState {
                consecutive_risks: 0,
                last_risk_at: None,
                cooldown_until: None,
                backoff_level: 0,
            });

        // 若已脱离冷却且距上次风险超过重置窗口，清空历史计数与退避阶梯。
        let cooling_down = state.cooldown_until.is_some_and(|until| now < until);
        if !cooling_down
            && state
                .last_risk_at
                .is_some_and(|last| now.duration_since(last) >= self.reset_window)
        {
            state.consecutive_risks = 0;
            state.backoff_level = 0;
        }

        state.consecutive_risks = state.consecutive_risks.saturating_add(1);
        state.last_risk_at = Some(now);

        if state.consecutive_risks < self.threshold {
            return None;
        }

        let step_idx = (state.backoff_level as usize).min(self.cooldown_steps.len() - 1);
        let base = self.cooldown_steps[step_idx];
        let cooldown = self.apply_jitter(account_id, base, state.backoff_level);
        state.backoff_level = state.backoff_level.saturating_add(1);
        state.cooldown_until = Some(now + cooldown);
        Some(cooldown)
    }

    /// 记录一次正常成功请求，立刻重置该账号的风险计数与冷却状态。
    pub fn record_success(&self, account_id: &str) {
        let mut guard = lock_unpoisoned(&self.accounts);
        guard.remove(account_id);
    }

    /// 导出尚未过期的冷却状态，供服务端跨重启持久化（仅含调用方传入的键）
    pub fn export_cooldowns(&self) -> Vec<PersistedBreakerEntry> {
        let now_instant = Instant::now();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut guard = lock_unpoisoned(&self.accounts);
        let mut out = Vec::new();
        guard.retain(|key, st| {
            let Some(until) = st.cooldown_until else {
                return true;
            };
            if until <= now_instant {
                st.cooldown_until = None;
                return st
                    .last_risk_at
                    .is_some_and(|t| now_instant.saturating_duration_since(t) <= self.reset_window);
            }
            let remaining_ms = until.duration_since(now_instant).as_millis() as i64;
            out.push(PersistedBreakerEntry {
                key: key.clone(),
                cooldown_until_unix_ms: now_ms.saturating_add(remaining_ms),
                backoff_level: st.backoff_level,
            });
            true
        });
        out
    }

    /// 启动时恢复尚未过期的冷却状态，自动丢弃已过期条目
    pub fn restore_cooldowns(&self, entries: &[PersistedBreakerEntry]) {
        let now_instant = Instant::now();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut guard = lock_unpoisoned(&self.accounts);
        for entry in entries {
            let remaining_ms = entry.cooldown_until_unix_ms - now_ms;
            if entry.key.is_empty() || remaining_ms <= 0 {
                continue;
            }
            let remaining = Duration::from_millis(remaining_ms as u64);
            let until = now_instant + remaining;
            let state = guard.entry(entry.key.clone()).or_insert(AccountRiskState {
                consecutive_risks: self.threshold,
                last_risk_at: Some(now_instant),
                cooldown_until: None,
                backoff_level: 0,
            });
            if state.cooldown_until.is_none_or(|cur| until > cur) {
                state.cooldown_until = Some(until);
                state.backoff_level = state.backoff_level.max(entry.backoff_level);
                state.consecutive_risks = state.consecutive_risks.max(self.threshold);
                state.last_risk_at = Some(now_instant);
            }
        }
    }

    fn apply_jitter(&self, account_id: &str, base: Duration, level: u32) -> Duration {
        if self.jitter_ratio <= 0.0 || base.is_zero() {
            return base;
        }
        let max_jitter_ms = (base.as_millis() as f64 * self.jitter_ratio) as u64;
        if max_jitter_ms == 0 {
            return base;
        }
        let seq = self.nonce.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64)
            .unwrap_or(0);
        let mut hasher = Sha256::new();
        hasher.update(b"tbprime-jitter-v1:");
        hasher.update(account_id.as_bytes());
        hasher.update(level.to_le_bytes());
        hasher.update(seq.to_le_bytes());
        hasher.update(nanos.to_le_bytes());
        let digest = hasher.finalize();
        let sample = u64::from_le_bytes([
            digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
        ]);
        let jitter_ms = sample % (max_jitter_ms + 1);
        base + Duration::from_millis(jitter_ms)
    }
}

