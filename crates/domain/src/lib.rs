use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub mod account;
pub mod analysis;
pub mod api;
pub mod archive;
pub mod assistant;
pub mod dossier;
pub mod forum;
pub mod messages;
pub mod moderation;
pub mod notification;
pub mod automation;
pub mod rp;
pub mod rules;
pub mod sign;
pub mod user;

pub use account::*;
pub use analysis::*;
pub use api::*;
pub use archive::*;
pub use assistant::*;
pub use dossier::*;
pub use forum::*;
pub use messages::*;
pub use moderation::*;
pub use notification::*;
pub use automation::*;
pub use rp::*;
pub use rules::*;
// Avoid root-level collision with legacy `tieba_prime_tieba::gateway::SignForumOutcome`.
pub use sign::{
    SignAccountStatus, SignAllRequest, SignConfig, SignForumItem, SignForumListSnapshot,
    SignForumRequest, SignForumStatus, SignLogEntry, SignProgressEvent, SignRunResult,
    UpdateSignConfigRequest,
};
pub use user::*;

/// 原生发新主题帖请求（对应 `POST /api/forums/{fid}/threads`）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateThreadRequest {
    #[serde(default)]
    pub fname: String,
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub account_id: Option<String>,
}

/// 原生发新主题帖结果
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateThreadResult {
    pub tid: i64,
    pub pid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub message: String,
}

fn default_tool_step_status() -> String {
    "done".to_string()
}

/// 助手单次工具执行轨迹（随助手回复持久化，切换历史对话时仍可查看）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantToolStep {
    pub tool_name: String,
    pub label: String,
    pub summary: String,
    pub ok: bool,
    /// 步骤状态："running" | "done" | "error" | "confirm"
    #[serde(default = "default_tool_step_status")]
    #[ts(as = "Option<String>", optional)]
    pub status: String,
    /// 人类可读中文入参摘要
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub input_summary: Option<String>,
    /// 人类可读中文结果摘要
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub output_summary: Option<String>,
    /// 单步实际执行耗时（毫秒）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub duration_ms: Option<u64>,
    /// 失败时的简洁自然中文说明
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// 长期记忆分类
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AssistantMemoryCategory {
    Preference,
    Identity,
    Workflow,
    Fact,
}

/// 助手长期记忆条目
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantMemoryItem {
    pub id: String,
    pub category: AssistantMemoryCategory,
    pub content: String,
    pub source_session_id: Option<String>,
    pub enabled: bool,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// 新增长期记忆请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateAssistantMemoryRequest {
    pub category: AssistantMemoryCategory,
    pub content: String,
}

/// 更新长期记忆请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateAssistantMemoryRequest {
    #[serde(default)]
    pub category: Option<AssistantMemoryCategory>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// 动态用户侧写
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantUserProfile {
    pub summary: String,
    pub updated_at: Option<chrono::DateTime<chrono::Utc>>,
    pub auto_generated: bool,
    pub memory_count: u32,
}

/// 更新用户侧写请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateAssistantUserProfileRequest {
    pub summary: String,
}

/// 助手历史对话摘要
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantSessionSummary {
    pub session_id: String,
    pub title: String,
    pub preview: String,
    pub message_count: u32,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// 重命名助手历史对话请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateAssistantSessionRequest {
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckStatus {
    UpToDate,
    UpdateAvailable,
    NoRelease,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum UpdateAssetPlatform {
    WindowsSetup,
    WindowsPortable,
    WindowsZip,
    LinuxAppImage,
    LinuxDeb,
    MacosDmg,
    AndroidApk,
    Checksums,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct UpdateAssetInfo {
    pub name: String,
    pub size: u64,
    pub download_url: String,
    pub platform: UpdateAssetPlatform,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct UpdateCheckResult {
    pub status: UpdateCheckStatus,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub has_update: bool,
    pub release_name: Option<String>,
    pub release_url: String,
    pub published_at: Option<String>,
    pub release_notes: Option<String>,
    pub assets: Vec<UpdateAssetInfo>,
    pub recommended_asset: Option<UpdateAssetInfo>,
    pub checksums_url: Option<String>,
    pub checked_at: String,
    pub cached: bool,
    pub source: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct UpdatePreferences {
    pub auto_check: bool,
    pub skipped_version: Option<String>,
    pub mirror_prefix: Option<String>,
}

impl Default for UpdatePreferences {
    fn default() -> Self {
        Self {
            auto_check: true,
            skipped_version: None,
            mirror_prefix: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_assistant_permissions_are_global_with_safe_confirm() {
        let perms = AssistantPermissions::default();
        assert!(!perms.read_only_lock);
        assert_eq!(
            perms.policy_for(AssistantPermissionDomain::BrowseRead),
            PermissionPolicy::Direct
        );
        assert_eq!(
            perms.policy_for(AssistantPermissionDomain::ModerationWrite),
            PermissionPolicy::Confirm
        );
        assert_eq!(
            perms.policy_for(AssistantPermissionDomain::RuleManagement),
            PermissionPolicy::Confirm
        );

        let mut locked = perms;
        locked.read_only_lock = true;
        assert_eq!(
            locked.policy_for(AssistantPermissionDomain::ModerationWrite),
            PermissionPolicy::Disabled
        );
        assert_eq!(
            locked.policy_for(AssistantPermissionDomain::BrowseRead),
            PermissionPolicy::Direct
        );
    }

    #[test]
    fn assistant_config_voice_fields_are_backward_compatible() {
        let legacy_json = serde_json::json!({
            "persona_instruction": "默认人设",
            "mounted_lore_ids": [],
            "permissions": AssistantPermissions::default(),
            "routing": {
                "assistant_provider_id": null,
                "fast_filter_provider_id": null,
                "deep_review_provider_id": null,
                "vision_provider_id": null,
                "fallback_provider_id": null,
                "daily_token_budget": null
            }
        });
        let cfg: AssistantConfig = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(cfg.voice_input_mode, AssistantVoiceInputMode::Auto);
        assert!(!cfg.voice_auto_send);
        assert_eq!(cfg.stt_provider_id, None);
        assert_eq!(cfg.stt_model, None);

        let serialized = serde_json::to_value(&cfg).unwrap();
        assert_eq!(serialized["voice_input_mode"], "auto");
        assert_eq!(serialized["voice_auto_send"], false);
        assert!(serialized.get("stt_provider_id").is_none());
        assert!(serialized.get("stt_model").is_none());

        for (raw, expected) in [
            ("\"auto\"", AssistantVoiceInputMode::Auto),
            ("\"cloud\"", AssistantVoiceInputMode::Cloud),
            ("\"native\"", AssistantVoiceInputMode::Native),
        ] {
            let parsed: AssistantVoiceInputMode = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), raw);
        }

        let req_val = serde_json::json!({
            "audio_base64": "AAAA",
            "mime_type": "audio/webm"
        });
        let req: TranscribeAudioRequest = serde_json::from_value(req_val).unwrap();
        assert_eq!(req.audio_base64, "AAAA");
        assert_eq!(req.mime_type, "audio/webm");
        assert_eq!(req.filename, None);
        assert_eq!(req.language, None);
        assert_eq!(req.provider_id, None);
        assert_eq!(req.model, None);
        let req_out = serde_json::to_value(&req).unwrap();
        assert!(req_out.get("filename").is_none());
        assert!(req_out.get("provider_id").is_none());
    }
}
