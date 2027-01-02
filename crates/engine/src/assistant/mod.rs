//! 全局 AI 助手编排器、全量原生动作目录、分域权限校验与操作确认卡

pub mod builtin_kurisu;
mod confirm;
mod context_overflow;
mod dsml_filter;
mod executor;
mod executor_chat;
mod llm_round;
mod prompt;
pub mod rp_assemble;
pub mod rp_import;
mod rp_turn;
mod think_filter;
mod tool_labels;
mod tools_catalog;
mod tools_catalog_ext;

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tieba_prime_domain::{
    ActionConfirmCard, AssistantChatMessage, AssistantMemoryItem, AssistantPermissionDomain,
    AssistantSessionRpState, AssistantUserProfile, DeepLinkCard, ForumAnalysisProfile, LoreEntry,
    LoreTimerState, RpCharacterCard, RpLorePackMeta, RpPreset, RpUserPersona, TextCleaner,
};

use crate::EngineError;
use crate::llm::LlmImagePart;

pub use builtin_kurisu::{
    builtin_card_avatar_data_url, builtin_card_cover_png, builtin_kurisu_character,
    builtin_kurisu_lore_entries, builtin_kurisu_lore_pack_meta,
};
pub use confirm::{
    ToolExecutionStatus, classify_tool_execution, effective_policy, effective_policy_for_tool,
    requires_forced_confirm, sanitize_ui_context, strip_url_query_and_fragment,
    validate_tool_arguments,
};
pub use context_overflow::{
    estimate_tool_tokens, is_context_length_exceeded_error, parse_upstream_context_limit,
};
pub use executor::AssistantOrchestrator;
pub use rp_turn::{resolve_rp_effective_provider, rp_reserved_input_tokens};
pub use rp_assemble::{
    RP_BUILDER_METHODOLOGY, RP_TIEBA_TOOLS_GUIDANCE, RP_WEB_SEARCH_GUIDANCE, RpAssembleInput,
    RpAssembleOutput, RpMacroContext, WEB_SEARCH_GUIDANCE, apply_mvu_update_blocks,
    apply_reply_length_to_messages, apply_rp_cleaners, assemble_rp_messages,
    build_reply_length_cue, build_reply_length_turn_anchor, builtin_rp_presets, expand_rp_macros,
    parse_st_regex_pattern, parse_st_regex_pattern_with_global, resolve_effective_reply_length,
    scope_rp_cleaners,
};
pub use rp_import::{
    ImportedCharacterBundle, ImportedPresetBundle, ImportedWorldbookBundle, MAX_ST_JSON_BYTES,
    MAX_ST_PNG_BYTES, TPCARD_PNG_KEYWORD, embed_sillytavern_chara_png,
    export_sillytavern_character_v2_json, export_sillytavern_preset_json,
    export_sillytavern_worldbook_json, export_tieba_prime_card_png, import_character_card_bytes,
    import_character_card_png, cover_to_png,
    import_sillytavern_character_json, import_sillytavern_character_png,
    import_sillytavern_preset_json, import_sillytavern_worldbook_json,
    read_sillytavern_png_chara_json, strip_png_metadata,
};
pub use tool_labels::{summarize_tool_input, tool_label_zh};
pub use tools_catalog::tool_catalog;


const MAX_TOOL_ROUNDS: usize = 12;
const MAX_TOOL_OUTPUT_BYTES: usize = 24 * 1024;
const TOOL_OUTPUT_TRUNCATION_SUFFIX: &str = "...（工具输出过长已截断）";
const MAX_CHAT_WALL_CLOCK: Duration = Duration::from_secs(240);
const MAX_CHAT_CUMULATIVE_TOKENS: u64 = 600_000;
const MAX_CHAT_CUMULATIVE_TOOL_OUTPUT_CHARS: usize = 300_000;

/// 按 UTF-8 字符边界安全截断工具输出，防止多轮累积撑爆上下文
fn truncate_utf8_bytes(text: &str, max_bytes: usize, suffix: &str) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + suffix.len());
    out.push_str(&text[..end]);
    out.push_str(suffix);
    out
}

/// 校验单次对话主循环的墙钟耗时与累计 Token / 工具输出字符预算
fn check_chat_loop_budget(
    elapsed: Duration,
    cumulative_tokens: u64,
    cumulative_tool_output_chars: usize,
) -> Option<&'static str> {
    if elapsed >= MAX_CHAT_WALL_CLOCK {
        return Some(
            "本次对话处理时间已达上限（240 秒），已安全中止后续工具轮次。以下为已收集的结果，请缩小范围后重试。",
        );
    }
    if cumulative_tokens >= MAX_CHAT_CUMULATIVE_TOKENS {
        return Some(
            "本次对话累计 Token 消耗已达安全上限，已安全中止后续工具轮次。以下为已收集的结果，请拆分问题后继续。",
        );
    }
    if cumulative_tool_output_chars >= MAX_CHAT_CUMULATIVE_TOOL_OUTPUT_CHARS {
        return Some(
            "本次对话累计工具输出长度已达安全上限，已安全中止后续工具轮次。以下为已收集的结果，请缩小查询范围后重试。",
        );
    }
    None
}
const MIN_CHAT_MAX_TOKENS: u32 = 4096;
const MIN_THINKING_CHAT_MAX_TOKENS: u32 = 8192;

/// AI 助手流式输出事件（用于 SSE / 实时对话视图）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AssistantStreamEvent {
    ThinkingDelta { delta: String },
    ContentDelta { delta: String },
    ToolStart {
        name: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input_summary: Option<String>,
    },
    ToolDone {
        name: String,
        ok: bool,
        summary: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input_summary: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_summary: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    ConfirmCard { card: ActionConfirmCard },
    Done { message: AssistantChatMessage },
    Error { message: String },
}

#[derive(Debug, Clone)]
pub struct AssistantToolSpec {
    pub name: String,
    pub description: String,
    pub domain: AssistantPermissionDomain,
    pub parameters: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolExecutionResult {
    pub output: Value,
    pub deep_links: Vec<DeepLinkCard>,
    pub summary: String,
    /// 可选：需要直接注入给多模态主模型的贴吧图片像素片段（由 `inspect_images` 等视觉工具产生）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image_parts: Vec<LlmImagePart>,
}

/// 动态元工具（如 `invoke_app_api`）的运行时安全策略解析结果
#[derive(Debug, Clone)]
pub struct DynamicToolPolicy {
    pub domain: AssistantPermissionDomain,
    pub force_confirm: bool,
    pub action_summary_zh: String,
    pub denied_reason: Option<String>,
}

#[async_trait]
pub trait AssistantToolExecutor: Send + Sync {
    async fn execute(&self, tool_name: &str, args: Value) -> Result<ToolExecutionResult, EngineError>;

    /// 运行时动态工具策略判定（未返回则沿用工具静态能力域）
    fn resolve_dynamic_tool_policy(
        &self,
        _tool_name: &str,
        _args: &Value,
    ) -> Option<DynamicToolPolicy> {
        None
    }

    /// 返回动态应用能力索引与热更新词库版本摘要（用于实时注入系统提示）
    fn dynamic_capability_prompt(&self) -> Option<String> {
        None
    }

    /// 在构建操作确认卡前异步校验并规范化参数（例如回填贴吧名称、校验/回填疑似伪造 portrait）。
    async fn prepare_confirm_arguments(
        &self,
        _tool_name: &str,
        args: Value,
    ) -> Result<Value, String> {
        Ok(args)
    }
}

/// 判断字符串是否为合法的贴吧三段式 `tb.1.<十六进制>.<签名(>=8)>` portrait
pub fn is_valid_tb1_portrait(raw: &str) -> bool {
    let trimmed = raw.trim();
    let base = trimmed.split('?').next().unwrap_or(trimmed).trim();
    let Some(rest) = base.strip_prefix("tb.") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('.').collect();
    if parts.len() != 3 || parts[0] != "1" {
        return false;
    }
    let hex_part = parts[1];
    let sig_part = parts[2];
    !hex_part.is_empty()
        && hex_part.bytes().all(|b| b.is_ascii_hexdigit())
        && sig_part.len() >= 8
        && sig_part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// 判断字符串是否以 `tb.1.` 开头但不符合合法三段式格式（疑似模型臆造/截断标识）
pub fn is_suspicious_tb1_portrait(raw: &str) -> bool {
    let trimmed = raw.trim();
    let base = trimmed.split('?').next().unwrap_or(trimmed).trim();
    base.starts_with("tb.1.") && !is_valid_tb1_portrait(base)
}

/// 可选注入的长期记忆、用户侧写与当前贴吧理解上下文
#[derive(Debug, Clone, Default)]
pub struct AssistantMemoryContext {
    pub profile: Option<AssistantUserProfile>,
    pub memories: Vec<AssistantMemoryItem>,
    /// 当前对话活跃贴吧的分析画像（含本吧一句话理解与单吧词库包开关）
    pub forum_profile: Option<ForumAnalysisProfile>,
}

/// RP 对话装配上下文包（供 `chat_with_rp` / `chat_stream_with_rp` 传入）
#[derive(Debug, Clone)]
pub struct RpChatBundle {
    pub preset: RpPreset,
    pub character: Option<RpCharacterCard>,
    pub persona: Option<RpUserPersona>,
    pub lore_entries: Vec<LoreEntry>,
    pub lore_pack_metas: Vec<RpLorePackMeta>,
    pub cleaners: Vec<TextCleaner>,
    pub session_rp: AssistantSessionRpState,
}

/// RP 对话执行输出（携带更新后的会话宏变量、世界书计时与工具/上下文开关状态）
#[derive(Debug, Clone)]
pub struct RpChatOutcome {
    pub message: AssistantChatMessage,
    pub updated_vars: BTreeMap<String, String>,
    pub updated_lore_timers: HashMap<String, LoreTimerState>,
    /// 本次对话对应的轮数（从 1 起计）
    pub turn_count: u32,
    pub tieba_tools_enabled: bool,
    pub tieba_context_enabled: bool,
    pub rp_builder_enabled: bool,
}


#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_context;
#[cfg(test)]
mod tests_security;
#[cfg(test)]
mod tests_w77b;
