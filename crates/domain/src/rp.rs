//! 统一 SillyTavern 兼容 AI 助手角色扮演（RP）领域模型：
//! 直接复用 `LoreEntry`、`LorePosition`、`LoreRole`、`PromptStep`、`TextCleaner`，
//! 仅定义 genuinely 新增的角色卡、用户人设、预设、采样参数、世界书包元信息、会话状态与预览结构。

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    AssistantPermissions, LoreEntry, LorePosition, LoreRole, PermissionPolicy, PromptStep,
    TextCleaner,
};

fn default_scan_depth() -> u32 {
    4
}

fn default_token_budget() -> u32 {
    1200
}

fn default_authors_note_depth() -> u32 {
    4
}

fn default_fuzzy_top_k() -> u32 {
    2
}

fn default_fuzzy_threshold() -> f32 {
    0.35
}

/// 世界书非关键词模糊召回模式
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LoreFuzzyMode {
    /// 关闭模糊召回（仅蓝灯常驻 + 绿灯关键词）
    #[default]
    Off,
    /// 本地 5 层防误触高 IDF 加权 BM25 模糊召回（零额外 LLM 成本）
    LocalBm25,
    /// 本地 BM25 候选 + 轻量 LLM 精排（失败自动回退 LocalBm25）
    HybridLlm,
}

/// 预设级权限覆盖（只能向更严格方向收紧，绝不能突破全局权限上限或 `read_only_lock`）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpPresetPermissions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browse_read: Option<PermissionPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_annotation: Option<PermissionPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moderation_write: Option<PermissionPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_ban_write: Option<PermissionPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_management: Option<PermissionPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notification_config: Option<PermissionPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedded_browser: Option<PermissionPolicy>,
}

fn permission_strictness_rank(policy: PermissionPolicy) -> u8 {
    match policy {
        PermissionPolicy::Direct => 0,
        PermissionPolicy::Confirm => 1,
        PermissionPolicy::Disabled => 2,
    }
}

/// 取全局策略与预设覆盖策略中更严格的一方（严格度：`Disabled(2) > Confirm(1) > Direct(0)`）
pub fn clamp_permission_policy(
    global: PermissionPolicy,
    override_policy: Option<PermissionPolicy>,
) -> PermissionPolicy {
    match override_policy {
        Some(ov) if permission_strictness_rank(ov) > permission_strictness_rank(global) => ov,
        _ => global,
    }
}

/// 将预设权限覆盖严格钳制在全局权限天花板内，并始终保留 `global.read_only_lock`
pub fn effective_assistant_permissions(
    global: &AssistantPermissions,
    preset: Option<&RpPresetPermissions>,
) -> AssistantPermissions {
    let Some(p) = preset else {
        return global.clone();
    };
    AssistantPermissions {
        read_only_lock: global.read_only_lock,
        browse_read: clamp_permission_policy(global.browse_read, p.browse_read),
        local_annotation: if global.read_only_lock {
            PermissionPolicy::Disabled
        } else {
            clamp_permission_policy(global.local_annotation, p.local_annotation)
        },
        moderation_write: if global.read_only_lock {
            PermissionPolicy::Disabled
        } else {
            clamp_permission_policy(global.moderation_write, p.moderation_write)
        },
        loop_ban_write: if global.read_only_lock {
            PermissionPolicy::Disabled
        } else {
            clamp_permission_policy(global.loop_ban_write, p.loop_ban_write)
        },
        rule_management: if global.read_only_lock {
            PermissionPolicy::Disabled
        } else {
            clamp_permission_policy(global.rule_management, p.rule_management)
        },
        notification_config: if global.read_only_lock {
            PermissionPolicy::Disabled
        } else {
            clamp_permission_policy(global.notification_config, p.notification_config)
        },
        embedded_browser: clamp_permission_policy(global.embedded_browser, p.embedded_browser),
    }
}

/// 可选采样参数覆盖（未设置字段保持模型供应商默认值）
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpSamplingParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_p: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_penalty: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_penalty: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repetition_penalty: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    /// 上下文长度上限（对齐 SillyTavern `openai_max_context`）：设置后按「上下文 - 输出预留」从新到旧装入聊天历史
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_context: Option<u32>,
    #[serde(default)]
    pub stop: Vec<String>,
}

/// 对话预设（直接复用 `PromptStep` 编排提示词段，通过 `cleaner_ids` 绑定 `TextCleaner`）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpPreset {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub is_builtin: bool,
    #[serde(default)]
    pub steps: Vec<PromptStep>,
    #[serde(default)]
    pub sampling: RpSamplingParams,
    #[serde(default)]
    pub cleaner_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<RpPresetPermissions>,
    #[serde(default)]
    pub thinking_display: Option<String>,
    /// 回复篇幅覆盖：`None` 表示跟随全局助手配置（`AssistantConfig::reply_length`），
    /// 否则直接覆盖为 `short`（短聊）/ `balanced`（适中）/ `detailed`（详聊）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_length: Option<crate::AssistantReplyLength>,
    #[serde(default)]
    pub updated_at: i64,
}

/// 角色卡（兼容 SillyTavern Character Card V2 / V3）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpCharacterCard {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub avatar_data_url: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub personality: String,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub first_mes: String,
    #[serde(default)]
    pub alternate_greetings: Vec<String>,
    #[serde(default)]
    pub mes_example: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub post_history_instructions: String,
    #[serde(default)]
    pub creator: String,
    #[serde(default)]
    pub creator_notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub bound_lore_pack_ids: Vec<String>,
    #[serde(default)]
    pub cleaner_ids: Vec<String>,
    /// 会话未显式选择预设时，该角色默认使用的预设
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default_preset_id: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

/// 用户人设（对应 `{{user}}`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpUserPersona {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub avatar_data_url: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub updated_at: i64,
}

/// 世界书包轻量元信息（按 `pack_id` 聚合统一 `LoreEntry` 词条）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpLorePackMeta {
    pub pack_id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_scan_depth")]
    pub scan_depth: u32,
    #[serde(default = "default_token_budget")]
    pub token_budget: u32,
    #[serde(default)]
    pub recursive_scanning: bool,
    #[serde(default)]
    pub fuzzy_mode: LoreFuzzyMode,
    #[serde(default = "default_fuzzy_top_k")]
    pub fuzzy_top_k: u32,
    #[serde(default = "default_fuzzy_threshold")]
    pub fuzzy_threshold: f32,
    pub updated_at: i64,
}

/// 统一世界书包列表摘要（聚合 `rp_lore_packs` 元信息与 `LoreEntry` 词条统计）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpLorePackSummary {
    pub pack_id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_scan_depth")]
    pub scan_depth: u32,
    #[serde(default = "default_token_budget")]
    pub token_budget: u32,
    #[serde(default)]
    pub recursive_scanning: bool,
    #[serde(default)]
    pub fuzzy_mode: LoreFuzzyMode,
    #[serde(default = "default_fuzzy_top_k")]
    pub fuzzy_top_k: u32,
    #[serde(default = "default_fuzzy_threshold")]
    pub fuzzy_threshold: f32,
    pub entry_count: u32,
    pub enabled_count: u32,
    pub constant_count: u32,
    pub updated_at: i64,
}

/// 内置默认助手角色卡 ID（与 `AssistantConfig.persona_instruction` 双向同步）
pub const DEFAULT_ASSISTANT_CHARACTER_ID: &str = "builtin-assistant";
/// 内置默认助手预设 ID
pub const DEFAULT_ASSISTANT_PRESET_ID: &str = "builtin-default";
/// 内置角色卡工坊预设 ID
pub const BUILTIN_RP_WORKSHOP_PRESET_ID: &str = "builtin-rp-workshop";
/// 内置 Amadeus 牧濑红莉栖专属预设 ID
pub const BUILTIN_KURISU_PRESET_ID: &str = "builtin-kurisu-preset";
/// 内置 Amadeus 牧濑红莉栖角色卡 ID
pub const BUILTIN_KURISU_CHARACTER_ID: &str = "builtin-kurisu";
/// 内置牧濑红莉栖 332 条世界书包 ID
pub const BUILTIN_KURISU_LORE_PACK_ID: &str = "builtin-kurisu-worldbook";
/// 内置默认助手兜底人设文案
pub const DEFAULT_ASSISTANT_PERSONA_FALLBACK: &str =
    "你是贴吧 Prime 的日常浏览助手，回答自然、克制、有据；需要时协助浏览、分析与吧务事务。";

/// 构造内置默认「贴吧助手」角色卡（将默认人设统一纳入角色卡概念）
pub fn builtin_default_character_card(persona_instruction: &str) -> RpCharacterCard {
    let desc = persona_instruction.trim();
    RpCharacterCard {
        id: DEFAULT_ASSISTANT_CHARACTER_ID.to_string(),
        name: "贴吧助手".to_string(),
        avatar_data_url: None,
        description: if desc.is_empty() {
            DEFAULT_ASSISTANT_PERSONA_FALLBACK.to_string()
        } else {
            desc.to_string()
        },
        personality: String::new(),
        scenario: String::new(),
        first_mes: String::new(),
        alternate_greetings: Vec::new(),
        mes_example: String::new(),
        system_prompt: String::new(),
        post_history_instructions: String::new(),
        creator: "Tieba Prime".to_string(),
        creator_notes: "系统内置默认助手角色卡，描述内容与「助手人设」设置双向同步。".to_string(),
        tags: vec!["内置".to_string(), "助手".to_string()],
        bound_lore_pack_ids: Vec::new(),
        cleaner_ids: Vec::new(),
        default_preset_id: Some(DEFAULT_ASSISTANT_PRESET_ID.to_string()),
        created_at: 0,
        updated_at: 0,
    }
}

/// 判断预设中指定 `marker` 步骤是否启用
pub fn preset_has_enabled_marker(preset: &RpPreset, marker: &str) -> bool {
    preset
        .steps
        .iter()
        .any(|s| s.enabled && s.marker.as_deref() == Some(marker))
}

impl Default for RpLorePackMeta {
    fn default() -> Self {
        Self {
            pack_id: String::new(),
            name: String::new(),
            description: String::new(),
            scan_depth: default_scan_depth(),
            token_budget: default_token_budget(),
            recursive_scanning: false,
            fuzzy_mode: LoreFuzzyMode::Off,
            fuzzy_top_k: default_fuzzy_top_k(),
            fuzzy_threshold: default_fuzzy_threshold(),
            updated_at: 0,
        }
    }
}

/// 角色私有世界书包前缀（整张卡导入时分配；仅在会话/角色显式挂载时参与匹配）
pub const RP_PRIVATE_LORE_PACK_PREFIX: &str = "rpx-";

/// 是否为角色私有世界书包：词条即使不共享给全局助手，挂载该包的角色对话仍可触发，
/// 且绝不进入全局助手知识、历史分析与吧务巡检
pub fn is_rp_private_lore_pack(pack_id: &str) -> bool {
    pack_id == BUILTIN_KURISU_LORE_PACK_ID || pack_id.starts_with(RP_PRIVATE_LORE_PACK_PREFIX)
}

/// Tieba Prime 原生整卡格式标识
pub const TIEBA_PRIME_CARD_FORMAT: &str = "tieba_prime_card_v1";

/// Tieba Prime 原生整卡（PNG `tpcard` 块）：角色卡 + 预设 + 世界书 + 正则脚本
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TiebaPrimeCardBundle {
    pub format: String,
    pub character: RpCharacterCard,
    #[serde(default)]
    pub preset: Option<RpPreset>,
    #[serde(default)]
    pub lore_packs: Vec<RpLorePackMeta>,
    #[serde(default)]
    pub lore_entries: Vec<LoreEntry>,
    #[serde(default)]
    pub cleaners: Vec<TextCleaner>,
}

/// 单条世界书词条在某会话内的粘性 / 冷却状态（按对话轮数计）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LoreTimerState {
    pub sticky_until_turn: u32,
    pub cooldown_until_turn: u32,
}

/// 单个助手会话的 RP 运行状态
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantSessionRpState {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub character_id: Option<String>,
    #[serde(default)]
    pub persona_id: Option<String>,
    #[serde(default)]
    pub preset_id: Option<String>,
    #[serde(default)]
    pub active_lore_pack_ids: Vec<String>,
    #[serde(default)]
    pub authors_note: String,
    #[serde(default = "default_authors_note_depth")]
    pub authors_note_depth: u32,
    #[serde(default)]
    pub authors_note_role: LoreRole,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// 世界书词条 ID → 粘性 / 冷却计时（由服务端维护）
    #[serde(default)]
    pub lore_timers: HashMap<String, LoreTimerState>,
    /// 已完成的对话轮数（由服务端维护）
    #[serde(default)]
    pub turn_count: u32,
    #[serde(default)]
    pub updated_at: i64,
}

impl Default for AssistantSessionRpState {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            character_id: None,
            persona_id: None,
            preset_id: None,
            active_lore_pack_ids: Vec::new(),
            authors_note: String::new(),
            authors_note_depth: default_authors_note_depth(),
            authors_note_role: LoreRole::System,
            vars: BTreeMap::new(),
            lore_timers: HashMap::new(),
            turn_count: 0,
            updated_at: 0,
        }
    }
}

/// 单条命中的统一词库/世界书引用
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TriggeredLoreRef {
    pub entry_id: String,
    #[serde(default)]
    pub pack_id: Option<String>,
    pub title: String,
    /// `"constant"`（常驻蓝灯）| `"sticky"`（粘性延续）| `"selective"`（关键词绿灯）| `"fuzzy_bm25"`（本地模糊紫灯）| `"fuzzy_llm"`（混合精排紫灯）
    pub mode: String,
    pub position: LorePosition,
    pub estimated_tokens: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Prompt 预览单条消息
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpPromptPreviewMessage {
    pub role: String,
    pub source: String,
    pub content: String,
    pub estimated_tokens: u32,
}

/// Prompt 组装实时透视结果
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RpPromptPreview {
    #[serde(default)]
    pub messages: Vec<RpPromptPreviewMessage>,
    pub total_estimated_tokens: u32,
    /// 本次装配生效的上下文长度上限（未限制时为空）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_context: Option<u32>,
    #[serde(default)]
    pub triggered_lore: Vec<TriggeredLoreRef>,
    #[serde(default)]
    pub active_character_name: Option<String>,
    #[serde(default)]
    pub active_preset_name: Option<String>,
    #[serde(default)]
    pub tieba_tools_enabled: bool,
    #[serde(default)]
    pub tieba_context_enabled: bool,
    #[serde(default)]
    pub rp_builder_enabled: bool,
    #[serde(default)]
    pub web_search_enabled: bool,
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::{
        AssistantChatMessage, LoreEntry, LoreSecondaryLogic, PromptStep, TextCleaner,
        TextCleanerStage,
    };

    #[test]
    fn unified_rules_structs_deserialize_legacy_json() {
        let legacy_lore = r#"{
            "id": "l1",
            "title": "旧版词条",
            "category": "规则",
            "enabled": true,
            "always_active": false,
            "primary_keywords": ["foo"],
            "secondary_keywords": [],
            "secondary_logic": "and_any",
            "is_regex": false,
            "priority": 50,
            "content": "内容",
            "shared_with_assistant": true,
            "updated_at": "2026-01-01T00:00:00Z"
        }"#;
        let lore: LoreEntry = serde_json::from_str(legacy_lore).unwrap();
        assert_eq!(lore.position, LorePosition::BeforeChar);
        assert_eq!(lore.depth, 4);
        assert_eq!(lore.role, LoreRole::System);
        assert!(!lore.case_sensitive);
        assert!(!lore.match_whole_words);
        assert_eq!(lore.probability, 100);
        assert_eq!(lore.secondary_logic, LoreSecondaryLogic::AndAny);

        let legacy_cleaner = r#"{
            "id": "c1",
            "name": "旧清洗",
            "enabled": true,
            "stage": "pre_match",
            "pattern": "a",
            "replacement": "b",
            "is_regex": false,
            "order": 1
        }"#;
        let cleaner: TextCleaner = serde_json::from_str(legacy_cleaner).unwrap();
        assert_eq!(cleaner.stage, TextCleanerStage::PreMatch);
        assert!(cleaner.trim_strings.is_empty());
        assert_eq!(cleaner.min_depth, None);
        assert_eq!(cleaner.max_depth, None);
        assert_eq!(cleaner.pack_id, None);

        let legacy_step = r#"{
            "id": "s1",
            "name": "旧步骤",
            "role": "system",
            "enabled": true,
            "pinned_position": "top",
            "content": "hi",
            "order": 0
        }"#;
        let step: PromptStep = serde_json::from_str(legacy_step).unwrap();
        assert_eq!(step.marker, None);
        assert_eq!(step.injection_depth, 0);
        assert_eq!(step.injection_order, 100);
    }

    #[test]
    fn assistant_message_rp_fields_are_backward_compatible() {
        let legacy_json = r#"{
            "id": "m1",
            "session_id": "s1",
            "role": "assistant",
            "content": "你好",
            "thinking": null,
            "confirm_cards": [],
            "deep_links": [],
            "created_at": "2026-01-01T00:00:00Z"
        }"#;
        let msg: AssistantChatMessage = serde_json::from_str(legacy_json).unwrap();
        assert!(msg.swipes.is_empty());
        assert_eq!(msg.swipe_index, 0);
        assert!(msg.triggered_lore.is_empty());

        let encoded = serde_json::to_value(&msg).unwrap();
        assert!(encoded.get("swipes").is_none());
        assert!(encoded.get("swipe_index").is_none());
        assert!(encoded.get("triggered_lore").is_none());

        let mut with_rp = msg;
        with_rp.swipes = vec!["你好".into(), "嗨！".into()];
        with_rp.swipe_index = 1;
        with_rp.triggered_lore = vec![TriggeredLoreRef {
            entry_id: "e1".into(),
            pack_id: Some("p1".into()),
            title: "背景".into(),
            mode: "constant".into(),
            position: LorePosition::BeforeChar,
            estimated_tokens: 42,
            score: None,
            reason: None,
        }];
        with_rp.created_at = Utc::now();
        let roundtrip: AssistantChatMessage =
            serde_json::from_str(&serde_json::to_string(&with_rp).unwrap()).unwrap();
        assert_eq!(roundtrip.swipes.len(), 2);
        assert_eq!(roundtrip.swipe_index, 1);
        assert_eq!(roundtrip.triggered_lore.len(), 1);
    }

    #[test]
    fn preset_permissions_strictly_clamp_against_global_ceiling_and_lock() {
        let global = AssistantPermissions {
            read_only_lock: false,
            browse_read: PermissionPolicy::Direct,
            local_annotation: PermissionPolicy::Confirm,
            moderation_write: PermissionPolicy::Confirm,
            loop_ban_write: PermissionPolicy::Disabled,
            rule_management: PermissionPolicy::Direct,
            notification_config: PermissionPolicy::Confirm,
            embedded_browser: PermissionPolicy::Direct,
        };
        let preset = RpPresetPermissions {
            browse_read: Some(PermissionPolicy::Confirm),
            local_annotation: Some(PermissionPolicy::Direct), // tries to escalate -> clamped to Confirm
            moderation_write: Some(PermissionPolicy::Direct), // tries to escalate -> clamped to Confirm
            loop_ban_write: Some(PermissionPolicy::Direct),   // tries to escalate -> clamped to Disabled
            rule_management: Some(PermissionPolicy::Disabled), // narrows -> Disabled
            notification_config: None,                         // inherits Confirm
            embedded_browser: Some(PermissionPolicy::Confirm), // narrows -> Confirm
        };
        let eff = effective_assistant_permissions(&global, Some(&preset));
        assert_eq!(eff.browse_read, PermissionPolicy::Confirm);
        assert_eq!(eff.local_annotation, PermissionPolicy::Confirm);
        assert_eq!(eff.moderation_write, PermissionPolicy::Confirm);
        assert_eq!(eff.loop_ban_write, PermissionPolicy::Disabled);
        assert_eq!(eff.rule_management, PermissionPolicy::Disabled);
        assert_eq!(eff.notification_config, PermissionPolicy::Confirm);
        assert_eq!(eff.embedded_browser, PermissionPolicy::Confirm);
        assert!(!eff.read_only_lock);

        // read_only_lock = true overrides even Direct preset writes
        let locked_global = AssistantPermissions {
            read_only_lock: true,
            ..AssistantPermissions::default()
        };
        let permissive_preset = RpPresetPermissions {
            moderation_write: Some(PermissionPolicy::Direct),
            rule_management: Some(PermissionPolicy::Direct),
            loop_ban_write: Some(PermissionPolicy::Direct),
            local_annotation: Some(PermissionPolicy::Direct),
            notification_config: Some(PermissionPolicy::Direct),
            ..Default::default()
        };
        let locked_eff = effective_assistant_permissions(&locked_global, Some(&permissive_preset));
        assert!(locked_eff.read_only_lock);
        assert_eq!(locked_eff.moderation_write, PermissionPolicy::Disabled);
        assert_eq!(locked_eff.rule_management, PermissionPolicy::Disabled);
        assert_eq!(locked_eff.loop_ban_write, PermissionPolicy::Disabled);
        assert_eq!(locked_eff.local_annotation, PermissionPolicy::Disabled);
        assert_eq!(locked_eff.notification_config, PermissionPolicy::Disabled);
        assert_eq!(locked_eff.browse_read, PermissionPolicy::Direct);
    }
}
