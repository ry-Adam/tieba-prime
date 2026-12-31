use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{BawuRole, ContentSnapshot, UserCard};

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserSearchItem {
    pub portrait: String,
    pub user_id: i64,
    pub tieba_uid: i64,
    pub user_name: String,
    pub nick_name: String,
    pub avatar_url: String,
    pub intro: String,
    pub fans_num: i64,
    pub tb_age: String,
    pub ip_location: String,
    /// "exact" | "fuzzy" | "tieba_uid" | "portrait" | "local_alias"
    pub match_kind: String,
    /// 匹配来源标签：`exact` | `nickname_exact` | `former_nickname` | `note_alias` | `fuzzy`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_source: Option<String>,
    pub aliases: Vec<String>,
    #[serde(default)]
    pub is_followed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserSearchResponse {
    pub query: String,
    pub items: Vec<UserSearchItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FootprintSource {
    /// 公开关注的吧列表
    PublicFollow,
    /// 定向检测吧内等级（即使隐藏关注也能识别）
    ProbedLevel,
    /// 从历史发言与兜底通道汇总反推
    HistoryInferred,
    /// 吧内或全站公开检索补充
    SearchFallback,
    /// 本机逛吧与巡检留档
    LocalArchive,
    /// 管辖吧吧务删封日志
    BawuLog,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserForumFootprint {
    pub fid: i64,
    pub fname: String,
    pub avatar_url: String,
    pub is_follow: Option<bool>,
    pub level: u32,
    pub level_name: String,
    pub post_count: u32,
    pub sign_days: Option<u32>,
    pub bawu_role: BawuRole,
    pub sources: Vec<FootprintSource>,
    pub last_active_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserPrivacySummary {
    /// "public" | "hidden" | "friends_only" | "unknown"
    pub post_visibility: String,
    /// "public" | "hidden" | "friends_only" | "unknown"
    pub like_visibility: String,
    pub like_forum_count_hint: Option<u32>,
    pub used_legacy_fallback: bool,
    pub used_search_fallback: bool,
    #[serde(default)]
    pub search_fallback_count: u32,
    #[ts(skip)]
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DailyActivityBucket {
    /// YYYY-MM-DD
    pub date: String,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HourlyActivityBucket {
    /// 0..=23
    pub hour: u8,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KeywordFrequency {
    pub word: String,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserDossier {
    pub card: UserCard,
    pub aliases: Vec<String>,
    pub privacy: UserPrivacySummary,
    pub forum_footprints: Vec<UserForumFootprint>,
    pub timeline: Vec<ContentSnapshot>,
    pub daily_activity: Vec<DailyActivityBucket>,
    pub hourly_activity: Vec<HourlyActivityBucket>,
    pub top_keywords: Vec<KeywordFrequency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub degraded_notes: Vec<String>,
    pub generated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProbeUserForumsRequest {
    pub forum_names: Vec<String>,
    pub fids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProbeUserForumsResponse {
    pub portrait: String,
    pub footprints: Vec<UserForumFootprint>,
    /// 探测失败或解析失败的贴吧名（非空时不代表未关注或零等级）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub failed_forums: Vec<String>,
    /// 探测降级说明
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub degraded_notes: Vec<String>,
}
