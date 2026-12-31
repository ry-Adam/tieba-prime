//! Round 9 三层「历史智能分析」引擎（零内置群体/吧名偏见，完全由本吧分析口径驱动）：
//! - L1 规则初筛（纯统计 + 特征词字面量匹配 + 豁免条款降权，零模型额度，TTL 6h）
//! - L2 语义深度分析（按需触发，防指令注入隔离层 + 严格 JSON 证据链解析，TTL 24h）
//! - 口径草案起草器（优先调用已配置模型，无 Key 时提供诚实中性结构化草案；支持样本用户 L1 试跑；永不自动覆盖落库）


mod cache_flight;
mod deep_llm;
mod heuristics;
mod profile;
mod sampling;
mod timezone;

pub use cache_flight::{DeepAnalysisError, run_deep_analysis};
pub use deep_llm::{
    DraftProfileWithTrials, build_deep_analysis_prompt, build_deep_analysis_prompt_with_knowledge,
    build_deep_analysis_prompt_with_knowledge_and_ip, build_deterministic_draft,
    draft_profile_from_instruction, extract_json_object,
};
pub use heuristics::{run_quick_analysis_pure, run_quick_analysis_pure_with_ip};
pub use profile::{
    is_general_mode, resolve_effective_profile, sanitize_profile, sanitize_untrusted_text,
};
pub use sampling::{
    collect_user_history_samples, dominant_forum_fid, resolve_analysis_knowledge,
    run_quick_analysis,
};
pub use timezone::{
    TimezoneInference, format_timestamp_cst, format_timestamp_with_ip,
    infer_timezone_from_ip_location, summarize_activity_window,
};

pub const L1_CACHE_TTL_HOURS: i64 = 6;
pub const L2_CACHE_TTL_HOURS: i64 = 24;
const MAX_DIMENSIONS: usize = 16;
const MAX_RULES: usize = 32;
const MAX_EXEMPTIONS: usize = 16;
const MAX_KEYWORDS_PER_ITEM: usize = 32;
const MAX_DEEP_POSTS: usize = 40;
const MAX_DEEP_POST_CHARS: usize = 240;
const MAX_EVIDENCE_SNIPPET_CHARS: usize = 120;
const MAX_SAMPLE_PORTRAITS: usize = 5;

#[cfg(test)]
mod tests;
