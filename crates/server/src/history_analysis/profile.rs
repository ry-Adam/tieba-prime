use std::collections::HashSet;

use anyhow::Result;
use chrono::Utc;
use tieba_prime_domain::{AnalysisHintLevel, ForumAnalysisProfile, HistoryAnalysisLayer};

use crate::state::AppState;

use super::{MAX_DIMENSIONS, MAX_EXEMPTIONS, MAX_KEYWORDS_PER_ITEM, MAX_RULES};

/// 在 `user_history_analysis_cache` 主键 `(portrait, fid, profile_hash)` 下隔离 L1 与 L2 缓存条目，
/// 同时对调用方始终返回干净的 16 位十六进制 `profile.compute_hash()`。
pub(super) fn cache_key_for_layer(raw_hash: &str, layer: HistoryAnalysisLayer) -> String {
    match layer {
        HistoryAnalysisLayer::Statistical => format!("{raw_hash}:rule_screen"),
        HistoryAnalysisLayer::LlmAssisted => format!("{raw_hash}:ai_deep"),
    }
}

/// 去除不可见控制字符并截断为干净纯文本，用于外部内容隔离与证据摘要。
pub fn sanitize_untrusted_text(raw: &str, max_chars: usize) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(max_chars * 4));
    let mut prev_ws = false;
    for ch in raw.chars() {
        if ch == '\r' || ch == '\n' || ch == '\t' {
            if !prev_ws {
                cleaned.push(' ');
                prev_ws = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_ws {
                cleaned.push(' ');
                prev_ws = true;
            }
        } else {
            cleaned.push(ch);
            prev_ws = false;
        }
    }
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let head: String = trimmed.chars().take(max_chars).collect();
    format!("{head}…")
}

pub(super) fn sanitize_keywords(raw: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in raw {
        let cleaned = sanitize_untrusted_text(&item, 48);
        if cleaned.is_empty() {
            continue;
        }
        let lower = cleaned.to_lowercase();
        if seen.insert(lower) {
            out.push(cleaned);
        }
        if out.len() >= MAX_KEYWORDS_PER_ITEM {
            break;
        }
    }
    out
}

/// 消毒并规范化单吧历史分析口径：强制对齐 `fid`、限制数量上限、钳制权重并刷新更新时间。
pub fn sanitize_profile(fid: i64, mut profile: ForumAnalysisProfile) -> ForumAnalysisProfile {
    profile.fid = fid;
    profile.fname = sanitize_untrusted_text(&profile.fname, 64);
    profile.forum_summary = sanitize_untrusted_text(&profile.forum_summary, 400);
    profile.llm_prompt_extra = sanitize_untrusted_text(&profile.llm_prompt_extra, 1000);

    let mut dims = Vec::new();
    let mut used_dim_ids = HashSet::new();
    for (idx, mut d) in profile.dimensions.into_iter().take(MAX_DIMENSIONS).enumerate() {
        d.label = sanitize_untrusted_text(&d.label, 48);
        if d.label.is_empty() {
            continue;
        }
        let raw_id = sanitize_untrusted_text(&d.id, 48);
        d.id = if raw_id.is_empty() || !used_dim_ids.insert(raw_id.clone()) {
            let fallback = format!("dim_{}", idx + 1);
            used_dim_ids.insert(fallback.clone());
            fallback
        } else {
            raw_id
        };
        d.description = sanitize_untrusted_text(&d.description, 240);
        d.keywords = sanitize_keywords(d.keywords);
        d.weight = if d.weight.is_finite() {
            d.weight.clamp(0.1, 10.0)
        } else {
            1.0
        };
        dims.push(d);
    }
    profile.dimensions = dims;

    let mut rules = Vec::new();
    let mut used_rule_ids = HashSet::new();
    for (idx, mut r) in profile.rules.into_iter().take(MAX_RULES).enumerate() {
        r.title = sanitize_untrusted_text(&r.title, 64);
        r.description = sanitize_untrusted_text(&r.description, 240);
        if r.title.is_empty() && r.description.is_empty() {
            continue;
        }
        let raw_id = sanitize_untrusted_text(&r.id, 48);
        r.id = if raw_id.is_empty() || !used_rule_ids.insert(raw_id.clone()) {
            let fallback = format!("rule_{}", idx + 1);
            used_rule_ids.insert(fallback.clone());
            fallback
        } else {
            raw_id
        };
        r.severity_hint = match r.severity_hint.trim().to_lowercase().as_str() {
            "high" => "high".to_string(),
            "medium" | "moderate" => "medium".to_string(),
            "low" => "low".to_string(),
            _ => "medium".to_string(),
        };
        rules.push(r);
    }
    profile.rules = rules;

    let mut exemptions = Vec::new();
    let mut used_ex_ids = HashSet::new();
    for (idx, mut ex) in profile.exemptions.into_iter().take(MAX_EXEMPTIONS).enumerate() {
        ex.label = sanitize_untrusted_text(&ex.label, 48);
        ex.description = sanitize_untrusted_text(&ex.description, 240);
        ex.keywords = sanitize_keywords(ex.keywords);
        if ex.label.is_empty() && ex.keywords.is_empty() && ex.description.is_empty() {
            continue;
        }
        let raw_id = sanitize_untrusted_text(&ex.id, 48);
        ex.id = if raw_id.is_empty() || !used_ex_ids.insert(raw_id.clone()) {
            let fallback = format!("ex_{}", idx + 1);
            used_ex_ids.insert(fallback.clone());
            fallback
        } else {
            raw_id
        };
        exemptions.push(ex);
    }
    profile.exemptions = exemptions;

    if profile.version == 0 {
        profile.version = 1;
    }
    profile.updated_at = Utc::now();
    profile
}

/// 读取生效口径：优先查 `:fid`，不存在时回退查 `fid = 0`（全局默认口径），均不存在则返回中立空白口径。
pub async fn resolve_effective_profile(
    state: &AppState,
    fid: i64,
    fallback_fname: &str,
) -> Result<ForumAnalysisProfile> {
    if let Some(p) = state.store.get_forum_analysis_profile(fid).await? {
        return Ok(p);
    }
    if fid != 0
        && let Some(mut global) = state.store.get_forum_analysis_profile(0).await?
    {
        global.fid = fid;
        if !fallback_fname.trim().is_empty() {
            global.fname = fallback_fname.trim().to_string();
        }
        return Ok(global);
    }
    Ok(ForumAnalysisProfile::empty(fid, fallback_fname))
}

pub(super) fn score_to_hint(score: f64) -> AnalysisHintLevel {
    if score >= 0.72 {
        AnalysisHintLevel::High
    } else if score >= 0.42 {
        AnalysisHintLevel::Medium
    } else if score >= 0.15 {
        AnalysisHintLevel::Low
    } else {
        AnalysisHintLevel::None
    }
}

pub(super) fn hint_cn(level: AnalysisHintLevel) -> &'static str {
    match level {
        AnalysisHintLevel::None => "无明显关联",
        AnalysisHintLevel::Low => "低度提示",
        AnalysisHintLevel::Medium => "中度提示",
        AnalysisHintLevel::High => "重点关注",
    }
}

/// 当本吧未启用专属口径或未配置任何启用中的分析维度时，走开箱即用的「通用查成分」模式。
pub fn is_general_mode(profile: &ForumAnalysisProfile) -> bool {
    !profile.enabled || !profile.dimensions.iter().any(|d| d.enabled)
}

pub(super) fn display_forum_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.ends_with('吧') {
        trimmed.to_string()
    } else {
        format!("{trimmed}吧")
    }
}

