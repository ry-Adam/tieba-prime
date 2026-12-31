use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use crate::forum::ThreadDetail;

/// 区分字段缺失（`None`）、显式置空（`Some(None)`）与传入数值（`Some(Some(v))`）
fn deserialize_double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

// -----------------------------------------------------------------------------
// 合规定时维护任务
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ThreadBumpStatus {
    Active,
    Paused,
    Completed,
    HaltedRisk,
    HaltedDeleted,
    HaltedMuted,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadBumpTask {
    pub id: String,
    pub account_id: String,
    pub fid: i64,
    pub fname: String,
    pub tid: i64,
    pub thread_title: String,
    pub interval_hours: u32,
    pub daily_cap: u32,
    pub max_rounds: Option<u32>,
    pub executed_rounds: u32,
    pub today_executed: u32,
    pub messages: Vec<String>,
    pub next_msg_index: u32,
    pub status: ThreadBumpStatus,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateThreadBumpRequest {
    pub account_id: Option<String>,
    pub fid: i64,
    pub fname: String,
    pub tid: i64,
    pub thread_title: String,
    pub interval_hours: u32,
    pub max_rounds: Option<u32>,
    pub messages: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PatchThreadBumpRequest {
    pub status: Option<ThreadBumpStatus>,
    pub interval_hours: Option<u32>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    #[ts(optional, type = "number | null")]
    pub max_rounds: Option<Option<u32>>,
    pub messages: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadBumpLogEntry {
    pub id: String,
    pub task_id: String,
    pub account_id: String,
    pub fid: i64,
    pub tid: i64,
    pub pid: Option<i64>,
    pub content_preview: String,
    pub status: String,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeleteThreadBumpResult {
    pub deleted: bool,
}

// -----------------------------------------------------------------------------
// 离线存档回读、增量同步与整帖图片导出
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ArchivedThreadSummary {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub author_name: String,
    pub post_count: u32,
    pub last_synced_floor: i64,
    pub last_synced_page: u32,
    pub last_synced_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OfflineThreadDetail {
    pub detail: ThreadDetail,
    pub is_offline_snapshot: bool,
    pub last_synced_at: DateTime<Utc>,
    pub last_synced_floor: i64,
    pub last_synced_page: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ArchiveSyncRequest {
    #[serde(default)]
    pub max_pages: Option<u32>,
    #[serde(default)]
    pub include_comments: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ArchiveSyncResult {
    pub tid: i64,
    pub added_posts: u32,
    pub last_synced_floor: i64,
    pub last_synced_page: u32,
    pub has_more: bool,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThreadImagesExportRequest {
    #[serde(default)]
    pub max_pages: Option<u32>,
    #[serde(default)]
    pub lz_only: bool,
}

// -----------------------------------------------------------------------------
// AI 帮写回复草稿（严守先审后发，仅生成可编辑草稿，绝不直接调用发帖接口）
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DraftReplyStyle {
    /// 理性科普/解答
    #[default]
    Helpful,
    /// 轻松交流
    Casual,
    /// 吧务公告/提醒
    Moderator,
    /// 问答/要点总结
    Summary,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DraftReplyRequest {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    #[serde(default)]
    pub reply_to_pid: Option<i64>,
    #[serde(default)]
    pub style: DraftReplyStyle,
    #[serde(default)]
    pub user_hint: Option<String>,
    #[serde(default)]
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DraftReplyResponse {
    pub draft: String,
    pub style: DraftReplyStyle,
    pub provider_name: String,
    pub model: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_bump_status_serializes_snake_case() {
        let cases = [
            (ThreadBumpStatus::Active, "\"active\""),
            (ThreadBumpStatus::Paused, "\"paused\""),
            (ThreadBumpStatus::Completed, "\"completed\""),
            (ThreadBumpStatus::HaltedRisk, "\"halted_risk\""),
            (ThreadBumpStatus::HaltedDeleted, "\"halted_deleted\""),
            (ThreadBumpStatus::HaltedMuted, "\"halted_muted\""),
            (ThreadBumpStatus::Failed, "\"failed\""),
        ];
        for (status, expected) in cases {
            assert_eq!(serde_json::to_string(&status).unwrap(), expected);
            let parsed: ThreadBumpStatus = serde_json::from_str(expected).unwrap();
            assert_eq!(parsed, status);
        }
    }

    #[test]
    fn patch_max_rounds_distinguishes_absent_null_and_value() {
        let absent: PatchThreadBumpRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(absent.max_rounds, None);

        let cleared: PatchThreadBumpRequest =
            serde_json::from_str(r#"{"max_rounds":null}"#).unwrap();
        assert_eq!(cleared.max_rounds, Some(None));

        let updated: PatchThreadBumpRequest = serde_json::from_str(r#"{"max_rounds":5}"#).unwrap();
        assert_eq!(updated.max_rounds, Some(Some(5)));
    }

    #[test]
    fn archive_requests_and_self_scan_warnings_default_safely() {
        let sync: ArchiveSyncRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(sync.max_pages, None);
        assert!(!sync.include_comments);

        let export: ThreadImagesExportRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(export.max_pages, None);
        assert!(!export.lz_only);

        let result: ArchiveSyncResult = serde_json::from_str(
            r#"{"tid":123,"added_posts":4,"last_synced_floor":10,"last_synced_page":2,"has_more":false}"#,
        )
        .unwrap();
        assert!(result.warnings.is_empty());
    }
}
