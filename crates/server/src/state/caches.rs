//! Hot caches, moderation reminders, circuit breaker persistence, notifications, usage & LLM routing.

use super::*;

pub(super) const LOCATE_PID_HIT_TTL: StdDuration = StdDuration::from_secs(60);
pub(super) const LOCATE_PID_MISS_TTL: StdDuration = StdDuration::from_secs(15);
pub(super) const LOCATE_PID_MAX_ENTRIES: usize = 1024;
pub(super) const LOCATE_PID_CONCURRENCY: usize = 4;
pub(super) const REMINDERS_POSITIVE_TTL: StdDuration = StdDuration::from_secs(120);
pub(super) const REMINDERS_NEGATIVE_TTL: StdDuration = StdDuration::from_secs(180);
pub(super) const REMINDERS_MAX_FORUMS: usize = 10;
pub(super) const REMINDERS_CONCURRENCY: usize = 2;
pub(super) const REMINDERS_APPEAL_PAGE_SIZE: usize = 50;

type LocatePidKey = (String, i64, bool, i64);
type LocatePidVal = (Option<u32>, Instant);

#[derive(Default)]
struct LocatePidCacheInner {
    entries: HashMap<LocatePidKey, LocatePidVal>,
}

/// 帖子楼层定位缓存（按账号隔离 + 有界容量 + 命中/未命中分离 TTL + 并发上限信号量）
pub struct LocatePidCache {
    inner: Mutex<LocatePidCacheInner>,
    semaphore: Arc<Semaphore>,
}

impl Default for LocatePidCache {
    fn default() -> Self {
        Self {
            inner: Mutex::new(LocatePidCacheInner::default()),
            semaphore: Arc::new(Semaphore::new(LOCATE_PID_CONCURRENCY)),
        }
    }
}

impl LocatePidCache {
    pub async fn get(&self, tid: i64, lz_only: bool, target_pid: i64) -> Option<Option<u32>> {
        self.get_for_account("", tid, lz_only, target_pid).await
    }

    pub async fn get_for_account(
        &self,
        account_id: &str,
        tid: i64,
        lz_only: bool,
        target_pid: i64,
    ) -> Option<Option<u32>> {
        let now = Instant::now();
        let mut guard = self.inner.lock().await;
        let key = (account_id.to_string(), tid, lz_only, target_pid);
        if let Some(&(page, exp)) = guard.entries.get(&key) {
            if exp > now {
                return Some(page);
            }
            guard.entries.remove(&key);
        }
        None
    }

    pub async fn put(&self, tid: i64, lz_only: bool, target_pid: i64, page: Option<u32>) {
        self.put_for_account("", tid, lz_only, target_pid, page)
            .await;
    }

    pub async fn put_for_account(
        &self,
        account_id: &str,
        tid: i64,
        lz_only: bool,
        target_pid: i64,
        page: Option<u32>,
    ) {
        let now = Instant::now();
        let ttl = if page.is_some() {
            LOCATE_PID_HIT_TTL
        } else {
            LOCATE_PID_MISS_TTL
        };
        let mut guard = self.inner.lock().await;
        guard.entries.retain(|_, (_, exp)| *exp > now);
        if guard.entries.len() >= LOCATE_PID_MAX_ENTRIES
            && let Some(oldest_key) = guard
                .entries
                .iter()
                .min_by_key(|(_, (_, exp))| *exp)
                .map(|(k, _)| k.clone())
        {
            guard.entries.remove(&oldest_key);
        }
        guard.entries.insert(
            (account_id.to_string(), tid, lz_only, target_pid),
            (page, now + ttl),
        );
    }

    pub async fn clear(&self) {
        let mut guard = self.inner.lock().await;
        guard.entries.clear();
    }

    pub async fn acquire_scan_permit(&self) -> Result<tokio::sync::OwnedSemaphorePermit> {
        self.semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| anyhow!("楼层定位通道已关闭"))
    }
}

/// 官方吧务待办提醒聚合缓存（TTL + 失败负缓存 + 10s 强制刷新冷却 + 并发请求合并）
pub const REMINDERS_FORCE_REFRESH_COOLDOWN: StdDuration = StdDuration::from_secs(10);

struct RemindersCacheEntry {
    key: String,
    expires_at: Instant,
    refreshed_at: Instant,
    summary: ModerationRemindersSummary,
}

/// 官方吧务待办提醒聚合缓存（TTL + 失败负缓存 + 并发请求合并）
pub struct ModerationRemindersCache {
    entry: Mutex<Option<RemindersCacheEntry>>,
    in_flight: Mutex<()>,
}

impl Default for ModerationRemindersCache {
    fn default() -> Self {
        Self {
            entry: Mutex::new(None),
            in_flight: Mutex::new(()),
        }
    }
}

impl ModerationRemindersCache {
    pub async fn get(&self, key: &str) -> Option<ModerationRemindersSummary> {
        let now = Instant::now();
        let guard = self.entry.lock().await;
        guard.as_ref().and_then(|e| {
            if e.key == key && e.expires_at > now {
                let mut cached = e.summary.clone();
                cached.cached = true;
                Some(cached)
            } else {
                None
            }
        })
    }

    /// 10 秒最小强制刷新冷却：避免连续点刷新击穿上游。
    pub async fn get_if_cooling(&self, key: &str) -> Option<ModerationRemindersSummary> {
        let now = Instant::now();
        let guard = self.entry.lock().await;
        guard.as_ref().and_then(|e| {
            if e.key == key
                && now.saturating_duration_since(e.refreshed_at) < REMINDERS_FORCE_REFRESH_COOLDOWN
            {
                let mut cached = e.summary.clone();
                cached.cached = true;
                Some(cached)
            } else {
                None
            }
        })
    }

    pub async fn put(&self, key: String, summary: ModerationRemindersSummary) {
        let ttl = if summary.any_degraded {
            REMINDERS_NEGATIVE_TTL
        } else {
            REMINDERS_POSITIVE_TTL
        };
        let now = Instant::now();
        let mut guard = self.entry.lock().await;
        *guard = Some(RemindersCacheEntry {
            key,
            expires_at: now + ttl,
            refreshed_at: now,
            summary,
        });
    }

    pub fn invalidate(&self) {
        if let Ok(mut guard) = self.entry.try_lock() {
            *guard = None;
        }
    }

    pub async fn invalidate_async(&self) {
        let mut guard = self.entry.lock().await;
        *guard = None;
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct PersistedBreakersPayload {
    #[serde(default)]
    risk_breaker: Vec<PersistedBreakerEntry>,
    #[serde(default)]
    message_breaker: Vec<PersistedBreakerEntry>,
}

pub(super) fn risk_breaker_account_key(account_id: &str) -> String {
    format!("sha256:{}", hex::encode(hash_secret(account_id)))
}

pub struct BatchJobGuard {
    pub(super) set: Arc<std::sync::Mutex<HashSet<String>>>,
    pub(super) job_id: String,
}

impl Drop for BatchJobGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.set.lock() {
            guard.remove(&self.job_id);
        }
    }
}

impl AppState {
    /// 持久化当前尚未过期的风控与消息冷却记录（仅保存 SHA-256/摘要键，绝不写入明文凭据）
    pub async fn persist_breakers(&self) {
        let accounts = self.store.list_accounts().await.unwrap_or_default();
        let mut id_to_hash: HashMap<String, String> = HashMap::with_capacity(accounts.len());
        for a in accounts {
            id_to_hash.insert(a.id.clone(), risk_breaker_account_key(&a.id));
        }
        let risk_entries: Vec<PersistedBreakerEntry> = self
            .risk_breaker
            .export_cooldowns()
            .into_iter()
            .map(|mut e| {
                let mapped = id_to_hash
                    .get(&e.key)
                    .cloned()
                    .unwrap_or_else(|| risk_breaker_account_key(&e.key));
                e.key = mapped;
                e
            })
            .collect();
        let msg_entries = self.read_cache.export_message_cooldowns();
        let count = (risk_entries.len() + msg_entries.len()).min(u32::MAX as usize) as u32;
        let payload = PersistedBreakersPayload {
            risk_breaker: risk_entries,
            message_breaker: msg_entries,
        };
        if let Ok(val) = serde_json::to_value(&payload)
            && self
                .store
                .set_system_setting(BREAKER_STATE_KEY, &val)
                .await
                .is_ok()
        {
            self.persisted_breaker_count.store(count, Ordering::Relaxed);
        }
    }

    /// 启动时从 `system_settings` 恢复尚未过期的冷却状态
    pub async fn restore_breakers(&self) {
        let Ok(Some(val)) = self.store.get_system_setting(BREAKER_STATE_KEY).await else {
            return;
        };
        let Ok(payload) = serde_json::from_value::<PersistedBreakersPayload>(val) else {
            return;
        };
        let accounts = self.store.list_accounts().await.unwrap_or_default();
        let hash_to_id: HashMap<String, String> = accounts
            .into_iter()
            .map(|a| (risk_breaker_account_key(&a.id), a.id))
            .collect();
        let risk_entries: Vec<PersistedBreakerEntry> = payload
            .risk_breaker
            .into_iter()
            .filter_map(|mut e| {
                let real_id = hash_to_id.get(&e.key)?.clone();
                e.key = real_id;
                Some(e)
            })
            .collect();
        self.risk_breaker.restore_cooldowns(&risk_entries);
        self.read_cache
            .restore_message_cooldowns(&payload.message_breaker);
        let active_count = (self.risk_breaker.export_cooldowns().len()
            + self.read_cache.export_message_cooldowns().len())
        .min(u32::MAX as usize) as u32;
        self.persisted_breaker_count
            .store(active_count, Ordering::Relaxed);
    }

    /// 主动清空官方吧务待办提醒缓存
    pub fn invalidate_moderation_reminders(&self) {
        self.moderation_reminders_cache.invalidate();
    }

    /// 异步清空官方吧务待办提醒缓存（写操作后调用，确保立即生效）
    pub async fn invalidate_moderation_reminders_async(&self) {
        self.moderation_reminders_cache.invalidate_async().await;
    }

    pub async fn get_moderation_reminders(
        &self,
        force_refresh: bool,
    ) -> Result<ModerationRemindersSummary> {
        let forums = self.store.list_forums().await?;
        let mut managed: Vec<Forum> = forums
            .into_iter()
            .filter(|f| {
                matches!(f.bawu_role, BawuRole::Admin | BawuRole::Manager)
                    && f.mod_check_status == ModCheckStatus::Confirmed
            })
            .collect();
        managed.sort_by_key(|f| f.fid);
        managed.truncate(REMINDERS_MAX_FORUMS);

        // 零吧务短路：不产生任何上游请求
        if managed.is_empty() {
            return Ok(ModerationRemindersSummary {
                total_pending_appeals: 0,
                any_degraded: false,
                forums: Vec::new(),
                cached: false,
            });
        }

        let cache_key = managed
            .iter()
            .map(|f| {
                format!(
                    "{}:{}",
                    f.fid,
                    f.managed_by_account_id.as_deref().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("|");

        if !force_refresh {
            if let Some(hit) = self.moderation_reminders_cache.get(&cache_key).await {
                return Ok(hit);
            }
        } else if let Some(hit) = self
            .moderation_reminders_cache
            .get_if_cooling(&cache_key)
            .await
        {
            return Ok(hit);
        }

        // 请求合并：同一时刻仅允许一个回源聚合任务
        let _flight = self.moderation_reminders_cache.in_flight.lock().await;
        if !force_refresh {
            if let Some(hit) = self.moderation_reminders_cache.get(&cache_key).await {
                return Ok(hit);
            }
        } else if let Some(hit) = self
            .moderation_reminders_cache
            .get_if_cooling(&cache_key)
            .await
        {
            return Ok(hit);
        }

        let sem = Arc::new(Semaphore::new(REMINDERS_CONCURRENCY));
        let mut handles = Vec::with_capacity(managed.len());
        for forum in managed {
            let state = self.clone();
            let sem = sem.clone();
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.ok();
                let preferred = forum.managed_by_account_id.as_deref();
                let auth = state.auth_tuple(preferred, false).await;
                let (acc_id, bduss, stoken) = match auth {
                    Ok(t) => t,
                    Err(_) => {
                        return ForumAppealReminder {
                            fid: forum.fid,
                            forum_name: forum.fname,
                            pending_appeals: None,
                            has_more: false,
                            managed_by_account_id: forum.managed_by_account_id,
                            degraded_reason: Some("no_account".to_string()),
                        };
                    }
                };
                // 非 Fixture 模式下，演示 / 测试账号（demo-*、fixture 凭据）不向真实上游发申诉查询，避免白耗 HTTP 往返并刷警告
                if !state.config.fixture_mode && is_demo_account(&acc_id, &bduss) {
                    return ForumAppealReminder {
                        fid: forum.fid,
                        forum_name: forum.fname,
                        pending_appeals: None,
                        has_more: false,
                        managed_by_account_id: Some(acc_id),
                        degraded_reason: Some("demo_account".to_string()),
                    };
                }
                if state.risk_breaker.remaining_cooldown(&acc_id).is_some() {
                    return ForumAppealReminder {
                        fid: forum.fid,
                        forum_name: forum.fname,
                        pending_appeals: None,
                        has_more: false,
                        managed_by_account_id: Some(acc_id),
                        degraded_reason: Some("cooldown".to_string()),
                    };
                }
                match state
                    .tieba
                    .get_unblock_appeals(&bduss, stoken.as_deref(), forum.fid, 1)
                    .await
                {
                    Ok(list) => {
                        state.record_read_success(&acc_id);
                        let has_more = list.len() >= REMINDERS_APPEAL_PAGE_SIZE;
                        ForumAppealReminder {
                            fid: forum.fid,
                            forum_name: forum.fname,
                            pending_appeals: Some(list.len() as u32),
                            has_more,
                            managed_by_account_id: Some(acc_id),
                            degraded_reason: None,
                        }
                    }
                    Err(err) => {
                        state.record_read_error(&acc_id, &err);
                        tracing::warn!(
                            fid = forum.fid,
                            account_id = %acc_id,
                            error = %err,
                            "failed to fetch unblock appeals for moderation reminders"
                        );
                        ForumAppealReminder {
                            fid: forum.fid,
                            forum_name: forum.fname,
                            pending_appeals: None,
                            has_more: false,
                            managed_by_account_id: Some(acc_id),
                            degraded_reason: Some("upstream_unavailable".to_string()),
                        }
                    }
                }
            }));
        }

        let mut results = Vec::with_capacity(handles.len());
        let mut total_pending_appeals = 0u32;
        let mut any_degraded = false;
        for h in handles {
            if let Ok(item) = h.await {
                if let Some(n) = item.pending_appeals {
                    total_pending_appeals = total_pending_appeals.saturating_add(n);
                } else {
                    any_degraded = true;
                }
                results.push(item);
            } else {
                any_degraded = true;
            }
        }
        results.sort_by_key(|r| r.fid);

        let summary = ModerationRemindersSummary {
            total_pending_appeals,
            any_degraded,
            forums: results,
            cached: false,
        };
        self.moderation_reminders_cache
            .put(cache_key, summary.clone())
            .await;
        Ok(summary)
    }


    pub async fn flush_aggregated_notifications(&self) {
        self.flush_notifications_as_of(Utc::now()).await;
    }

    /// 进程即将退出时把仍在聚合窗口内的通知全部发出，避免随内存丢失
    pub async fn flush_all_notifications(&self) {
        self.flush_notifications_as_of(Utc::now() + Duration::days(1))
            .await;
    }

    async fn flush_notifications_as_of(&self, now: DateTime<Utc>) {
        let Ok(routes) = self.store.list_notification_routes().await else {
            return;
        };
        let Ok(channels) = self.store.list_resolved_channels().await else {
            return;
        };
        let route_windows: HashMap<String, u32> = routes
            .into_iter()
            .map(|r| (r.id, r.aggregate_window_secs))
            .collect();
        let report = self
            .notifier
            .flush_ready_and_dispatch(&channels, &route_windows, now)
            .await;
        if report.sent > 0 || !report.errors.is_empty() {
            tracing::debug!(
                sent = report.sent,
                errors = report.errors.len(),
                "聚合通知定时冲刷完成"
            );
        }
    }

    pub async fn dispatch_notification(&self, payload: NotificationPayload) {
        let Ok(routes) = self.store.list_notification_routes().await else {
            return;
        };
        let Ok(channels) = self.store.list_resolved_channels().await else {
            return;
        };
        let now_hhmm = china_now_hhmm();
        let now = Utc::now();
        let ch_map: HashMap<&str, &ResolvedNotificationChannel> = channels
            .iter()
            .map(|c| (c.channel.id.as_str(), c))
            .collect();
        let mut sent_channels = HashSet::new();

        for route in &routes {
            if !NotificationDispatcher::route_matches(route, &payload, &now_hhmm) {
                continue;
            }
            if route.aggregate_window_secs > 0 {
                let _ = self
                    .notifier
                    .dispatch(&payload, std::slice::from_ref(route), &channels, &now_hhmm)
                    .await;
                continue;
            }
            for ch_id in &route.channel_ids {
                if !sent_channels.insert(ch_id.clone()) {
                    continue;
                }
                if let Some(ch) = ch_map.get(ch_id.as_str())
                    && ch.channel.enabled
                {
                    let res = self.notifier.send_to_channel(ch, &payload).await;
                    let (status, error) = match res {
                        Ok(()) => ("sent", None),
                        Err(err) => ("failed", Some(err.to_string())),
                    };
                    let _ = self
                        .store
                        .insert_notification_delivery(&NotificationDeliveryRecord {
                            id: Uuid::new_v4().to_string(),
                            channel_id: ch.channel.id.clone(),
                            channel_name: ch.channel.name.clone(),
                            title: payload.title.clone(),
                            body: payload.body.clone(),
                            status: status.to_string(),
                            error,
                            attempts: 1,
                            created_at: now,
                        })
                        .await;
                }
            }
        }
    }

    pub async fn retry_notification_delivery(
        &self,
        id: &str,
    ) -> Result<Option<NotificationDeliveryRecord>> {
        let Some(rec) = self.store.get_notification_delivery(id).await? else {
            return Ok(None);
        };
        let channels = self.store.list_resolved_channels().await?;
        let Some(ch) = channels.iter().find(|c| c.channel.id == rec.channel_id) else {
            return self
                .store
                .update_notification_delivery(
                    id,
                    "failed",
                    Some("目标通知渠道不存在或已被删除"),
                    rec.attempts.saturating_add(1),
                )
                .await;
        };
        let payload = NotificationPayload {
            event_type: NotificationEventType::ReviewPending,
            fid: 0,
            fname: String::new(),
            title: rec.title.clone(),
            body: rec.body.clone(),
            deep_link: None,
            review_item_id: None,
            created_at: Utc::now(),
        };
        let (status, error) = match self.notifier.send_to_channel(ch, &payload).await {
            Ok(()) => ("sent", None),
            Err(err) => ("failed", Some(err.to_string())),
        };
        self.store
            .update_notification_delivery(
                id,
                status,
                error.as_deref(),
                rec.attempts.saturating_add(1),
            )
            .await
    }

    pub async fn persist_daily_usage(&self) -> Result<DailyUsageSnapshot> {
        let mut sync = self.usage_sync.lock().await;
        let snap = self.budget.export_daily_snapshot_at(Utc::now());
        if sync.last.date != snap.date {
            sync.last = DailyUsageSnapshot {
                date: snap.date.clone(),
                ..Default::default()
            };
        }
        let delta = usage_delta(&snap, &sync.last);
        let result = if usage_is_zero(&delta) {
            self.store.get_daily_usage(&snap.date).await.map(|found| {
                found.unwrap_or_else(|| DailyUsageSnapshot {
                    date: snap.date.clone(),
                    ..Default::default()
                })
            })
        } else {
            self.store.accumulate_daily_usage(&delta).await
        };
        self.usage_persisted.store(result.is_ok(), Ordering::Relaxed);
        let total = result?;
        // 数据库总数多出来的部分来自上次运行或其他进程，补进内存账本
        self.budget.add_external_usage(&usage_delta(&total, &snap));
        sync.last = total.clone();
        Ok(total)
    }

    pub async fn cache_stats(&self) -> Result<CacheStatsView> {
        if let Err(err) = self.persist_daily_usage().await {
            tracing::warn!("写入今日模型用量失败，稍后重试：{err}");
        }
        let cfg = self.store.get_assistant_config().await?;
        let prompt = self.budget.cache_snapshot(Utc::now());
        let decision = self.rule_engine.decision_cache().stats();
        let read = self.read_cache.stats();
        let daily_used_tokens = self.budget.used_today(Utc::now());
        Ok(CacheStatsView {
            prompt_tokens: prompt.prompt_tokens,
            cached_input_tokens: prompt.cached_input_tokens,
            cache_creation_tokens: prompt.cache_creation_tokens,
            completion_tokens: prompt.completion_tokens,
            prompt_cache_hit_rate: prompt.prompt_cache_hit_rate,
            decision_cache_hits: decision.hits,
            decision_cache_misses: decision.misses,
            decision_cache_hit_rate: decision.hit_rate,
            read_cache_hits: read.hits,
            read_cache_misses: read.misses,
            read_cache_hit_rate: read.hit_rate,
            daily_used_tokens,
            daily_limit_tokens: cfg.routing.daily_token_budget.unwrap_or(0),
            persisted: self.usage_persisted.load(Ordering::Relaxed),
            utc_date: self.budget.export_daily_snapshot_at(Utc::now()).date,
            persisted_breaker_count: self.persisted_breaker_count.load(Ordering::Relaxed),
        })
    }

    pub async fn build_routed_llm_for_role(
        &self,
        role: &str,
        override_provider_id: Option<&str>,
    ) -> Result<Option<(Arc<dyn LlmClient>, ResolvedProvider)>> {
        let mut cfg = self.store.get_assistant_config().await?;
        if let Some(pid) = override_provider_id.filter(|s| !s.is_empty()) {
            match role {
                "assistant" => cfg.routing.assistant_provider_id = Some(pid.to_string()),
                "fast" => cfg.routing.fast_filter_provider_id = Some(pid.to_string()),
                "deep" => cfg.routing.deep_review_provider_id = Some(pid.to_string()),
                "vision" => cfg.routing.vision_provider_id = Some(pid.to_string()),
                _ => {}
            }
        }
        let all_providers = self.store.list_resolved_providers().await?;
        let primary_opt = if let Some(pid) = override_provider_id.filter(|s| !s.is_empty()) {
            all_providers
                .iter()
                .find(|p| p.provider.id == pid && p.provider.enabled)
                .cloned()
        } else {
            self.resolve_provider_for_role(role).await?
        };
        let Some(primary) = primary_opt else {
            return Ok(None);
        };
        let providers_map: HashMap<String, ResolvedProvider> = all_providers
            .into_iter()
            .map(|p| (p.provider.id.clone(), p))
            .collect();
        let effective_slot = match role {
            "assistant" => &mut cfg.routing.assistant_provider_id,
            "fast" => &mut cfg.routing.fast_filter_provider_id,
            "deep" => &mut cfg.routing.deep_review_provider_id,
            "vision" => &mut cfg.routing.vision_provider_id,
            _ => &mut cfg.routing.assistant_provider_id,
        };
        if effective_slot.is_none() || override_provider_id.is_some_and(|s| !s.is_empty()) {
            *effective_slot = Some(primary.provider.id.clone());
        } else if let Some(id) = effective_slot.as_deref()
            && !providers_map.get(id).is_some_and(|p| p.provider.enabled)
        {
            *effective_slot = Some(primary.provider.id.clone());
        }
        let backend: Arc<dyn LlmClient> = if Arc::ptr_eq(&self.llm, &self.llm_default) {
            self.llm_raw.clone()
        } else {
            self.llm.clone()
        };
        let routed = Arc::new(RoutedLlmClient::with_health(
            backend,
            providers_map,
            cfg.routing,
            self.budget.clone(),
            self.provider_health.clone(),
        ));
        let adapter: Arc<dyn LlmClient> = Arc::new(RoleRoutedLlmAdapter {
            routed,
            role: role.to_string(),
        });
        Ok(Some((adapter, primary)))
    }

    pub async fn resolve_provider_for_role(&self, role: &str) -> Result<Option<ResolvedProvider>> {
        let cfg = self.store.get_assistant_config().await?;
        let providers = self.store.list_resolved_providers().await?;
        let preferred_id = match role {
            "assistant" => cfg.routing.assistant_provider_id.as_deref(),
            "fast" => cfg.routing.fast_filter_provider_id.as_deref(),
            "deep" => cfg.routing.deep_review_provider_id.as_deref(),
            "vision" => cfg.routing.vision_provider_id.as_deref(),
            _ => None,
        };
        if let Some(id) = preferred_id
            && let Some(p) = providers.iter().find(|p| p.provider.id == id && p.provider.enabled)
        {
            return Ok(Some(p.clone()));
        }
        Ok(providers.into_iter().find(|p| p.provider.enabled))
    }
}
