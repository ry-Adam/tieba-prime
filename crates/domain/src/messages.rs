use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 当前账号的未读消息汇总。
///
/// `private_msg` 为 `None` 表示上游没有给出私信未读数，界面必须按「未知」处理，严禁当作 0。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MessageUnreadSummary {
    pub reply_me: u32,
    pub at_me: u32,
    #[serde(default)]
    pub agree: u32,
    pub fans: u32,
    #[serde(default)]
    pub bookmark: u32,
    pub private_msg: Option<u32>,
    pub total: u32,
}

impl MessageUnreadSummary {
    /// 由各分项构造汇总；未知的私信数不计入合计
    pub fn from_counts(
        reply_me: u32,
        at_me: u32,
        agree: u32,
        fans: u32,
        private_msg: Option<u32>,
    ) -> Self {
        let total = [reply_me, at_me, agree, fans, private_msg.unwrap_or(0)]
            .into_iter()
            .fold(0u32, u32::saturating_add);
        Self {
            reply_me,
            at_me,
            agree,
            fans,
            bookmark: 0,
            private_msg,
            total,
        }
    }

    /// 附加官方收藏未读更新数（不改变现有 `from_counts` 签名）
    pub fn with_bookmark(mut self, bookmark: u32) -> Self {
        self.bookmark = bookmark;
        self
    }
}

/// 「回复我的」与「@我的」中的单条消息
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TiebaMessageItem {
    pub id: String,
    pub kind: String, // "reply" | "at"
    pub forum_id: i64,
    pub forum_name: String,
    pub thread_id: i64,
    pub post_id: i64,
    /// 楼中楼回复编号；上游未提供或与 `post_id` 相同时保持 `None`，严禁伪造
    #[serde(default)]
    pub cid: Option<i64>,
    /// 上游只返回回复编号时为 `None`，严禁猜测楼层号
    pub floor: Option<u32>,
    pub title: String,
    pub content: String,
    pub quote_content: String,
    #[serde(default)]
    pub quote_author: String,
    pub author_name: String,
    pub author_portrait: String,
    pub author_avatar: String,
    /// 是否为楼中楼内的消息
    pub is_floor: bool,
    /// 秒级时间戳，未知时为 0
    pub created_at: i64,
    /// 上游已删除/已消失，由本地快照保底展示原文
    #[serde(default)]
    pub preserved_deleted: bool,
    /// 原帖已屏蔽或删除，由本地快照保底展示原标题
    #[serde(default)]
    pub preserved_thread_deleted: bool,
    /// 首次本地留存时间（RFC3339）
    #[serde(default)]
    pub preserved_at: Option<String>,
}

/// 消息列表分页
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TiebaMessagePage {
    pub items: Vec<TiebaMessageItem>,
    pub page: u32,
    pub has_more: bool,
    /// 实际从上游读取的时间（秒级时间戳）；尚未读取过时为 0
    pub fetched_at: i64,
}

impl TiebaMessagePage {
    pub fn empty(page: u32) -> Self {
        Self {
            items: Vec::new(),
            page,
            has_more: false,
            fetched_at: 0,
        }
    }
}

/// 单个管辖贴吧的官方解封申诉待办提醒
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumAppealReminder {
    pub fid: i64,
    pub forum_name: String,
    /// 未知/降级时为 `None`，严禁伪造为 0
    pub pending_appeals: Option<u32>,
    pub has_more: bool,
    pub managed_by_account_id: Option<String>,
    pub degraded_reason: Option<String>,
}

/// 全部已确认管辖贴吧的官方吧务待办聚合汇总
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModerationRemindersSummary {
    pub total_pending_appeals: u32,
    pub any_degraded: bool,
    pub forums: Vec<ForumAppealReminder>,
    pub cached: bool,
}

/// 私信联系人条目（来自纯 HTTPS 网页接口，桌面与安卓通用）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PrivateMessageContact {
    pub uid: i64,
    pub user_name: String,
    pub nick_name: String,
    pub portrait: String,
    pub avatar_url: String,
    pub unread: u32,
    pub last_msg_id: i64,
    pub last_read_msg_id: i64,
}

/// 私信联系人列表响应
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PrivateMessageContactsResponse {
    pub contacts: Vec<PrivateMessageContact>,
    pub has_more: bool,
    pub next_offset: u32,
    pub total_unread: u32,
}

/// 私信消息结构化类型
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PrivateMessageKind {
    #[default]
    Text,
    Image,
    Sticker,
    ThreadShare,
    Voice,
    Video,
    System,
    Recall,
    Unknown,
}

/// 私信富媒体载荷（图片 / 表情 / 帖子分享 / 语音 / 视频）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PrivateMessageMedia {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_sec: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forum_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tid: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fid: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// 单条历史私信
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PrivateMessageItem {
    pub msg_id: i64,
    pub from_uid: i64,
    pub is_self: bool,
    pub msg_type: i32,
    #[serde(default)]
    pub kind: PrivateMessageKind,
    pub content: String,
    pub image_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<PrivateMessageMedia>,
    /// Unix 秒级时间戳
    pub created_at: i64,
}

/// 私信历史消息响应
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PrivateMessageHistoryResponse {
    pub chat_uid: i64,
    pub messages: Vec<PrivateMessageItem>,
    pub has_more: bool,
    pub next_cursor: i64,
    pub limited_notice: Option<String>,
}

/// 官方「点赞我的」单条通知
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TiebaAgreeItem {
    pub id: String,
    pub fid: i64,
    pub fname: String,
    pub tid: i64,
    pub pid: Option<i64>,
    pub title: String,
    pub agree_type: i32,
    pub agreeer_uid: i64,
    pub agreeer_name: String,
    pub agreeer_portrait: String,
    pub agreeer_avatar: String,
    pub created_at: i64,
    /// 上游已删除/已消失，由本地快照保底展示
    #[serde(default)]
    pub preserved_deleted: bool,
    /// 原帖已屏蔽或删除，由本地快照保底展示原标题
    #[serde(default)]
    pub preserved_thread_deleted: bool,
    /// 首次本地留存时间（RFC3339）
    #[serde(default)]
    pub preserved_at: Option<String>,
}

/// 官方「点赞我的」分页列表
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TiebaAgreePage {
    #[serde(default)]
    pub items: Vec<TiebaAgreeItem>,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub has_more: bool,
}

/// 官方收藏单条帖子
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OfficialBookmarkItem {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub author_name: String,
    pub author_portrait: String,
    pub last_pid: Option<i64>,
    pub is_updated: bool,
    pub is_deleted: bool,
    pub update_time: i64,
}

/// 官方收藏分页列表
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OfficialBookmarkPage {
    #[serde(default)]
    pub items: Vec<OfficialBookmarkItem>,
    #[serde(default)]
    pub offset: u32,
    #[serde(default)]
    pub has_more: bool,
}

/// 发送私信请求
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SendPrivateMessageRequest {
    pub chat_uid: i64,
    pub content: String,
    #[serde(default)]
    pub account_id: Option<String>,
}

/// 发送私信响应（上游受限时诚实降级并提供网页直达链接）
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SendPrivateMessageResponse {
    pub sent: bool,
    pub msg_id: Option<i64>,
    pub created_at: Option<i64>,
    pub degraded: bool,
    pub reason: Option<String>,
    pub fallback_url: Option<String>,
}

/// 官方通知单条记录（吧主通知 / 吧广播 / 站务消息 / 系统消息）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OfficialNoticeItem {
    pub id: String,
    /// "bazhu" | "broadcast" | "station" | "system"
    pub category: String,
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub forum_name: String,
    #[serde(default)]
    pub fid: i64,
    #[serde(default)]
    pub tid: i64,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub link_url: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub unread: bool,
}

/// 官方通知汇总响应
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OfficialNoticesPage {
    pub items: Vec<OfficialNoticeItem>,
    pub unread_bazhu: u32,
    pub unread_broadcast: u32,
    pub unread_station: u32,
    pub unread_system: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_private_messages_stay_unknown() {
        let summary = MessageUnreadSummary::from_counts(2, 2, 1, 0, None);
        assert_eq!(summary.total, 5);
        let json = serde_json::to_value(&summary).unwrap();
        assert!(json["private_msg"].is_null());
        let known = MessageUnreadSummary::from_counts(1, 0, 0, 0, Some(3));
        assert_eq!(known.total, 4);
    }

    #[test]
    fn message_item_cid_defaults_to_none_for_legacy_json() {
        let legacy = serde_json::json!({
            "id": "reply:1:2",
            "kind": "reply",
            "forum_id": 1001,
            "forum_name": "测试吧",
            "thread_id": 1,
            "post_id": 2,
            "floor": null,
            "title": "标题",
            "content": "内容",
            "quote_content": "",
            "author_name": "甲",
            "author_portrait": "tb.1.a",
            "author_avatar": "",
            "is_floor": false,
            "created_at": 100
        });
        let item: TiebaMessageItem = serde_json::from_value(legacy).unwrap();
        assert_eq!(item.cid, None);
    }
}
