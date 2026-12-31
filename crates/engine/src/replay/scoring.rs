//! 回放结果分桶、严重度排序与差异判定辅助函数

use tieba_prime_domain::{InspectItemResponse, ReplayDiffStatus, RulePreset, RuleScope};

pub(super) fn truncate_preview(text: &str, max_chars: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= max_chars {
        compact
    } else {
        let mut out: String = compact.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

pub(super) fn action_to_display_label(action: &str) -> &'static str {
    match action {
        "none" => "直接放行",
        "review" => "送入待审箱",
        "dry_run_match" => "演练命中（仅记录不执行）",
        "delete" => "删帖",
        "delete_and_block" => "删帖并封禁",
        "block_only" => "仅封禁",
        "add_loop_ban" => "加入循封队列",
        "collapsed" => "折叠显示",
        "dimmed" => "淡化显示",
        "hidden" => "隐藏不显示",
        "highlighted" => "高亮标注",
        _ => "按方案处理",
    }
}

pub(super) fn bucket_for_outcome(preset: &RulePreset, quick_matched: bool, final_action: &str) -> &'static str {
    if !quick_matched || final_action == "none" {
        return "clean";
    }
    match preset.scope {
        RuleScope::ForumPatrol => match final_action {
            "delete" | "delete_and_block" | "block_only" | "add_loop_ban" => "auto",
            _ => "review",
        },
        RuleScope::BrowseControl | RuleScope::InterestRadar => match final_action {
            "review" => "review",
            "collapsed" | "dimmed" | "hidden" | "highlighted" => "auto",
            _ => "review",
        },
    }
}

pub(super) fn bucket_rank(bucket: &str) -> u8 {
    match bucket {
        "auto" => 2,
        "review" => 1,
        _ => 0,
    }
}

pub(super) fn action_severity(scope: RuleScope, action: &str) -> u8 {
    match scope {
        RuleScope::ForumPatrol => match action {
            "none" => 0,
            "review" | "dry_run_match" => 1,
            "block_only" => 2,
            "delete" => 3,
            "delete_and_block" => 4,
            "add_loop_ban" => 5,
            _ => 1,
        },
        RuleScope::BrowseControl | RuleScope::InterestRadar => match action {
            "none" | "normal" => 0,
            "review" => 1,
            "highlighted" => 2,
            "dimmed" => 3,
            "collapsed" => 4,
            "hidden" => 5,
            _ => 1,
        },
    }
}

pub(super) fn compute_diff_status(
    scope: RuleScope,
    baseline_bucket: Option<&str>,
    baseline_action: Option<&str>,
    candidate_bucket: &str,
    candidate_action: &str,
) -> ReplayDiffStatus {
    let Some(base_bucket) = baseline_bucket else {
        return ReplayDiffStatus::Unchanged;
    };
    let base_rank = bucket_rank(base_bucket);
    let cand_rank = bucket_rank(candidate_bucket);
    if base_rank == 0 && cand_rank > 0 {
        return ReplayDiffStatus::NewlyCaught;
    }
    if base_rank > 0 && cand_rank == 0 {
        return ReplayDiffStatus::NewlyReleased;
    }
    if cand_rank > base_rank {
        return ReplayDiffStatus::Escalated;
    }
    if cand_rank < base_rank {
        return ReplayDiffStatus::Relaxed;
    }
    if cand_rank == 2
        && let Some(base_act) = baseline_action
    {
        let base_sev = action_severity(scope, base_act);
        let cand_sev = action_severity(scope, candidate_action);
        if cand_sev > base_sev {
            return ReplayDiffStatus::Escalated;
        }
        if cand_sev < base_sev {
            return ReplayDiffStatus::Relaxed;
        }
    }
    ReplayDiffStatus::Unchanged
}

pub(super) fn resolve_non_patrol_action(
    quick_matched: bool,
    preset: &RulePreset,
    verdict: Option<&tieba_prime_domain::AiVerdict>,
) -> String {
    if !quick_matched {
        return "none".to_string();
    }
    if let Some(v) = verdict {
        if !v.violated || v.confidence < preset.review_confidence {
            return "none".to_string();
        }
        return preset
            .action
            .display_mode
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "highlighted".to_string());
    }
    if preset.use_ai_review {
        return "review".to_string();
    }
    preset
        .action
        .display_mode
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "highlighted".to_string())
}


/// 两个方案在「初筛命中之后」的判定标准是否一致（只比较影响复核结论的部分）
pub(super) fn same_review_standard(a: &RulePreset, b: &RulePreset) -> bool {
    let steps = |p: &RulePreset| {
        let mut list: Vec<_> = p
            .steps
            .iter()
            .filter(|s| s.enabled)
            .map(|s| {
                (
                    s.pinned_position.clone(),
                    s.order,
                    s.id.clone(),
                    s.role.clone(),
                    s.content.clone(),
                )
            })
            .collect();
        list.sort();
        list
    };
    a.use_ai_review == b.use_ai_review
        && a.model_role == b.model_role
        && a.auto_execute_confidence == b.auto_execute_confidence
        && a.review_confidence == b.review_confidence
        && a.action.moderation_action == b.action.moderation_action
        && a.action.display_mode == b.action.display_mode
        && steps(a) == steps(b)
}

/// 用于对比的结果：双方都在演练时，改用各自「关闭演练后」的动作，否则演练会掩盖差异
pub(super) fn comparable_action(res: &InspectItemResponse, both_dry_run: bool) -> &str {
    if both_dry_run {
        res.live_action_preview
            .as_deref()
            .unwrap_or(&res.final_action)
    } else {
        &res.final_action
    }
}

