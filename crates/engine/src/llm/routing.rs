//! 模型服务健康冷却、多模型故障转移路由器与测试桩客户端

use std::collections::{HashMap, VecDeque};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures_util::Stream;
use tieba_prime_domain::ModelRoleRouting;

use crate::EngineError;

use super::budget::{
    BudgetReservation, COOLDOWN_DURATION_SECS, COOLDOWN_FAILURE_THRESHOLD, CooldownEntry,
    TokenBudgetTracker, estimate_request_tokens, is_transient_engine_error,
};
use super::{
    LlmClient, LlmMessage, LlmResponse, LlmStreamChunk, LlmToolDef, LlmUsage, ResolvedProvider,
    lock_unpoisoned,
};

/// 跨请求共享的模型服务健康冷却注册表（线程安全）
#[derive(Debug, Default)]
pub struct ProviderHealthRegistry {
    entries: Mutex<HashMap<String, CooldownEntry>>,
}

impl ProviderHealthRegistry {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_in_cooldown(&self, provider_id: &str, now: DateTime<Utc>) -> bool {
        let guard = lock_unpoisoned(&self.entries);
        guard
            .get(provider_id)
            .and_then(|entry| entry.cooldown_until)
            .is_some_and(|until| now < until)
    }

    pub fn record_success(&self, provider_id: &str) {
        let mut guard = lock_unpoisoned(&self.entries);
        guard.remove(provider_id);
    }

    pub fn record_failure(&self, provider_id: &str, err: &EngineError, now: DateTime<Utc>) {
        if !is_transient_engine_error(err) {
            return;
        }
        let mut guard = lock_unpoisoned(&self.entries);
        let entry = guard
            .entry(provider_id.to_string())
            .or_insert(CooldownEntry {
                consecutive_failures: 0,
                cooldown_until: None,
            });
        entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
        if entry.consecutive_failures >= COOLDOWN_FAILURE_THRESHOLD {
            entry.cooldown_until = Some(now + chrono::Duration::seconds(COOLDOWN_DURATION_SECS));
            tracing::warn!(
                provider_id = %provider_id,
                consecutive_failures = entry.consecutive_failures,
                cooldown_secs = COOLDOWN_DURATION_SECS,
                "模型服务连续瞬态失败，进入健康冷却期"
            );
        }
    }

    pub fn consecutive_failures(&self, provider_id: &str) -> u32 {
        lock_unpoisoned(&self.entries)
            .get(provider_id)
            .map(|e| e.consecutive_failures)
            .unwrap_or(0)
    }
}

/// 包装流式响应：记录用量/缓存命中、更新健康冷却，并在中断或提前 Drop 时安全释放预算预占
pub(super) struct TrackedLlmStream {
    pub(super) inner: Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>,
    pub(super) budget: Arc<TokenBudgetTracker>,
    pub(super) health: Arc<ProviderHealthRegistry>,
    pub(super) provider_id: String,
    pub(super) reservation: Option<BudgetReservation>,
    pub(super) usage: Option<LlmUsage>,
    pub(super) saw_error: bool,
    pub(super) saw_chunk: bool,
}

impl TrackedLlmStream {
    fn finalize(&mut self) {
        if !self.saw_error {
            self.health.record_success(&self.provider_id);
        }
        if let Some(res) = self.reservation.take() {
            let finished_at = Utc::now();
            if let Some(usage) = self.usage.take() {
                // 上游返回全零用量时仍按预占额保守计入，避免把实际请求当作免费
                if usage.total_tokens == 0
                    && usage.prompt_tokens == 0
                    && usage.completion_tokens == 0
                {
                    self.budget
                        .settle_reservation(res, res.amount, finished_at);
                } else {
                    self.budget
                        .settle_reservation_with_usage(res, &usage, finished_at);
                }
            } else if self.saw_chunk {
                // 已经产出内容却没收到用量（中途断开等）：按预占额保守计入
                self.budget
                    .settle_reservation(res, res.amount, finished_at);
            } else {
                self.budget.release_reservation(res, finished_at);
            }
        }
    }
}

impl Stream for TrackedLlmStream {
    type Item = Result<LlmStreamChunk, EngineError>;

    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        match self.inner.as_mut().poll_next(cx) {
            std::task::Poll::Ready(Some(Ok(chunk))) => {
                self.saw_chunk = true;
                if let Some(usage) = &chunk.usage {
                    self.usage = Some(usage.clone());
                }
                std::task::Poll::Ready(Some(Ok(chunk)))
            }
            std::task::Poll::Ready(Some(Err(err))) => {
                self.saw_error = true;
                self.health
                    .record_failure(&self.provider_id, &err, Utc::now());
                std::task::Poll::Ready(Some(Err(err)))
            }
            std::task::Poll::Ready(None) => {
                self.finalize();
                std::task::Poll::Ready(None)
            }
            std::task::Poll::Pending => std::task::Poll::Pending,
        }
    }
}

impl Drop for TrackedLlmStream {
    fn drop(&mut self) {
        self.finalize();
    }
}

/// 支持按角色路由、健康冷却、失败自动回退与每日预算限制的包装客户端
pub struct RoutedLlmClient {
    client: Arc<dyn LlmClient>,
    providers: HashMap<String, ResolvedProvider>,
    routing: ModelRoleRouting,
    budget: Arc<TokenBudgetTracker>,
    health: Arc<ProviderHealthRegistry>,
}

impl RoutedLlmClient {
    pub fn new(
        client: Arc<dyn LlmClient>,
        providers: HashMap<String, ResolvedProvider>,
        routing: ModelRoleRouting,
        budget: Arc<TokenBudgetTracker>,
    ) -> Self {
        Self::with_health(
            client,
            providers,
            routing,
            budget,
            Arc::new(ProviderHealthRegistry::new()),
        )
    }

    pub fn with_health(
        client: Arc<dyn LlmClient>,
        providers: HashMap<String, ResolvedProvider>,
        routing: ModelRoleRouting,
        budget: Arc<TokenBudgetTracker>,
        health: Arc<ProviderHealthRegistry>,
    ) -> Self {
        Self {
            client,
            providers,
            routing,
            budget,
            health,
        }
    }

    pub fn is_in_cooldown(&self, provider_id: &str, now: DateTime<Utc>) -> bool {
        self.health.is_in_cooldown(provider_id, now)
    }

    /// 把调用方对本次请求的调整（预设采样参数、收紧或抬高的输出上限）套用到实际路由到的模型上；
    /// 地址、模型名与密钥始终以路由结果为准。
    fn with_caller_overrides(
        &self,
        target: &ResolvedProvider,
        caller: Option<&ResolvedProvider>,
    ) -> ResolvedProvider {
        let mut out = target.clone();
        let Some(caller) = caller else {
            return out;
        };
        if caller.sampling_overrides.is_some() {
            out.sampling_overrides = caller.sampling_overrides.clone();
        }
        let changed_max_tokens = self
            .providers
            .get(&caller.provider.id)
            .is_none_or(|p| p.provider.max_tokens != caller.provider.max_tokens);
        if changed_max_tokens {
            out.provider.max_tokens = caller.provider.max_tokens;
        }
        out
    }

    pub fn record_provider_success(&self, provider_id: &str) {
        self.health.record_success(provider_id);
    }

    pub fn record_provider_failure(&self, provider_id: &str, err: &EngineError, now: DateTime<Utc>) {
        self.health.record_failure(provider_id, err, now);
    }

    pub fn resolve_provider_for_role(&self, role: &str) -> Option<&ResolvedProvider> {
        let preferred_id = match role {
            "assistant" => self.routing.assistant_provider_id.as_deref(),
            "fast" => self.routing.fast_filter_provider_id.as_deref(),
            "deep" => self.routing.deep_review_provider_id.as_deref(),
            "vision" => self.routing.vision_provider_id.as_deref(),
            _ => None,
        };
        preferred_id
            .and_then(|id| self.providers.get(id))
            .filter(|p| p.provider.enabled)
            .or_else(|| {
                self.routing
                    .fallback_provider_id
                    .as_deref()
                    .and_then(|id| self.providers.get(id))
                    .filter(|p| p.provider.enabled)
            })
    }

    pub async fn complete_for_role(
        &self,
        role: &str,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        let est = estimate_request_tokens(messages, tools);
        self.complete_for_role_with_reserve(role, messages, tools, est)
            .await
    }

    /// 按完成时间结算；上游没有返回用量时按预占额保守计入，不当作免费
    fn settle_completed(&self, reservation: BudgetReservation, usage: &LlmUsage) {
        let finished_at = Utc::now();
        if usage.total_tokens == 0 && usage.prompt_tokens == 0 && usage.completion_tokens == 0 {
            self.budget
                .settle_reservation(reservation, reservation.amount, finished_at);
        } else {
            self.budget
                .settle_reservation_with_usage(reservation, usage, finished_at);
        }
    }

    /// 按显式预占额度调用指定角色模型（并发场景下严格防超预算；主模型冷却期自动直连备用模型）
    pub async fn complete_for_role_with_reserve(
        &self,
        role: &str,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
        reserve_tokens: u64,
    ) -> Result<LlmResponse, EngineError> {
        self.complete_routed(role, None, messages, tools, reserve_tokens)
            .await
    }

    /// 同 [`Self::complete_for_role`]，额外沿用调用方的采样参数与输出上限
    pub async fn complete_for_role_as(
        &self,
        role: &str,
        caller: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        let est = estimate_request_tokens(messages, tools);
        self.complete_routed(role, Some(caller), messages, tools, est)
            .await
    }

    async fn complete_routed(
        &self,
        role: &str,
        caller: Option<&ResolvedProvider>,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
        reserve_tokens: u64,
    ) -> Result<LlmResponse, EngineError> {
        let now = Utc::now();
        let initial = self
            .resolve_provider_for_role(role)
            .ok_or_else(|| EngineError::Llm(format!("未配置可用的「{role}」角色模型")))?;

        let fallback = self
            .routing
            .fallback_provider_id
            .as_deref()
            .and_then(|id| self.providers.get(id))
            .filter(|p| p.provider.enabled && p.provider.id != initial.provider.id);

        let (primary, skipped_primary) = if self.is_in_cooldown(&initial.provider.id, now)
            && let Some(fb) = fallback
        {
            tracing::info!(
                role = role,
                primary_id = %initial.provider.id,
                fallback_id = %fb.provider.id,
                "主模型处于健康冷却期，直接切换备用模型"
            );
            (fb, true)
        } else {
            (initial, false)
        };

        let reservation =
            self.budget
                .try_reserve(reserve_tokens, self.routing.daily_token_budget, now)?;

        let request = self.with_caller_overrides(primary, caller);
        match self.client.complete(&request, messages, tools).await {
            Ok(resp) => {
                self.record_provider_success(&primary.provider.id);
                self.settle_completed(reservation, &resp.usage);
                Ok(resp)
            }
            Err(primary_err) => {
                self.record_provider_failure(&primary.provider.id, &primary_err, now);
                self.budget.release_reservation(reservation, Utc::now());

                if !skipped_primary
                    && let Some(fb) = fallback
                {
                    let fb_reservation = self.budget.try_reserve(
                        reserve_tokens,
                        self.routing.daily_token_budget,
                        now,
                    )?;
                    tracing::warn!(
                        role = role,
                        primary_id = %primary.provider.id,
                        fallback_id = %fb.provider.id,
                        error = %primary_err,
                        "主模型调用失败，尝试切换备用模型"
                    );
                    let request = self.with_caller_overrides(fb, caller);
                    match self.client.complete(&request, messages, tools).await {
                        Ok(resp) => {
                            self.record_provider_success(&fb.provider.id);
                            self.settle_completed(fb_reservation, &resp.usage);
                            Ok(resp)
                        }
                        Err(fb_err) => {
                            self.record_provider_failure(&fb.provider.id, &fb_err, now);
                            self.budget.release_reservation(fb_reservation, now);
                            Err(fb_err)
                        }
                    }
                } else {
                    Err(primary_err)
                }
            }
        }
    }

    /// 按角色路由真实流式调用：握手阶段失败且未产出 chunk 时自动故障转移至备用模型，
    /// 并全程追踪用量、缓存命中率与健康冷却状态。
    pub async fn stream_complete_for_role(
        &self,
        role: &str,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>
    {
        self.stream_routed(role, None, messages, tools).await
    }

    /// 同 [`Self::stream_complete_for_role`]，额外沿用调用方的采样参数与输出上限
    pub async fn stream_complete_for_role_as(
        &self,
        role: &str,
        caller: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>
    {
        self.stream_routed(role, Some(caller), messages, tools).await
    }

    async fn stream_routed(
        &self,
        role: &str,
        caller: Option<&ResolvedProvider>,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>
    {
        let est = estimate_request_tokens(messages, tools);
        let now = Utc::now();
        let initial = self
            .resolve_provider_for_role(role)
            .ok_or_else(|| EngineError::Llm(format!("未配置可用的「{role}」角色模型")))?;

        let fallback = self
            .routing
            .fallback_provider_id
            .as_deref()
            .and_then(|id| self.providers.get(id))
            .filter(|p| p.provider.enabled && p.provider.id != initial.provider.id);

        let (primary, skipped_primary) = if self.is_in_cooldown(&initial.provider.id, now)
            && let Some(fb) = fallback
        {
            tracing::info!(
                role = role,
                primary_id = %initial.provider.id,
                fallback_id = %fb.provider.id,
                "主模型处于健康冷却期，流式请求直接切换备用模型"
            );
            (fb, true)
        } else {
            (initial, false)
        };

        let reservation = self
            .budget
            .try_reserve(est, self.routing.daily_token_budget, now)?;

        let request = self.with_caller_overrides(primary, caller);
        match self.client.stream_complete(&request, messages, tools).await {
            Ok(inner) => Ok(Box::pin(TrackedLlmStream {
                inner,
                budget: self.budget.clone(),
                health: self.health.clone(),
                provider_id: primary.provider.id.clone(),
                reservation: Some(reservation),
                usage: None,
                saw_error: false,
                saw_chunk: false,
            })),
            Err(primary_err) => {
                self.record_provider_failure(&primary.provider.id, &primary_err, now);
                self.budget.release_reservation(reservation, now);

                if !skipped_primary
                    && let Some(fb) = fallback
                {
                    let fb_reservation =
                        self.budget
                            .try_reserve(est, self.routing.daily_token_budget, now)?;
                    tracing::warn!(
                        role = role,
                        primary_id = %primary.provider.id,
                        fallback_id = %fb.provider.id,
                        error = %primary_err,
                        "主模型流式握手失败，尝试切换备用模型"
                    );
                    let request = self.with_caller_overrides(fb, caller);
                    match self.client.stream_complete(&request, messages, tools).await {
                        Ok(inner) => Ok(Box::pin(TrackedLlmStream {
                            inner,
                            budget: self.budget.clone(),
                            health: self.health.clone(),
                            provider_id: fb.provider.id.clone(),
                            reservation: Some(fb_reservation),
                            usage: None,
                            saw_error: false,
                            saw_chunk: false,
                        })),
                        Err(fb_err) => {
                            self.record_provider_failure(&fb.provider.id, &fb_err, now);
                            self.budget.release_reservation(fb_reservation, now);
                            Err(fb_err)
                        }
                    }
                } else {
                    Err(primary_err)
                }
            }
        }
    }
}

/// 确定性测试用模拟客户端
#[derive(Debug, Default)]
pub struct MockLlmClient {
    responses: Mutex<VecDeque<Result<LlmResponse, EngineError>>>,
    calls: Mutex<Vec<(Vec<LlmMessage>, Vec<LlmToolDef>)>>,
}

impl MockLlmClient {
    pub fn new(responses: Vec<Result<LlmResponse, EngineError>>) -> Self {
        Self {
            responses: Mutex::new(responses.into()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn push_ok(&self, resp: LlmResponse) {
        lock_unpoisoned(&self.responses).push_back(Ok(resp));
    }

    pub fn recorded_calls(&self) -> Vec<(Vec<LlmMessage>, Vec<LlmToolDef>)> {
        lock_unpoisoned(&self.calls).clone()
    }
}

#[async_trait]
impl LlmClient for MockLlmClient {
    async fn complete(
        &self,
        _provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        lock_unpoisoned(&self.calls).push((messages.to_vec(), tools.to_vec()));
        lock_unpoisoned(&self.responses)
            .pop_front()
            .unwrap_or_else(|| Err(EngineError::Llm("MockLlmClient 已无预设响应".to_string())))
    }

    async fn stream_complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>
    {
        let resp = self.complete(provider, messages, tools).await?;
        let chunks = vec![
            Ok(LlmStreamChunk {
                delta_content: if resp.content.is_empty() {
                    None
                } else {
                    Some(resp.content)
                },
                delta_thinking: resp.thinking,
                thinking_signature: resp.thinking_signature,
                tool_calls: resp.tool_calls,
                done: true,
                usage: Some(resp.usage),
            }),
        ];
        Ok(Box::pin(futures_util::stream::iter(chunks)))
    }
}

