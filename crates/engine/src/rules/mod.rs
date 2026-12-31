//! 统一逛吧控制、兴趣雷达与吧务自动巡检规则引擎

mod cache;
mod evaluator;
mod presets;
mod quick_match;

use serde::{Deserialize, Serialize};

pub use cache::{DecisionCacheStats, DecisionFingerprintCache};
pub use evaluator::{
    BrowseEvaluation, BrowseItemInput, BrowseItemOverlay, MAX_PROMPT_TOKENS, PatrolOutcome,
    PromptAssembler, RadarHit, RuleEngine, estimate_tokens,
};
pub(crate) use evaluator::resolve_final_action;
pub use presets::{default_lore_entries, default_rule_presets};
pub(crate) use quick_match::normalize_keyword_text;
pub use quick_match::{
    INTERNAL_TIEBA_HOSTS, QuickConditionMatcher, has_external_link, is_internal_tieba_host,
    strip_internal_tieba_urls,
};

/// 封闭的吧务处置动作枚举（禁止任何子串匹配分派）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModerationAction {
    None,
    Review,
    Delete,
    DeleteAndBlock,
    BlockOnly,
    AddLoopBan,
}

impl ModerationAction {
    /// 严格解析封闭动作枚举，未知字符串返回 `None`（绝不使用子串匹配）
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "review" | "review_only" | "send_to_review" | "flag" | "yellow" => Some(Self::Review),
            "delete" | "delete_only" => Some(Self::Delete),
            "delete_and_block" | "delete_and_ban" | "delete_block" => Some(Self::DeleteAndBlock),
            "block" | "block_only" | "ban" | "ban_only" => Some(Self::BlockOnly),
            "add_loop_ban" | "loop_ban" => Some(Self::AddLoopBan),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Review => "review",
            Self::Delete => "delete",
            Self::DeleteAndBlock => "delete_and_block",
            Self::BlockOnly => "block_only",
            Self::AddLoopBan => "add_loop_ban",
        }
    }

    pub fn is_auto_executable(self) -> bool {
        matches!(
            self,
            Self::Delete | Self::DeleteAndBlock | Self::BlockOnly | Self::AddLoopBan
        )
    }
}

/// 计算「方案允许范围」与「模型建议动作」的安全交集。
/// - 方案为 `none` 时始终返回 `none`；
/// - 方案为 `review` 时始终返回 `review`（模型高置信建议绝不能升级为删封）；
/// - 模型建议为未知、冲突、空值、`none`、`review` 或超出方案允许范围时，一律降级为 `review`；
/// - 方案允许 `delete_and_block` 时，可按建议收敛至 `delete` 或 `block_only`。
pub fn intersect_moderation_action(
    allowed: ModerationAction,
    suggested: Option<ModerationAction>,
) -> ModerationAction {
    match allowed {
        ModerationAction::None => ModerationAction::None,
        ModerationAction::Review => ModerationAction::Review,
        allowed_exec => match suggested {
            Some(s) if s == allowed_exec => allowed_exec,
            Some(ModerationAction::Delete) if allowed_exec == ModerationAction::DeleteAndBlock => {
                ModerationAction::Delete
            }
            Some(ModerationAction::BlockOnly) if allowed_exec == ModerationAction::DeleteAndBlock => {
                ModerationAction::BlockOnly
            }
            _ => ModerationAction::Review,
        },
    }
}

/// 单条内容进入规则评估时的统一上下文
#[derive(Debug, Clone, Default)]
pub struct EvalContext {
    pub fid: i64,
    pub forum_name: String,
    pub thread_title: String,
    pub parent_content: Option<String>,
    pub content: String,
    pub content_type: String, // "thread" | "post" | "comment"
    pub author_name: String,
    pub author_level: u32,
    pub author_ip: String,
    pub user_tags: Vec<String>,
    pub has_images: bool,
    pub has_external_links: bool,
    /// 受保护用户（吧务、白名单等），自动巡检直接跳过处置
    pub is_protected_user: bool,
    /// 主题帖创建距今天数（防挖坟）
    pub thread_age_days: Option<u32>,
    /// 主题帖最后活跃距今天数（防挖坟）
    pub inactive_days: Option<u32>,
    /// 是否置顶帖（防挖坟默认豁免）
    pub is_top: bool,
    /// 是否精华帖（防挖坟默认豁免）
    pub is_good: bool,
    /// 连楼刷屏窗口内该作者已发回复次数（含当前）
    pub flood_count: Option<u32>,
    /// 连楼刷屏统计窗口秒数
    pub flood_window_secs: Option<u32>,
    /// 本地图片二维码解码得到的文本列表（进入模型前须走隔离层）
    pub qr_texts: Vec<String>,
    /// 当前贴吧的分析画像（含本吧一句话理解与词库包开关），供统一 KnowledgeResolver 使用
    pub forum_profile: Option<tieba_prime_domain::ForumAnalysisProfile>,
}

/// 有界 LRU 连楼刷屏滑窗跟踪器，按 `(fid, tid, author)` 统计窗口内连续/复读回复次数。
#[derive(Debug)]
pub struct AuthorFloorWindow {
    max_keys: usize,
    entries: std::collections::HashMap<(i64, i64, String), std::collections::VecDeque<(i64, u64)>>,
    order: std::collections::VecDeque<(i64, i64, String)>,
}

impl Default for AuthorFloorWindow {
    fn default() -> Self {
        Self::new(4096)
    }
}

impl AuthorFloorWindow {
    pub fn new(max_keys: usize) -> Self {
        Self {
            max_keys: max_keys.max(16),
            entries: std::collections::HashMap::new(),
            order: std::collections::VecDeque::new(),
        }
    }

    /// 记录一条回复并返回指定滑动窗口内该作者的累计回复数。
    pub fn record(
        &mut self,
        fid: i64,
        tid: i64,
        author: &str,
        timestamp_secs: i64,
        window_secs: u32,
        content: &str,
    ) -> u32 {
        use std::hash::{Hash, Hasher};
        let key = (fid, tid, author.trim().to_lowercase());
        if !self.entries.contains_key(&key) {
            if self.entries.len() >= self.max_keys
                && let Some(oldest) = self.order.pop_front()
            {
                self.entries.remove(&oldest);
            }
            self.order.push_back(key.clone());
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        content.trim().to_lowercase().hash(&mut hasher);
        let content_hash = hasher.finish();
        let cutoff = timestamp_secs.saturating_sub(window_secs as i64);
        let q = self.entries.entry(key).or_default();
        while let Some(&(ts, _)) = q.front() {
            if ts < cutoff {
                q.pop_front();
            } else {
                break;
            }
        }
        q.push_back((timestamp_secs, content_hash));
        // 防内存膨胀：单键最多保留 128 条记录
        while q.len() > 128 {
            q.pop_front();
        }
        q.len() as u32
    }
}

/// 判定步骤模板变量
#[derive(Debug, Clone, Default)]
pub struct PromptVars {
    pub forum_name: String,
    pub thread_title: String,
    pub parent_content: Option<String>,
    pub content: String,
    pub author_name: String,
    pub author_level: u32,
    pub author_ip: String,
    pub matched_lore: String,
}

#[cfg(test)]
mod tests;
