//! AI 助手编排器对外入口与操作确认单执行/取消

use std::sync::Arc;

use serde_json::Value;
use tieba_prime_domain::{
    ActionConfirmCard, AssistantChatMessage, AssistantChatRequest, AssistantConfig,
    AssistantPermissionDomain, AssistantPermissions, LoreEntry, PermissionPolicy,
};
use tokio::sync::mpsc;

use crate::EngineError;
use crate::guardrails::ConfirmStore;
use crate::llm::{LlmClient, LlmMessage, LlmToolDef, ResolvedProvider};

use super::confirm::{
    ToolExecutionStatus, classify_tool_execution, effective_policy, validate_tool_arguments,
};
use super::tools_catalog::tool_catalog;
use super::{
    AssistantMemoryContext, AssistantStreamEvent, AssistantToolExecutor, ToolExecutionResult,
};

pub struct AssistantOrchestrator {
    pub(super) confirm_store: Arc<ConfirmStore>,
}

impl Default for AssistantOrchestrator {
    fn default() -> Self {
        Self::with_default_store()
    }
}

impl AssistantOrchestrator {
    pub fn new(confirm_store: Arc<ConfirmStore>) -> Self {
        Self { confirm_store }
    }

    pub fn with_default_store() -> Self {
        Self {
            confirm_store: Arc::new(ConfirmStore::new()),
        }
    }

    pub fn confirm_store(&self) -> &Arc<ConfirmStore> {
        &self.confirm_store
    }

    /// 仅在预设开启 `rpBuilder` 步骤时注册到 LLM 工具表的 4 个角色卡工坊原生工具
    pub const RP_BUILDER_TOOL_NAMES: &'static [&'static str] = &[
        "rp_list_assets",
        "rp_save_character",
        "rp_save_lore_entry",
        "rp_delete_lore_entry",
    ];

    /// 仅在预设开启 `webSearch` 步骤时注册到 LLM 工具表的联网搜索与网页正文读取工具
    pub const WEB_SEARCH_TOOL_NAMES: &'static [&'static str] = &[
        "web_search",
        "fetch_web_page",
    ];

    pub fn is_rp_builder_tool(name: &str) -> bool {
        Self::RP_BUILDER_TOOL_NAMES.contains(&name)
    }

    pub fn is_web_search_tool(name: &str) -> bool {
        Self::WEB_SEARCH_TOOL_NAMES.contains(&name)
    }

    /// 过滤掉已被用户禁用的能力域工具，仅向模型暴露当前允许使用的动作（非 RP 模式默认开启贴吧与联网只读工具，不暴露角色卡工坊工具）
    pub fn enabled_tools(permissions: &AssistantPermissions) -> Vec<LlmToolDef> {
        Self::enabled_tools_scoped(permissions, true, false, true)
    }

    /// 按预设开关（`tiebaTools` / `rpBuilder` / `webSearch`）与钳制后的有效权限过滤工具表
    pub fn enabled_tools_scoped(
        permissions: &AssistantPermissions,
        tieba_tools_enabled: bool,
        rp_builder_enabled: bool,
        web_search_enabled: bool,
    ) -> Vec<LlmToolDef> {
        tool_catalog()
            .into_iter()
            .filter(|t| {
                if Self::is_rp_builder_tool(&t.name) {
                    if !rp_builder_enabled {
                        return false;
                    }
                } else if Self::is_web_search_tool(&t.name) {
                    if !web_search_enabled {
                        return false;
                    }
                } else if !tieba_tools_enabled {
                    return false;
                }
                if t.name == "invoke_app_api" {
                    // 动态接口工具同时支持只读 GET 与受控写路由：只要 BrowseRead 或 ModerationWrite 任一未禁用即暴露，
                    // 运行时由 resolve_dynamic_tool_policy 按目标路由真实能力域与只读总闸严格判定。
                    effective_policy(permissions, AssistantPermissionDomain::BrowseRead)
                        != PermissionPolicy::Disabled
                        || effective_policy(permissions, t.domain) != PermissionPolicy::Disabled
                } else {
                    effective_policy(permissions, t.domain) != PermissionPolicy::Disabled
                }
            })
            .map(|t| LlmToolDef {
                name: t.name,
                description: t.description,
                parameters: t.parameters,
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn chat(
        &self,
        req: &AssistantChatRequest,
        config: &AssistantConfig,
        lore_entries: &[LoreEntry],
        history: &[LlmMessage],
        llm: &dyn LlmClient,
        provider: &ResolvedProvider,
        executor: &dyn AssistantToolExecutor,
    ) -> Result<AssistantChatMessage, EngineError> {
        let static_perms = config.permissions.clone();
        self.chat_with_permissions_provider(
            req,
            config,
            lore_entries,
            history,
            llm,
            provider,
            executor,
            move || static_perms.clone(),
        )
        .await
    }

    /// 多轮工具编排入口（每次工具派发前重新拉取实时权限，杜绝中途撤权后仍被调用）
    #[allow(clippy::too_many_arguments)]
    pub async fn chat_with_permissions_provider<F>(
        &self,
        req: &AssistantChatRequest,
        config: &AssistantConfig,
        lore_entries: &[LoreEntry],
        history: &[LlmMessage],
        llm: &dyn LlmClient,
        provider: &ResolvedProvider,
        executor: &dyn AssistantToolExecutor,
        permissions_provider: F,
    ) -> Result<AssistantChatMessage, EngineError>
    where
        F: Fn() -> AssistantPermissions + Send + Sync,
    {
        self.chat_inner(
            req,
            config,
            lore_entries,
            None,
            None,
            history,
            llm,
            provider,
            executor,
            permissions_provider,
            None,
        )
        .await
        .map(|o| o.message)
    }

    /// 多轮工具编排入口（附带长期记忆与动态用户侧写背景）
    #[allow(clippy::too_many_arguments)]
    pub async fn chat_with_memory_context<F>(
        &self,
        req: &AssistantChatRequest,
        config: &AssistantConfig,
        lore_entries: &[LoreEntry],
        memory_context: Option<&AssistantMemoryContext>,
        history: &[LlmMessage],
        llm: &dyn LlmClient,
        provider: &ResolvedProvider,
        executor: &dyn AssistantToolExecutor,
        permissions_provider: F,
    ) -> Result<AssistantChatMessage, EngineError>
    where
        F: Fn() -> AssistantPermissions + Send + Sync,
    {
        self.chat_inner(
            req,
            config,
            lore_entries,
            memory_context,
            None,
            history,
            llm,
            provider,
            executor,
            permissions_provider,
            None,
        )
        .await
        .map(|o| o.message)
    }

    /// 流式对话接口：通过 `stream_complete` 实时推送思考增量、正文增量、工具进度与操作确认卡
    #[allow(clippy::too_many_arguments)]
    pub async fn chat_stream_with_permissions_provider<F>(
        &self,
        req: &AssistantChatRequest,
        config: &AssistantConfig,
        lore_entries: &[LoreEntry],
        history: &[LlmMessage],
        llm: &dyn LlmClient,
        provider: &ResolvedProvider,
        executor: &dyn AssistantToolExecutor,
        permissions_provider: F,
        tx: mpsc::Sender<AssistantStreamEvent>,
    ) -> Result<AssistantChatMessage, EngineError>
    where
        F: Fn() -> AssistantPermissions + Send + Sync,
    {
        self.chat_inner(
            req,
            config,
            lore_entries,
            None,
            None,
            history,
            llm,
            provider,
            executor,
            permissions_provider,
            Some(&tx),
        )
        .await
        .map(|o| o.message)
    }

    /// 流式对话接口（附带长期记忆与动态用户侧写背景）
    #[allow(clippy::too_many_arguments)]
    pub async fn chat_stream_with_memory_context<F>(
        &self,
        req: &AssistantChatRequest,
        config: &AssistantConfig,
        lore_entries: &[LoreEntry],
        memory_context: Option<&AssistantMemoryContext>,
        history: &[LlmMessage],
        llm: &dyn LlmClient,
        provider: &ResolvedProvider,
        executor: &dyn AssistantToolExecutor,
        permissions_provider: F,
        tx: mpsc::Sender<AssistantStreamEvent>,
    ) -> Result<AssistantChatMessage, EngineError>
    where
        F: Fn() -> AssistantPermissions + Send + Sync,
    {
        self.chat_inner(
            req,
            config,
            lore_entries,
            memory_context,
            None,
            history,
            llm,
            provider,
            executor,
            permissions_provider,
            Some(&tx),
        )
        .await
        .map(|o| o.message)
    }

    /// 统一 RP 非流式对话入口（支持预设 PromptStep、`tiebaTools`/`tiebaContext` 开关、采样覆盖与宏变量回写）
    #[allow(clippy::too_many_arguments)]
    pub async fn chat_with_rp<F>(
        &self,
        req: &AssistantChatRequest,
        config: &AssistantConfig,
        lore_entries: &[LoreEntry],
        memory_context: Option<&AssistantMemoryContext>,
        rp_bundle: &super::RpChatBundle,
        history: &[LlmMessage],
        llm: &dyn LlmClient,
        provider: &ResolvedProvider,
        executor: &dyn AssistantToolExecutor,
        permissions_provider: F,
    ) -> Result<super::RpChatOutcome, EngineError>
    where
        F: Fn() -> AssistantPermissions + Send + Sync,
    {
        self.chat_inner(
            req,
            config,
            lore_entries,
            memory_context,
            Some(rp_bundle),
            history,
            llm,
            provider,
            executor,
            permissions_provider,
            None,
        )
        .await
    }

    /// 统一 RP 流式对话入口（支持预设 PromptStep、`tiebaTools`/`tiebaContext` 开关、采样覆盖与宏变量回写）
    #[allow(clippy::too_many_arguments)]
    pub async fn chat_stream_with_rp<F>(
        &self,
        req: &AssistantChatRequest,
        config: &AssistantConfig,
        lore_entries: &[LoreEntry],
        memory_context: Option<&AssistantMemoryContext>,
        rp_bundle: &super::RpChatBundle,
        history: &[LlmMessage],
        llm: &dyn LlmClient,
        provider: &ResolvedProvider,
        executor: &dyn AssistantToolExecutor,
        permissions_provider: F,
        tx: mpsc::Sender<AssistantStreamEvent>,
    ) -> Result<super::RpChatOutcome, EngineError>
    where
        F: Fn() -> AssistantPermissions + Send + Sync,
    {
        self.chat_inner(
            req,
            config,
            lore_entries,
            memory_context,
            Some(rp_bundle),
            history,
            llm,
            provider,
            executor,
            permissions_provider,
            Some(&tx),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    /// 一次性消费操作确认单并实际执行对应动作
    pub async fn confirm_action(
        &self,
        token: &str,
        executor: &dyn AssistantToolExecutor,
    ) -> Result<(ActionConfirmCard, ToolExecutionResult), EngineError> {
        self.confirm_action_inner(token, None, &[], executor).await
    }

    /// 确认执行前复核当前最新权限（含只读总闸），若权限已收紧则立即作废确认卡并拒绝执行
    pub async fn confirm_action_with_permissions(
        &self,
        token: &str,
        current_permissions: &AssistantPermissions,
        executor: &dyn AssistantToolExecutor,
    ) -> Result<(ActionConfirmCard, ToolExecutionResult), EngineError> {
        self.confirm_action_inner(token, Some(current_permissions), &[], executor)
            .await
    }

    /// 确认执行操作确认单，并支持传入用户在确认卡上取消勾选剔除的目标列表（`excluded_targets`）
    pub async fn confirm_action_with_options(
        &self,
        token: &str,
        current_permissions: &AssistantPermissions,
        excluded_targets: &[String],
        executor: &dyn AssistantToolExecutor,
    ) -> Result<(ActionConfirmCard, ToolExecutionResult), EngineError> {
        self.confirm_action_inner(token, Some(current_permissions), excluded_targets, executor)
            .await
    }

    async fn confirm_action_inner(
        &self,
        token: &str,
        current_permissions: Option<&AssistantPermissions>,
        excluded_targets: &[String],
        executor: &dyn AssistantToolExecutor,
    ) -> Result<(ActionConfirmCard, ToolExecutionResult), EngineError> {
        if let Some(perms) = current_permissions {
            let preview = self
                .confirm_store
                .get(token)
                .ok_or(EngineError::ConfirmNotFound)?;
            if preview.status == "pending"
                && effective_policy(perms, preview.domain) == PermissionPolicy::Disabled
            {
                let _ = self.confirm_store.invalidate_card(token, "cancelled");
                return Err(EngineError::PermissionDenied(
                    "当前权限设置已禁止该操作，确认卡已作废".to_string(),
                ));
            }
        }

        let (mut card, mut execution_payload) =
            self.confirm_store.consume_confirm_with_payload(token)?;

        // 确认执行前复核动态接口策略，防止黑名单或收紧权限逃逸
        if let Some(dp) = executor.resolve_dynamic_tool_policy(&card.action_name, &execution_payload) {
            if let Some(reason) = dp.denied_reason {
                let _ = self.confirm_store.mark_execution_status(token, "failed");
                return Err(EngineError::PermissionDenied(reason));
            }
            if let Some(perms) = current_permissions
                && effective_policy(perms, dp.domain) == PermissionPolicy::Disabled
            {
                let _ = self.confirm_store.mark_execution_status(token, "failed");
                return Err(EngineError::PermissionDenied(
                    "当前权限设置已禁止该操作，确认卡已作废".to_string(),
                ));
            }
        }

        if let Some(spec) = tool_catalog()
            .into_iter()
            .find(|t| t.name == card.action_name)
            && let Err(validation_err) = validate_tool_arguments(&spec, &execution_payload)
        {
            let _ = self.confirm_store.mark_execution_status(token, "failed");
            return Err(EngineError::ToolExecution(validation_err));
        }

        // 将用户在确认卡上取消勾选的目标透传给批量封禁 / 批量循封执行器（在参数校验后注入，防止模型伪造）
        if !excluded_targets.is_empty()
            && matches!(
                card.action_name.as_str(),
                "create_batch_loop_ban" | "create_batch_ban"
            )
            && let Some(map) = execution_payload.as_object_mut()
        {
            let cleaned: Vec<Value> = excluded_targets
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_string()))
                .collect();
            if !cleaned.is_empty() {
                map.insert("excluded_targets".to_string(), Value::Array(cleaned));
            }
        }

        match executor.execute(&card.action_name, execution_payload).await {
            Ok(res) => {
                let status = classify_tool_execution(&res);
                let terminal = match status {
                    ToolExecutionStatus::Succeeded => "confirmed",
                    ToolExecutionStatus::Partial => "partial",
                    ToolExecutionStatus::Failed => "failed",
                };
                if let Some(updated) = self.confirm_store.mark_execution_status(token, terminal) {
                    card = updated;
                }
                Ok((card, res))
            }
            Err(err) => {
                let _ = self.confirm_store.mark_execution_status(token, "failed");
                Err(err)
            }
        }
    }

    /// 取消待处理的操作确认单
    pub fn cancel_action(&self, token: &str) -> Result<ActionConfirmCard, EngineError> {
        self.confirm_store.cancel(token)
    }
}

