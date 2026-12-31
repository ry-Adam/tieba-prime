use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RuleScope {
    /// 逛吧显示控制（任何贴吧可用：隐藏/折叠/淡化/打徽章）
    BrowseControl,
    /// 兴趣雷达（蹲好帖/指定话题提醒）
    InterestRadar,
    /// 吧务自动巡检（仅管辖吧：标黄/待审/删帖/封禁/循封）
    ForumPatrol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TextCleanerStage {
    PreMatch,
    PostModel,
    UserInput,
    AiPrompt,
    AiDisplay,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TextCleaner {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub stage: TextCleanerStage,
    pub pattern: String,
    pub replacement: String,
    pub is_regex: bool,
    pub order: i32,
    #[serde(default)]
    pub trim_strings: Vec<String>,
    #[serde(default)]
    pub min_depth: Option<u32>,
    #[serde(default)]
    pub max_depth: Option<u32>,
    /// 可选关联来源包 ID（例如从角色卡或预设导入的正则脚本）
    #[serde(default)]
    pub pack_id: Option<String>,
}

fn default_prompt_injection_order() -> i32 {
    100
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PromptStep {
    pub id: String,
    pub name: String,
    pub role: String, // "system" | "user" | "assistant"
    pub enabled: bool,
    /// "top" | "before_context" | "after_context" | "bottom" | "at_depth"
    pub pinned_position: String,
    pub content: String,
    pub order: i32,
    /// 可选 SillyTavern 风格占位符标记：
    /// `charDescription` | `charPersonality` | `scenario` | `personaDescription`
    /// | `worldInfoBefore` | `worldInfoAfter` | `dialogueExamples` | `chatHistory`
    /// | `authorsNote` | `postHistoryInstructions`
    #[serde(default)]
    pub marker: Option<String>,
    /// 当 `pinned_position == "at_depth"` 时距对话末尾的消息深度（0 为最底部）
    #[serde(default)]
    pub injection_depth: u32,
    #[serde(default = "default_prompt_injection_order")]
    pub injection_order: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LoreSecondaryLogic {
    #[default]
    AndAny,
    AndAll,
    NotAny,
    NotAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LorePosition {
    #[default]
    BeforeChar,
    AfterChar,
    AtDepth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LoreRole {
    #[default]
    System,
    User,
    Assistant,
}

impl LoreRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LoreScope {
    #[default]
    Global,
    Forum,
}

fn default_true() -> bool {
    true
}

fn default_lore_depth() -> u32 {
    4
}

fn default_lore_probability() -> u8 {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LoreEntry {
    pub id: String,
    pub title: String,
    pub category: String,
    pub enabled: bool,
    pub always_active: bool,
    pub primary_keywords: Vec<String>,
    pub secondary_keywords: Vec<String>,
    pub secondary_logic: LoreSecondaryLogic,
    pub is_regex: bool,
    pub priority: i32,
    pub content: String,
    /// 是否同时挂载给全局 AI 助手参考
    pub shared_with_assistant: bool,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub scope: LoreScope,
    #[serde(default)]
    pub fid: Option<i64>,
    #[serde(default)]
    pub pack_id: Option<String>,
    #[serde(default)]
    pub builtin_version: u32,
    #[serde(default)]
    pub user_modified: bool,
    #[serde(default = "default_true")]
    pub shared_with_analysis: bool,
    #[serde(default)]
    pub positive_examples: Vec<String>,
    #[serde(default)]
    pub negative_examples: Vec<String>,
    #[serde(default)]
    pub position: LorePosition,
    #[serde(default = "default_lore_depth")]
    pub depth: u32,
    #[serde(default)]
    pub role: LoreRole,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub match_whole_words: bool,
    #[serde(default = "default_lore_probability")]
    pub probability: u8,
    /// 若为 true，此条目不会被其他条目的递归扫描文本激活（仅匹配原始对话窗口）
    #[serde(default)]
    pub exclude_recursion: bool,
    /// 若为 true，此条目被激活后其正文不会再触发其他条目的递归扫描
    #[serde(default)]
    pub prevent_recursion: bool,
    /// 触发后继续保持注入的后续对话轮数（0 关闭）
    #[serde(default)]
    #[ts(as = "Option<u32>", optional)]
    pub sticky: u32,
    /// 粘性结束（或无粘性时触发）后禁止再次触发的对话轮数（0 关闭）
    #[serde(default)]
    #[ts(as = "Option<u32>", optional)]
    pub cooldown: u32,
    /// 会话对话轮数达到该值前不触发（0 关闭）
    #[serde(default)]
    #[ts(as = "Option<u32>", optional)]
    pub delay: u32,
}

impl Default for LoreEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            category: String::new(),
            enabled: true,
            always_active: false,
            primary_keywords: Vec::new(),
            secondary_keywords: Vec::new(),
            secondary_logic: LoreSecondaryLogic::AndAny,
            is_regex: false,
            priority: 50,
            content: String::new(),
            shared_with_assistant: true,
            updated_at: Utc::now(),
            scope: LoreScope::Global,
            fid: None,
            pack_id: None,
            builtin_version: 0,
            user_modified: false,
            shared_with_analysis: true,
            positive_examples: Vec::new(),
            negative_examples: Vec::new(),
            position: LorePosition::BeforeChar,
            depth: default_lore_depth(),
            role: LoreRole::System,
            case_sensitive: false,
            match_whole_words: false,
            probability: default_lore_probability(),
            exclude_recursion: false,
            prevent_recursion: false,
            sticky: 0,
            cooldown: 0,
            delay: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum KnowledgePackCategory {
    Core,
    Circle,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KnowledgePackSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: KnowledgePackCategory,
    pub default_enabled: bool,
    pub enabled: bool,
    pub entry_count: usize,
    pub modified_count: usize,
    pub version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KnowledgePacksResponse {
    pub fid: Option<i64>,
    pub forum_summary: String,
    pub packs: Vec<KnowledgePackSummary>,
    pub forum_entry_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ToggleKnowledgePackRequest {
    #[serde(default)]
    pub fid: Option<i64>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TeachKnowledgeRequest {
    #[serde(default)]
    pub fid: Option<i64>,
    pub instruction: String,
    #[serde(default)]
    pub sample_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TeachKnowledgeResponse {
    pub drafts: Vec<LoreEntry>,
    pub forum_summary_suggestion: Option<String>,
    pub used_llm: bool,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct QuickCondition {
    pub keywords: Vec<String>,
    pub regex_patterns: Vec<String>,
    pub max_author_level: Option<u32>,
    pub min_author_level: Option<u32>,
    pub ip_locations: Vec<String>,
    pub user_tags: Vec<String>,
    pub content_types: Vec<String>, // "thread" | "post" | "comment"
    pub has_images: Option<bool>,
    pub has_external_links: Option<bool>,
    /// 主题帖创建距今天数下限（防挖坟）
    #[serde(default)]
    pub min_thread_age_days: Option<u32>,
    /// 主题帖最后活跃距今天数下限（防挖坟，须与 min_thread_age_days 同时评估且默认豁免置顶/精华）
    #[serde(default)]
    pub min_inactive_days: Option<u32>,
    /// 连楼刷屏滑窗阈值（窗口内同作者连续/复读回复达到该次数命中）
    #[serde(default)]
    pub flood_max_replies: Option<u32>,
    /// 连楼刷屏滑动窗口秒数
    #[serde(default)]
    pub flood_window_secs: Option<u32>,
    /// 是否启用本地图片二维码检测（默认关闭，仅巡检按需触发）
    #[serde(default)]
    pub detect_qr_code: bool,
    /// 匹配二维码解码文本的关键词或简单规则
    #[serde(default)]
    pub qr_content_patterns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleActionConfig {
    /// 前台逛吧表现：normal / dimmed / collapsed / hidden / highlighted
    pub display_mode: Option<String>,
    pub badge_label: Option<String>,
    pub badge_tone: Option<String>,
    /// 后台吧务动作：none / review / delete / delete_and_block / block_only / add_loop_ban
    pub moderation_action: String,
    pub block_days: Option<u32>,
    pub cascade_thread_if_op: bool,
    pub reason_template: String,
    pub notify_event: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RulePreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub scope: RuleScope,
    pub enabled: bool,
    /// 仅记录不实际删封的演练模式
    pub dry_run: bool,
    /// 绑定的贴吧 ID 列表（空表示全局默认适用）
    pub forum_fids: Vec<i64>,
    pub quick_condition: QuickCondition,
    pub use_ai_review: bool,
    pub model_role: String, // "fast" | "deep" | "vision"
    pub auto_execute_confidence: f32,
    pub review_confidence: f32,
    pub max_actions_per_10min: u32,
    pub steps: Vec<PromptStep>,
    pub action: RuleActionConfig,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleTestRequest {
    pub preset_id: Option<String>,
    pub preset_override: Option<RulePreset>,
    #[serde(default)]
    pub fid: Option<i64>,
    pub forum_name: String,
    pub thread_title: String,
    pub parent_content: Option<String>,
    pub content: String,
    pub author_name: String,
    pub author_level: u32,
    pub author_ip: String,
    pub run_model: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PromptBlockPreview {
    pub name: String,
    pub role: String,
    pub estimated_tokens: u32,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiVerdict {
    pub violated: bool,
    pub category: String,
    pub confidence: f32,
    pub suggested_action: String,
    pub reason: String,
    pub thinking: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleTestResult {
    pub cleaned_content: String,
    pub quick_filter_matched: bool,
    pub matched_lore_ids: Vec<String>,
    pub matched_lore_titles: Vec<String>,
    pub prompt_blocks: Vec<PromptBlockPreview>,
    pub total_estimated_tokens: u32,
    pub verdict: Option<AiVerdict>,
    pub final_action: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ReviewItemStatus {
    Pending,
    Approved,
    Dismissed,
    AutoExecuted,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReviewQueueItem {
    pub id: String,
    pub fid: i64,
    pub fname: String,
    pub tid: i64,
    pub pid: Option<i64>,
    pub cid: Option<i64>,
    pub floor: Option<i64>,
    pub portrait: String,
    pub author_name: String,
    pub author_level: u32,
    pub thread_title: String,
    pub content: String,
    pub preset_name: String,
    pub matched_lore_titles: Vec<String>,
    pub category: String,
    pub confidence: f32,
    pub reason: String,
    pub suggested_action: String,
    pub suggested_block_days: Option<u32>,
    pub status: ReviewItemStatus,
    #[serde(default)]
    #[ts(optional)]
    pub account_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// 单条内容「验一下」就地透视请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InspectItemRequest {
    pub preset_id: Option<String>,
    pub preset_override: Option<RulePreset>,
    pub fid: i64,
    pub forum_name: String,
    pub tid: Option<i64>,
    pub pid: Option<i64>,
    pub thread_title: String,
    pub parent_content: Option<String>,
    pub content: String,
    pub content_type: Option<String>, // "thread" | "post" | "comment"
    pub author_name: String,
    pub author_level: u32,
    pub author_ip: String,
    #[serde(default)]
    pub user_tags: Vec<String>,
    #[serde(default)]
    pub has_images: bool,
    #[serde(default)]
    pub run_model: bool,
    #[serde(default)]
    pub force_refresh: bool,
    /// 作者是否为吧务或白名单用户；接口层由服务端重新核对，不采信客户端声明
    #[serde(default)]
    pub is_protected_user: bool,
}

/// 单条透明透视命中轨迹（仅含面向用户的自然中文描述）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InspectTraceHit {
    /// 阶段标识："cleaner" | "quick_condition" | "lore" | "cache" | "model"
    pub stage: String,
    pub label: String,
    pub detail: String,
}

/// 单条内容「验一下」就地透视结果
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InspectItemResponse {
    pub original_title: String,
    pub cleaned_title: String,
    pub original_content: String,
    pub cleaned_content: String,
    pub content_changed: bool,
    pub applied_cleaner_names: Vec<String>,
    pub quick_filter_matched: bool,
    pub quick_condition_hits: Vec<InspectTraceHit>,
    pub matched_lore_ids: Vec<String>,
    pub matched_lore_titles: Vec<String>,
    pub preset_id: String,
    pub preset_name: String,
    pub category: Option<String>,
    pub confidence: Option<f32>,
    pub suggested_action: String,
    pub final_action: String,
    pub reason: String,
    pub verdict: Option<AiVerdict>,
    pub cache_hit: bool,
    pub model_called: bool,
    pub elapsed_ms: u64,
    pub traces: Vec<InspectTraceHit>,
    /// 方案当前是否处于演练模式
    #[serde(default)]
    pub dry_run: bool,
    /// 关闭演练后会执行的动作；仅演练方案返回，只计算不执行
    #[serde(default)]
    pub live_action_preview: Option<String>,
    /// 已命中初筛但还没有智能复核结论
    #[serde(default)]
    pub awaiting_model_review: bool,
}

/// 批量回放对比状态（候选方案相对基线方案的变化）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ReplayDiffStatus {
    NewlyCaught,
    NewlyReleased,
    Escalated,
    Relaxed,
    Unchanged,
    /// 缺少可比的复核结论，不能断言有无变化
    Unverified,
}

/// 批量回放中的单条待检样本
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReplayItemInput {
    pub tid: i64,
    pub pid: Option<i64>,
    pub thread_title: String,
    pub parent_content: Option<String>,
    pub content: String,
    pub content_type: String, // "thread" | "post" | "comment"
    pub author_name: String,
    pub author_level: u32,
    pub author_ip: String,
    #[serde(default)]
    pub user_tags: Vec<String>,
    #[serde(default)]
    pub has_images: bool,
    #[serde(default)]
    pub is_protected_user: bool,
}

/// 拿本吧近期帖子批量回放对比请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReplayForumRequest {
    pub fid: i64,
    pub forum_name: String,
    pub preset_id: Option<String>,
    pub preset_override: Option<RulePreset>,
    pub baseline_preset_id: Option<String>,
    pub baseline_preset_override: Option<RulePreset>,
    /// 最多回放条数（上限 20）
    pub limit: Option<usize>,
    /// 是否仅对发生变化且未命中缓存的条目补跑模型
    #[serde(default)]
    pub run_model_for_changed: bool,
    /// 本次最多调用模型的次数（默认 8，上限 20）
    #[serde(default)]
    pub max_model_calls: Option<u32>,
    /// 可选直接提供样本；为空时由服务端拉取本吧最近帖子
    #[serde(default)]
    pub items: Vec<ReplayItemInput>,
}

/// 批量回放单条结果及改前改后对比
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReplayItemResult {
    pub tid: i64,
    pub pid: Option<i64>,
    pub thread_title: String,
    pub author_name: String,
    pub author_level: u32,
    pub content_preview: String,
    pub cleaned_preview: String,
    pub quick_filter_matched: bool,
    pub matched_lore_titles: Vec<String>,
    /// 当前方案结果分桶："auto" | "review" | "clean"
    pub candidate_bucket: String,
    pub candidate_action: String,
    pub candidate_reason: String,
    pub candidate_confidence: Option<f32>,
    pub baseline_bucket: Option<String>,
    pub baseline_action: Option<String>,
    pub baseline_reason: Option<String>,
    pub diff_status: ReplayDiffStatus,
    pub cache_hit: bool,
    pub model_called: bool,
    pub elapsed_ms: u64,
    /// 判定标准已修改，但本条没有新的复核结论
    #[serde(default)]
    pub prompt_changed_unverified: bool,
    /// 未复核、复核失败或未看图等情况的自然中文说明
    #[serde(default)]
    pub verification_note: Option<String>,
    /// 关闭演练后会执行的动作；仅演练方案返回，只计算不执行
    #[serde(default)]
    pub live_action_preview: Option<String>,
    /// 关闭演练后的结果分桶："auto" | "review" | "clean"
    #[serde(default)]
    pub live_bucket_preview: Option<String>,
}

/// 批量回放汇总统计
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReplaySummary {
    pub total_items: usize,
    pub auto_count: usize,
    pub review_count: usize,
    pub clean_count: usize,
    pub newly_caught: usize,
    pub newly_released: usize,
    pub escalated: usize,
    pub relaxed: usize,
    pub unchanged: usize,
    pub cache_hits: usize,
    pub model_calls: usize,
    pub estimated_daily_calls: u32,
    pub elapsed_ms: u64,
    /// 缺少可比复核结论的条数（不计入 `unchanged`）
    #[serde(default)]
    pub unverified: usize,
    /// 其中因判定标准已修改而待复核的条数
    #[serde(default)]
    pub prompt_changed_unverified: usize,
    /// 模型调用失败的次数
    #[serde(default)]
    pub model_failures: usize,
    /// 因达到本次调用上限而没有执行的复核次数
    #[serde(default)]
    pub model_calls_skipped: usize,
    /// 本次生效的模型调用上限
    #[serde(default)]
    pub max_model_calls: usize,
    /// 候选方案当前是否处于演练模式
    #[serde(default)]
    pub candidate_dry_run: bool,
    /// 关闭演练后会自动处置的条数
    #[serde(default)]
    pub live_auto_count: usize,
}

/// 批量回放完整响应
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReplayForumResponse {
    pub fid: i64,
    pub forum_name: String,
    pub candidate_preset_name: String,
    pub baseline_preset_name: Option<String>,
    pub summary: ReplaySummary,
    pub items: Vec<ReplayItemResult>,
}

/// 场景模板面向的身份角色
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TemplateAudience {
    Browser,
    Moderator,
}

/// 开箱即用的贴吧场景模板（逛吧滤镜 / 吧务巡检剧本）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleScenarioTemplate {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub audience: TemplateAudience,
    pub highlights: Vec<String>,
    pub preset: RulePreset,
    pub sample_lore: Vec<LoreEntry>,
    pub recommended_cleaners: Vec<String>,
}

fn default_remote_true() -> bool {
    true
}

fn default_remote_priority() -> i32 {
    50
}

/// 远端热更新知识包中的单条黑话/语境词条定义
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RemoteLoreEntrySpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub secondary_keywords: Vec<String>,
    pub content: String,
    #[serde(default)]
    pub positive_examples: Vec<String>,
    #[serde(default)]
    pub negative_examples: Vec<String>,
    #[serde(default = "default_remote_priority")]
    pub priority: i32,
    #[serde(default)]
    pub constant: bool,
    #[serde(default = "default_remote_true")]
    pub shared_with_analysis: bool,
    #[serde(default = "default_remote_true")]
    pub expose_to_assistant: bool,
}

/// 远端热更新知识词库包定义
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RemoteKnowledgePackSpec {
    pub id: String,
    pub name: String,
    pub category: KnowledgePackCategory,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub default_enabled: bool,
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<RemoteLoreEntrySpec>,
}

/// 远端热更新 AI 助手场景指南定义（仅提供自然语言引导，绝不扩展工具权限）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RemotePlaybookSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub trigger_keywords: Vec<String>,
    #[serde(default)]
    pub guidance_lines: Vec<String>,
    #[serde(default = "default_remote_priority")]
    pub priority: i32,
}

/// 远端热更新知识与助手场景包总清单（schema_version == 1）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RemoteKnowledgeBundle {
    pub schema_version: u32,
    pub version: String,
    #[serde(default)]
    pub updated_at: Option<String>,
    pub source_name: String,
    #[serde(default)]
    pub knowledge_packs: Vec<RemoteKnowledgePackSpec>,
    #[serde(default)]
    pub assistant_playbooks: Vec<RemotePlaybookSpec>,
    #[serde(default)]
    pub guidance_addendum: Option<String>,
}

/// 远端知识包与场景指南热同步配置
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KnowledgeSyncConfig {
    #[serde(default)]
    pub sync_url: Option<String>,
    #[serde(default)]
    pub auto_sync_enabled: bool,
}

/// 远端知识包与场景指南热同步实时状态
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KnowledgeSyncStatus {
    pub sync_url: Option<String>,
    pub auto_sync_enabled: bool,
    pub active_bundle_version: String,
    pub source_name: String,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub last_sync_status: String,
    pub last_sync_error: Option<String>,
    pub synced_pack_count: u32,
    pub synced_playbook_count: u32,
    pub builtin_pack_count: u32,
    pub builtin_playbook_count: u32,
}

/// 更新远端知识热同步配置请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateKnowledgeSyncConfigRequest {
    #[serde(default)]
    pub sync_url: Option<String>,
    #[serde(default)]
    pub auto_sync_enabled: bool,
}

/// 手动触发远端知识热同步请求
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TriggerKnowledgeSyncRequest {
    #[serde(default)]
    pub sync_url: Option<String>,
}
