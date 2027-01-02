//! 贴吧 Prime 核心业务引擎（文本清洗、词库匹配、安全护栏、规则巡检、全兼容模型网关、全局 AI 助手、多渠道通知）

pub mod assistant;
pub mod assistant_playbook;
pub mod catalog;
pub mod cleaner;
pub mod guardrails;
pub mod knowledge;
pub mod knowledge_sync;
pub mod llm;
pub mod lore;
mod lore_fuzzy;
pub mod notify;
pub mod qr;
pub mod replay;
pub mod rules;
pub mod safe_regex;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("参数无效：{0}")]
    InvalidInput(String),
    #[error("正则编译失败：{0}")]
    Regex(String),
    #[error("模型调用失败：{0}")]
    Llm(String),
    #[error("{0}")]
    ContextOverflow(String),
    #[error("响应解析失败：{0}")]
    Parse(String),
    #[error("未找到对应的操作确认单")]
    ConfirmNotFound,
    #[error("操作确认单已过期，请重新发起")]
    ConfirmExpired,
    #[error("操作确认单已被处理（当前状态：{0}）")]
    ConfirmAlreadyUsed(String),
    #[error("权限不足：{0}")]
    PermissionDenied(String),
    #[error("今日模型用量已达上限（已用 {used} / 上限 {limit}）")]
    BudgetExceeded { used: u64, limit: u64 },
    #[error("通知发送失败：{0}")]
    Notification(String),
    #[error("工具执行失败：{0}")]
    ToolExecution(String),
    #[error("网络请求失败：{0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON 处理失败：{0}")]
    Json(#[from] serde_json::Error),
}

pub use assistant::{
    AssistantOrchestrator, AssistantStreamEvent, AssistantToolExecutor, AssistantToolSpec,
    DynamicToolPolicy, ImportedCharacterBundle, ImportedPresetBundle, ImportedWorldbookBundle,
    MAX_ST_JSON_BYTES, MAX_ST_PNG_BYTES, RP_BUILDER_METHODOLOGY, RP_TIEBA_TOOLS_GUIDANCE,
    RP_WEB_SEARCH_GUIDANCE, RpAssembleInput, RpAssembleOutput, RpChatBundle, RpChatOutcome,
    RpMacroContext, ToolExecutionResult, ToolExecutionStatus, TPCARD_PNG_KEYWORD,
    WEB_SEARCH_GUIDANCE, apply_mvu_update_blocks, apply_rp_cleaners, assemble_rp_messages,
    apply_reply_length_to_messages, build_reply_length_cue, build_reply_length_turn_anchor,
    estimate_tool_tokens, is_context_length_exceeded_error, parse_upstream_context_limit,
    resolve_effective_reply_length, resolve_rp_effective_provider, rp_reserved_input_tokens,
    builtin_card_avatar_data_url, builtin_card_cover_png,
    builtin_kurisu_character,
    builtin_kurisu_lore_entries, builtin_kurisu_lore_pack_meta, builtin_rp_presets,
    classify_tool_execution, effective_policy, embed_sillytavern_chara_png, expand_rp_macros,
    export_sillytavern_character_v2_json, export_sillytavern_preset_json,
    export_sillytavern_worldbook_json, export_tieba_prime_card_png, import_character_card_png, cover_to_png, import_character_card_bytes,
    scope_rp_cleaners,
    import_sillytavern_character_json,
    import_sillytavern_character_png, import_sillytavern_preset_json,
    import_sillytavern_worldbook_json, is_suspicious_tb1_portrait, is_valid_tb1_portrait,
    parse_st_regex_pattern, parse_st_regex_pattern_with_global, read_sillytavern_png_chara_json,
    sanitize_ui_context, strip_png_metadata, strip_url_query_and_fragment, summarize_tool_input, tool_catalog,
    tool_label_zh, validate_tool_arguments,
};
pub use assistant_playbook::{
    AssistantScenario, BUILTIN_PLAYBOOK_COUNT, PlaybookMatch, apply_remote_playbooks,
    clear_remote_playbooks, match_playbooks, remote_playbook_count, render_playbook_guidance,
    render_remote_guidance_addendum,
};
pub use catalog::{
    CatalogMergeStats, DEFAULT_MODELS_DEV_URL, MAX_CATALOG_BYTES, ResolvedModelProfile,
    active_catalog, builtin_catalog, fetch_remote_catalog, merge_catalogs, parse_catalog_payload,
    reset_active_catalog, resolve_model_profile, set_active_catalog, validate_catalog_source_url,
};
pub use cleaner::{apply_cleaners, apply_cleaners_with_trace, default_cleaners, normalize_text};
pub use guardrails::{
    CircuitBreaker, ConfirmStore, escape_boundary_tags, redact_sensitive_value,
    wrap_untrusted_content,
};
pub use knowledge::{
    ANALYSIS_KNOWLEDGE_TOKEN_BUDGET, ASSISTANT_KNOWLEDGE_TOKEN_BUDGET, BuiltinKnowledgePack,
    KnowledgeConsumer, KnowledgeResolveInput, KnowledgeResolver, PATROL_KNOWLEDGE_TOKEN_BUDGET,
    ResolvedKnowledge, active_knowledge_packs, apply_remote_knowledge_packs,
    builtin_knowledge_packs, clear_remote_knowledge_packs, compute_knowledge_fingerprint,
    find_active_pack, find_builtin_pack, is_pack_enabled_for_forum,
    plan_builtin_knowledge_pack_sync, summarize_knowledge_packs,
    sync_active_knowledge_packs_to_entries,
};
pub use knowledge_sync::{
    ActiveRemoteBundleMeta, KNOWLEDGE_SYNC_TIMEOUT_SECS, MAX_ENTRIES_PER_PACK,
    MAX_KNOWLEDGE_BUNDLE_BYTES, MAX_REMOTE_PACKS, MAX_REMOTE_PLAYBOOKS,
    active_remote_bundle_meta, apply_remote_knowledge_bundle, fetch_remote_knowledge_bundle,
    reset_remote_knowledge_bundle, validate_knowledge_sync_url, validate_remote_bundle,
};
pub use llm::{
    ASSISTANT_IMAGE_MAX_BYTES, ASSISTANT_IMAGE_MAX_EDGE, ASSISTANT_IMAGE_PASSTHROUGH_BYTES,
    ASSISTANT_MAX_IMAGES, AnthropicSseUsageState, BudgetReservation, CacheMetricsSnapshot,
    DiscoveredModel, LlmClient, LlmImagePart, LlmMessage, LlmResponse, LlmStreamChunk,
    LlmToolCall, LlmToolDef, LlmUsage, MockLlmClient, ProviderHealthRegistry, ResolvedProvider,
    RoutedLlmClient, TokenBudgetTracker, UniversalLlmClient, build_anthropic_request,
    build_gemini_request_with_options, build_ollama_request_with_options,
    build_openai_request_with_options, candidate_base_urls, curated_anthropic_models,
    fetch_tieba_images_as_parts, fetch_tieba_images_compressed, is_allowed_tieba_image_url,
    normalize_provider_base_url, parse_anthropic_models_response, parse_anthropic_sse_data,
    parse_anthropic_sse_data_with_state, parse_data_url_image, parse_gemini_models_response,
    parse_ollama_tags_response, parse_openai_models_response, parse_retry_after,
    parse_verdict_json, prepare_image_part_from_bytes, split_thinking,
    DEFAULT_OPENAI_STT_MODEL, MAX_TRANSCRIBE_AUDIO_BYTES, transcribe_audio,
};
pub use lore::{
    AssistantLoreMatch, LoreFuzzyCandidate, LoreMatcher, LoreRerankPick, LoreTurnContext,
    render_matched_lore,
};
pub use notify::{
    DefaultNotificationTransport, DispatchReport, NotificationAggregator, NotificationDispatcher,
    NotificationPayload, NotificationTransport, OutboundRequest, ResolvedNotificationChannel,
    build_channel_request, is_in_quiet_hours, sign_dingtalk, sign_feishu,
    validate_notification_channel_config,
};
pub use replay::{
    DEFAULT_REPLAY_MODEL_CALLS, MAX_REPLAY_ITEMS, MAX_REPLAY_MODEL_CALLS,
    builtin_scenario_templates, inspect_single_content, inspect_single_content_with_profile,
    replay_forum_batch, replay_forum_batch_with_profile,
};
pub use rules::{
    AuthorFloorWindow, BrowseEvaluation, BrowseItemInput, BrowseItemOverlay, DecisionCacheStats,
    DecisionFingerprintCache, EvalContext, MAX_PROMPT_TOKENS, ModerationAction, PatrolOutcome,
    PromptAssembler, PromptVars, QuickConditionMatcher, RadarHit, RuleEngine, default_lore_entries,
    default_rule_presets, estimate_tokens, has_external_link, intersect_moderation_action,
};
pub use qr::{
    MAX_IMAGE_ALLOC_BYTES, MAX_IMAGE_BYTES, MAX_IMAGE_DIM, QR_CACHE_MAX_ENTRIES, QR_CONCURRENCY,
    QrDecodeError, QrScanService, decode_qr_texts_from_bytes, detect_tieba_image_mime,
    fetch_safe_tieba_image_bytes, is_private_or_reserved_ip, isolate_qr_text,
    select_safe_public_addr, url_cache_key, validate_tieba_image_url,
};
pub use safe_regex::{MAX_REGEX_PATTERN_CHARS, MAX_RULE_INPUT_CHARS, validate_user_regex};
