//! 单轮对话的 Prompt 构建状态：RP 装配、尾部注入与上下文超限后的静默重建

use tieba_prime_domain::{AssistantReplyLength, RpSamplingParams, ThinkingEffort};

use crate::EngineError;
use crate::llm::{LlmImagePart, LlmMessage, LlmToolDef, ResolvedProvider};
use crate::lore::LoreRerankPick;
use crate::rules::estimate_tokens;

use super::context_overflow::{
    MAX_CONTEXT_DEGRADE_RETRIES, context_overflow_error, estimate_prompt_tokens,
    estimate_tool_tokens, parse_upstream_context_limit, plan_context_degrade, trim_plain_history,
};
use super::rp_assemble::{
    RpAssembleInput, RpAssembleOutput, apply_reply_length_to_messages, assemble_rp_messages,
    build_reply_length_cue, build_reply_length_turn_anchor,
};
use super::{MIN_THINKING_CHAT_MAX_TOKENS, RpChatBundle};

const MIN_PRESET_NON_THINKING_MAX_TOKENS: u32 = 256;

/// 判断本次请求是否真正启用了思考/推理链：
/// - `Off` 明确关闭；
/// - `Low | Medium | High` 明确开启；
/// - `Auto` 依据模型目录画像 `supports_reasoning` 判定，避免默认 `Auto` 档把普通非推理模型
///   （如 `gpt-4o-mini`、`deepseek-chat`）的显式预设 `max_tokens` 静默抬升至 8192。
pub(crate) fn provider_uses_thinking(provider: &ResolvedProvider) -> bool {
    match provider.provider.thinking_effort {
        ThinkingEffort::Off => false,
        ThinkingEffort::Low | ThinkingEffort::Medium | ThinkingEffort::High => true,
        ThinkingEffort::Auto => crate::catalog::resolve_model_profile(
            &crate::catalog::active_catalog(),
            provider.provider.protocol,
            &provider.provider.base_url,
            &provider.provider.model_name,
        )
        .supports_reasoning,
    }
}

/// 计算 RP 会话实际使用的模型采样参数：
/// - 输出上限取预设显式 `max_tokens`，未填时取模型配置值，回复篇幅档位不参与；
/// - 思考模型保留 `MIN_THINKING_CHAT_MAX_TOKENS` 保底，避免思考链把正文截断；
/// - 非思考模型仅做 256 最低安全保护。
pub fn resolve_rp_effective_provider(
    provider: &ResolvedProvider,
    mut sampling: RpSamplingParams,
) -> ResolvedProvider {
    let floor = if provider_uses_thinking(provider) {
        MIN_THINKING_CHAT_MAX_TOKENS
    } else {
        MIN_PRESET_NON_THINKING_MAX_TOKENS
    };
    let effective = sampling
        .max_tokens
        .unwrap_or(provider.provider.max_tokens)
        .max(floor);
    sampling.max_tokens = sampling.max_tokens.map(|_| effective);
    let mut resolved = provider.clone().with_sampling_overrides(Some(sampling));
    resolved.provider.max_tokens = effective;
    resolved
}

/// 请求实际携带的输出上限
pub(super) fn request_max_tokens(provider: &ResolvedProvider) -> u32 {
    provider
        .sampling_overrides
        .as_ref()
        .and_then(|s| s.max_tokens)
        .unwrap_or(provider.provider.max_tokens)
}

/// RP 装配完成后才追加的内容所需的输入 token（工具定义、篇幅指令与尾锚点、焦点锚点）
pub fn rp_reserved_input_tokens(
    tools: &[LlmToolDef],
    reply_length: AssistantReplyLength,
    rp_active: bool,
    focus_anchor: Option<&str>,
) -> u32 {
    estimate_tool_tokens(tools)
        .saturating_add(estimate_tokens(build_reply_length_cue(
            reply_length,
            rp_active,
        )))
        .saturating_add(estimate_tokens(build_reply_length_turn_anchor(
            reply_length,
            rp_active,
        )))
        .saturating_add(focus_anchor.map_or(0, estimate_tokens))
}

/// 一轮 RP 对话重建 Prompt 所需的全部材料
pub(super) struct RpTurnContext<'a> {
    pub rp: &'a RpChatBundle,
    pub rp_active: bool,
    /// 历史 + 本轮用户消息（原文）
    pub chat_pairs: Vec<(String, String)>,
    pub extra_blocks: Vec<String>,
    pub tieba_context_text: Option<String>,
    pub tieba_tools_guidance: Option<String>,
    pub web_search_guidance: Option<String>,
    pub focus_anchor: Option<String>,
    pub user_images: Vec<LlmImagePart>,
    pub reply_length: AssistantReplyLength,
    pub reserved_input_tokens: u32,
    pub lore_picks: Option<Vec<LoreRerankPick>>,
}

impl RpTurnContext<'_> {
    pub fn current_turn(&self) -> u32 {
        self.rp.session_rp.turn_count.saturating_add(1)
    }

    pub fn assemble(
        &self,
        effective_max_tokens: u32,
        max_context_override: Option<u32>,
    ) -> RpAssembleOutput {
        let rp = self.rp;
        let metas = &rp.lore_pack_metas;
        assemble_rp_messages(&RpAssembleInput {
            preset: &rp.preset,
            character: rp.character.as_ref(),
            persona: rp.persona.as_ref(),
            lore_entries: &rp.lore_entries,
            lore_pack_metas: metas,
            cleaners: &rp.cleaners,
            chat_history: &self.chat_pairs,
            authors_note: &rp.session_rp.authors_note,
            authors_note_depth: rp.session_rp.authors_note_depth,
            authors_note_role: rp.session_rp.authors_note_role,
            vars: &rp.session_rp.vars,
            scan_depth: metas.iter().map(|m| m.scan_depth).max().unwrap_or(4),
            token_budget: metas
                .iter()
                .map(|m| m.token_budget)
                .max()
                .unwrap_or(crate::knowledge::ASSISTANT_KNOWLEDGE_TOKEN_BUDGET as u32),
            recursive_scanning: metas.iter().any(|m| m.recursive_scanning),
            rp_active: self.rp_active,
            extra_system_blocks: &self.extra_blocks,
            tieba_context_text: self.tieba_context_text.as_deref(),
            tieba_tools_guidance: self.tieba_tools_guidance.as_deref(),
            web_search_guidance: self.web_search_guidance.as_deref(),
            now: None,
            current_turn: self.current_turn(),
            lore_timers: &rp.session_rp.lore_timers,
            lore_rerank: self.lore_picks.as_deref(),
            effective_max_tokens,
            max_context_override,
            reserved_input_tokens: self.reserved_input_tokens,
        })
    }

    /// 插入焦点锚点与图片、追加篇幅指令；同时返回工具结果轮次使用的角色口吻提醒。
    pub fn finalize(&self, mut msgs: Vec<LlmMessage>) -> (Vec<LlmMessage>, Option<String>) {
        let latest_user_text = self
            .chat_pairs
            .iter()
            .rev()
            .find(|(r, _)| r == "user")
            .map(|(_, c)| c.as_str());
        let target_user_idx = latest_user_text
            .and_then(|txt| msgs.iter().rposition(|m| m.role == "user" && m.content == txt))
            .or_else(|| msgs.iter().rposition(|m| m.role == "user"));
        // 抓取位于真实用户发言之后的预设近场校准（如 kurisu-director-cue），供工具调用返回后二次锚定角色纯对话声口
        let post_tool_cue = self.rp_active.then(|| {
            let trailing_preset_cue = target_user_idx.and_then(|uidx| {
                msgs.iter()
                    .skip(uidx + 1)
                    .rev()
                    .find(|m| m.role == "user" && !m.content.trim().is_empty())
                    .map(|m| m.content.trim().to_string())
            });
            let mut cue = "[工具结果已返回，仅供当前角色自然消化]\n请立刻直接以当前角色亲口说话的纯语言口吻回应用户刚才的问题：只挑最刺眼或最关键的 1–2 个点随口评，严禁逐楼点名汇总（不要“二楼说…四楼说…五楼说…”）、严禁输出 Markdown 表格、键值对资料卡、分点总结、读后感报告腔或客服结尾反问（如“需要我再查一下吗”），也不要主动复述工具返回里的内部权限备注或空状态字段。".to_string();
            if let Some(trailing) = trailing_preset_cue {
                cue.push('\n');
                cue.push_str(&trailing);
            }
            cue.push('\n');
            cue.push_str(build_reply_length_cue(self.reply_length, true));
            cue
        });
        if let Some(mut idx) = target_user_idx {
            if let Some(anchor) = self.focus_anchor.as_deref() {
                msgs.insert(idx, LlmMessage::system(anchor));
                idx += 1;
            }
            if !self.user_images.is_empty() {
                msgs[idx].images = self.user_images.clone();
            }
        }
        apply_reply_length_to_messages(&mut msgs, self.reply_length, self.rp_active);
        (msgs, post_tool_cue)
    }
}

pub(super) enum PromptSource<'a> {
    Rp(Box<RpTurnContext<'a>>),
    /// 通用模式：`messages[1..=history_len]` 为旧历史
    Plain { history_len: usize },
}

/// 当前请求的 Prompt 来源与裁剪进度
pub(super) struct PromptState<'a> {
    pub source: PromptSource<'a>,
    /// 装配出的消息条数；之后追加的轮内消息在重建时原样接回
    pub base_len: usize,
    /// RP 装配给出的（仍可裁历史条数，输入估算 token）
    pub rp_usage: (usize, u32),
    pub retries: usize,
}

impl PromptState<'_> {
    /// 上游报上下文超限时收紧预算并原地重建请求；无法再收紧时返回给用户的明确错误。
    pub fn degrade(
        &mut self,
        error_text: &str,
        messages: &mut Vec<LlmMessage>,
        provider: &mut ResolvedProvider,
        tools: &[LlmToolDef],
    ) -> Result<(), EngineError> {
        let limit = parse_upstream_context_limit(error_text);
        let (history_left, sent) = match &self.source {
            PromptSource::Rp(_) => self.rp_usage,
            PromptSource::Plain { history_len } => {
                (*history_len, estimate_prompt_tokens(messages, tools))
            }
        };
        let current_max = request_max_tokens(provider);
        let plan = plan_context_degrade(limit, current_max, sent, self.retries);
        if self.retries >= MAX_CONTEXT_DEGRADE_RETRIES
            || (history_left == 0 && plan.max_tokens >= current_max)
        {
            return Err(context_overflow_error(sent, limit));
        }
        self.retries += 1;
        tracing::warn!(
            attempt = self.retries,
            limit = ?limit,
            sent_tokens = sent,
            input_budget = plan.input_budget,
            max_tokens = plan.max_tokens,
            "上游报上下文超限，静默收紧预算后重发"
        );
        if plan.max_tokens < current_max {
            provider.provider.max_tokens = plan.max_tokens;
            if let Some(s) = provider.sampling_overrides.as_mut()
                && s.max_tokens.is_some()
            {
                s.max_tokens = Some(plan.max_tokens);
            }
        }
        match &mut self.source {
            PromptSource::Rp(ctx) => {
                // 装配器按「上下文 - min(输出上限, 上下文/2)」得出输入预算，这里反推上下文值
                let max_context = plan
                    .input_budget
                    .saturating_add(plan.max_tokens.min(plan.input_budget))
                    .max(1);
                let assembled = ctx.assemble(plan.max_tokens, Some(max_context));
                self.rp_usage = (
                    assembled.kept_history_count,
                    assembled.estimated_input_tokens,
                );
                let tail = messages.split_off(self.base_len.min(messages.len()));
                let (rebuilt, _) = ctx.finalize(assembled.messages);
                self.base_len = rebuilt.len();
                *messages = rebuilt;
                messages.extend(tail);
            }
            PromptSource::Plain { history_len } => {
                let before = *history_len;
                trim_plain_history(messages, history_len, tools, plan.input_budget);
                self.base_len -= before - *history_len;
            }
        }
        Ok(())
    }
}
