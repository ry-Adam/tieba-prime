//! 单条就地透视、近期帖子批量回放对比与内置场景模板
//!
//! 严格复用 `apply_cleaners_with_trace` -> `QuickConditionMatcher::explain`
//! -> `LoreMatcher::match_entries` -> `PromptAssembler::assemble`
//! -> `DecisionFingerprintCache` -> `resolve_final_action` 同一条执行管线，
//! 杜绝试跑/回放结果与真实巡检不一致。

mod batch;
mod inspect;
mod scoring;
mod templates;

use std::time::Duration;

pub use batch::{replay_forum_batch, replay_forum_batch_with_profile};
pub use inspect::{inspect_single_content, inspect_single_content_with_profile};
pub use templates::builtin_scenario_templates;

/// 单次批量回放样本上限
pub const MAX_REPLAY_ITEMS: usize = 20;

/// 批量回放单次最多调用模型的默认次数
pub const DEFAULT_REPLAY_MODEL_CALLS: usize = 8;

/// 批量回放单次最多调用模型的硬上限
pub const MAX_REPLAY_MODEL_CALLS: usize = 20;

/// 批量回放同时进行的模型调用数
pub const REPLAY_MODEL_CONCURRENCY: usize = 3;

/// 批量回放全部智能复核的总时限；超时条目按「未复核」返回，不影响已完成的结果
pub const REPLAY_MODEL_DEADLINE: Duration = Duration::from_secs(90);

/// 用于估算日均调用量的默认活跃帖吧日新增条目基数
pub(super) const ESTIMATED_DAILY_FORUM_ITEMS: f64 = 200.0;

#[cfg(test)]
mod tests;
