use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ModelProtocol {
    OpenAiCompat,
    Anthropic,
    Gemini,
    Ollama,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ThinkingEffort {
    /// 按模型默认
    #[default]
    Auto,
    /// 关闭思考
    Off,
    /// 低强度思考
    Low,
    /// 中等强度思考
    Medium,
    /// 高强度思考
    High,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelProvider {
    pub id: String,
    pub name: String,
    pub protocol: ModelProtocol,
    pub base_url: String,
    pub model_name: String,
    pub has_api_key: bool,
    pub extra_headers: Vec<(String, String)>,
    pub supports_vision: bool,
    pub supports_tools: bool,
    #[serde(default)]
    pub thinking_effort: ThinkingEffort,
    pub max_tokens: u32,
    pub temperature: f32,
    pub timeout_secs: u64,
    pub enabled: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateModelProviderRequest {
    pub id: Option<String>,
    pub name: String,
    pub protocol: ModelProtocol,
    pub base_url: String,
    pub model_name: String,
    pub api_key: Option<String>,
    pub extra_headers: Option<Vec<(String, String)>>,
    pub supports_vision: Option<bool>,
    pub supports_tools: Option<bool>,
    #[serde(default)]
    pub thinking_effort: Option<ThinkingEffort>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub timeout_secs: Option<u64>,
    pub enabled: Option<bool>,
}

/// 自动发现的模型条目（含能力标签与厂商分组）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DiscoveredModel {
    pub id: String,
    pub label: String,
    /// 兼容旧字段：展示名称
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub group: String,
    pub supports_vision: bool,
    pub supports_tools: bool,
    pub supports_reasoning: bool,
}

/// 模型列表探测与地址自动校正响应
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelListResponse {
    pub models: Vec<DiscoveredModel>,
    pub resolved_base_url: String,
    pub url_corrected: bool,
    pub latency_ms: u64,
    pub tried_urls: Vec<String>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// 模型连通性测试结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub resolved_base_url: String,
    pub url_corrected: bool,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 兼容旧字段：回复文本
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_preview: Option<String>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub tried_urls: Vec<String>,
}

/// 数据驱动的厂商预设条目
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VendorPreset {
    pub id: String,
    pub name: String,
    /// "global" | "cn" | "local"
    pub region: String,
    pub protocol: ModelProtocol,
    pub base_url: String,
    pub default_model: String,
    pub requires_key: bool,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_adapter: Option<String>,
}

/// 数据驱动的模型能力与思考参数适配规则
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelCapabilityRule {
    pub id: String,
    #[serde(default)]
    pub match_prefixes: Vec<String>,
    #[serde(default)]
    pub match_substrings: Vec<String>,
    #[serde(default)]
    pub match_url_substrings: Vec<String>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_vision: Option<bool>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_tools: Option<bool>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_reasoning: Option<bool>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_adapter: Option<String>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uses_max_completion_tokens: Option<bool>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disallows_temperature_when_thinking: Option<bool>,
}

/// 版本化的厂商与模型规则目录（内置基线 + 在线同步合并）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProviderCatalog {
    pub version: String,
    pub updated_at: String,
    pub vendors: Vec<VendorPreset>,
    pub capability_rules: Vec<ModelCapabilityRule>,
}

/// 刷新厂商与模型目录请求
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CatalogRefreshRequest {
    #[serde(default)]
    pub source_url: Option<String>,
}

/// 刷新厂商与模型目录结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CatalogRefreshResult {
    pub catalog: ProviderCatalog,
    pub source_url: String,
    /// "native" | "models_dev"
    pub source_format: String,
    pub added_vendors: u32,
    pub updated_vendors: u32,
    pub added_rules: u32,
    pub updated_rules: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelRoleRouting {
    pub assistant_provider_id: Option<String>,
    pub fast_filter_provider_id: Option<String>,
    pub deep_review_provider_id: Option<String>,
    pub vision_provider_id: Option<String>,
    pub fallback_provider_id: Option<String>,
    pub daily_token_budget: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AssistantPermissionDomain {
    /// 浏览、搜索、读取帖子与跨吧记录、页面跳转
    BrowseRead,
    /// 本地备注标签、白名单、送入规则试跑
    LocalAnnotation,
    /// 吧务写处置（封禁 1–90 天、批量封禁、删帖、解封、处理申诉）
    ModerationWrite,
    /// 循环封禁任务管理
    LoopBanWrite,
    /// 设计、修改、启停逛吧与巡检全规则、吧规词库与文本清洗
    RuleManagement,
    /// 提醒渠道与推送路由配置
    NotificationConfig,
    /// 内嵌网页协同读取与导航
    EmbeddedBrowser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PermissionPolicy {
    Direct,
    Confirm,
    Disabled,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantPermissions {
    /// 一键只读总闸（开启后所有写域均拒绝执行）
    pub read_only_lock: bool,
    pub browse_read: PermissionPolicy,
    pub local_annotation: PermissionPolicy,
    pub moderation_write: PermissionPolicy,
    pub loop_ban_write: PermissionPolicy,
    pub rule_management: PermissionPolicy,
    pub notification_config: PermissionPolicy,
    pub embedded_browser: PermissionPolicy,
}

impl Default for AssistantPermissions {
    /// 默认全局开放：读与内嵌网页只读默认直接执行，本地标注与所有写操作默认弹出操作确认卡
    fn default() -> Self {
        Self {
            read_only_lock: false,
            browse_read: PermissionPolicy::Direct,
            local_annotation: PermissionPolicy::Confirm,
            moderation_write: PermissionPolicy::Confirm,
            loop_ban_write: PermissionPolicy::Confirm,
            rule_management: PermissionPolicy::Confirm,
            notification_config: PermissionPolicy::Confirm,
            embedded_browser: PermissionPolicy::Direct,
        }
    }
}

impl AssistantPermissions {
    pub fn policy_for(&self, domain: AssistantPermissionDomain) -> PermissionPolicy {
        let base = match domain {
            AssistantPermissionDomain::BrowseRead => self.browse_read,
            AssistantPermissionDomain::LocalAnnotation => self.local_annotation,
            AssistantPermissionDomain::ModerationWrite => self.moderation_write,
            AssistantPermissionDomain::LoopBanWrite => self.loop_ban_write,
            AssistantPermissionDomain::RuleManagement => self.rule_management,
            AssistantPermissionDomain::NotificationConfig => self.notification_config,
            AssistantPermissionDomain::EmbeddedBrowser => self.embedded_browser,
        };
        if self.read_only_lock
            && matches!(
                domain,
                AssistantPermissionDomain::LocalAnnotation
                    | AssistantPermissionDomain::ModerationWrite
                    | AssistantPermissionDomain::LoopBanWrite
                    | AssistantPermissionDomain::RuleManagement
                    | AssistantPermissionDomain::NotificationConfig
            )
        {
            return PermissionPolicy::Disabled;
        }
        base
    }
}

fn default_true() -> bool {
    true
}

fn default_assistant_character_id() -> String {
    crate::DEFAULT_ASSISTANT_CHARACTER_ID.to_string()
}

/// 助手回复篇幅档位（默认 `Short`：日常聊天短平快，避免写成汇报长文）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AssistantReplyLength {
    /// 简短闲聊（默认）：1–3 句贴吧唠嗑节奏，看帖抓 1–2 个要点随口评，不写报告
    #[default]
    Short,
    /// 适中：正常展开，有理有据但不啰嗦
    Balanced,
    /// 详聊：允许充分铺陈细节、长文分析与多轮推演
    Detailed,
}

/// 助手语音输入模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AssistantVoiceInputMode {
    /// 自动选择（默认）
    #[default]
    Auto,
    /// 云端语音转写（`POST /api/assistant/transcribe`）
    Cloud,
    /// 系统原生语音识别
    Native,
}

/// 云端语音转写请求（对应 `POST /api/assistant/transcribe`）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TranscribeAudioRequest {
    pub audio_base64: String,
    pub mime_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// 云端语音转写响应
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TranscribeAudioResponse {
    pub text: String,
    pub provider_id: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantConfig {
    pub persona_instruction: String,
    pub mounted_lore_ids: Vec<String>,
    pub permissions: AssistantPermissions,
    pub routing: ModelRoleRouting,
    #[serde(default = "default_true")]
    pub memory_enabled: bool,
    #[serde(default = "default_true")]
    pub cross_chat_recall_enabled: bool,
    #[serde(default)]
    pub thinking_display_policy: Option<String>,
    /// 回复篇幅档位（默认 `Short`，告别汇报式长篇大论）
    #[serde(default)]
    pub reply_length: AssistantReplyLength,
    /// 会话未显式选择角色时使用的角色卡
    #[serde(default = "default_assistant_character_id")]
    pub default_character_id: String,
    /// 语音输入模式（默认 `Auto`）
    #[serde(default)]
    pub voice_input_mode: AssistantVoiceInputMode,
    /// 语音转写完成后是否自动发送
    #[serde(default)]
    pub voice_auto_send: bool,
    /// 云端语音转写指定服务商 ID
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stt_provider_id: Option<String>,
    /// 云端语音转写指定模型名
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stt_model: Option<String>,
}

impl Default for AssistantConfig {
    fn default() -> Self {
        Self {
            persona_instruction: "你是贴吧 Prime 的日常浏览助手，回答中立、克制、有据；仅在用户需要时协助吧务与规则事务。".to_string(),
            mounted_lore_ids: Vec::new(),
            permissions: AssistantPermissions::default(),
            routing: ModelRoleRouting {
                assistant_provider_id: None,
                fast_filter_provider_id: None,
                deep_review_provider_id: None,
                vision_provider_id: None,
                fallback_provider_id: None,
                daily_token_budget: None,
            },
            memory_enabled: true,
            cross_chat_recall_enabled: true,
            thinking_display_policy: None,
            reply_length: AssistantReplyLength::default(),
            default_character_id: default_assistant_character_id(),
            voice_input_mode: AssistantVoiceInputMode::default(),
            voice_auto_send: false,
            stt_provider_id: None,
            stt_model: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActionConfirmCard {
    pub token: String,
    pub action_name: String,
    pub domain: AssistantPermissionDomain,
    pub title: String,
    pub summary: String,
    pub payload: serde_json::Value,
    pub status: String, // "pending" | "confirmed" | "cancelled" | "expired"
    pub expires_at: DateTime<Utc>,
}

/// 用户在助手对话中附带的图片输入（data URL，最多 4 张）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantImageInput {
    pub data_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

/// 持久化在对话消息中的图片附件摘要（用于前端回显）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantImageAttachment {
    pub data_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantChatRequest {
    pub session_id: Option<String>,
    pub message: String,
    /// 当前上下文（用户正在看的贴吧/帖子/用户/内嵌网页摘要）
    pub context: Option<serde_json::Value>,
    /// 用户附带提问的图片列表（最多 4 张）
    #[serde(default)]
    #[ts(as = "Option<Vec<AssistantImageInput>>", optional)]
    pub images: Vec<AssistantImageInput>,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantChatMessage {
    pub id: String,
    pub session_id: String,
    pub role: String, // "user" | "assistant" | "tool"
    pub content: String,
    pub thinking: Option<String>,
    pub confirm_cards: Vec<ActionConfirmCard>,
    pub deep_links: Vec<DeepLinkCard>,
    #[serde(default)]
    pub tool_steps: Vec<crate::AssistantToolStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<AssistantImageAttachment>>", optional)]
    pub attachments: Vec<AssistantImageAttachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub swipes: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    #[ts(as = "Option<u32>", optional)]
    pub swipe_index: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<crate::TriggeredLoreRef>>", optional)]
    pub triggered_lore: Vec<crate::TriggeredLoreRef>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeepLinkCard {
    pub kind: String, // "user" | "thread" | "forum" | "rule" | "loop_ban" | "web"
    pub label: String,
    pub subtitle: String,
    pub target: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AuditEvent {
    pub id: String,
    pub actor: String, // "user" | "assistant" | "patrol" | "loop_ban"
    pub action: String,
    pub target: String,
    pub ok: bool,
    pub detail: String,
    pub created_at: DateTime<Utc>,
}
