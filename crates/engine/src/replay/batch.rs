//! 近期帖子批量回放与改前改后差异对比（只读、并发限流、预算封顶）

use std::time::Instant;

use chrono::{DateTime, Utc};
use futures_util::stream::{self, StreamExt};
use tieba_prime_domain::{
    ForumAnalysisProfile, InspectItemRequest, InspectItemResponse, LoreEntry, ReplayDiffStatus,
    ReplayForumResponse, ReplayItemInput, ReplayItemResult, ReplaySummary, RulePreset, TextCleaner,
};

use crate::EngineError;
use crate::llm::{LlmClient, ResolvedProvider};
use crate::rules::DecisionFingerprintCache;

use super::inspect::inspect_single_content_with_profile;
use super::scoring::{
    bucket_for_outcome, comparable_action, compute_diff_status, same_review_standard,
    truncate_preview,
};
use super::{
    DEFAULT_REPLAY_MODEL_CALLS, ESTIMATED_DAILY_FORUM_ITEMS, MAX_REPLAY_ITEMS,
    MAX_REPLAY_MODEL_CALLS, REPLAY_MODEL_CONCURRENCY, REPLAY_MODEL_DEADLINE,
};

enum ReplaySide {
    Candidate,
    Baseline,
}

struct ReplayDraft {
    req: InspectItemRequest,
    candidate: InspectItemResponse,
    baseline: Option<InspectItemResponse>,
    model_error: bool,
    model_skipped: bool,
}

/// 在本吧最近帖子样本（最多 20 条）上复用同一条单帖管线执行批量回放与改前改后对比。
///
/// - 只读：不接收执行器或可写网关，不会产生任何真实处置；
/// - `max_model_calls` 默认 8、上限 20，新旧方案的复核都计入，同时最多 3 个在途；
/// - 单条模型失败只影响该条，已完成的结果照常返回；
/// - 缺少可比复核结论的条目归入 `Unverified`，绝不当作「没有变化」。
#[allow(clippy::too_many_arguments)]
pub async fn replay_forum_batch(
    fid: i64,
    forum_name: &str,
    items: &[ReplayItemInput],
    candidate_preset: &RulePreset,
    baseline_preset: Option<&RulePreset>,
    cleaners: &[TextCleaner],
    lore: &[LoreEntry],
    run_model_for_changed: bool,
    max_model_calls: Option<usize>,
    decision_cache: Option<&DecisionFingerprintCache>,
    llm: Option<&dyn LlmClient>,
    provider: Option<&ResolvedProvider>,
    now: DateTime<Utc>,
) -> Result<ReplayForumResponse, EngineError> {
    replay_forum_batch_with_profile(
        fid,
        forum_name,
        items,
        candidate_preset,
        baseline_preset,
        cleaners,
        lore,
        None,
        run_model_for_changed,
        max_model_calls,
        decision_cache,
        llm,
        provider,
        now,
    )
    .await
}

/// 批量回放（支持传入本吧分析画像以启用单吧词库包与本吧理解）
#[allow(clippy::too_many_arguments)]
pub async fn replay_forum_batch_with_profile(
    fid: i64,
    forum_name: &str,
    items: &[ReplayItemInput],
    candidate_preset: &RulePreset,
    baseline_preset: Option<&RulePreset>,
    cleaners: &[TextCleaner],
    lore: &[LoreEntry],
    forum_profile: Option<&ForumAnalysisProfile>,
    run_model_for_changed: bool,
    max_model_calls: Option<usize>,
    decision_cache: Option<&DecisionFingerprintCache>,
    llm: Option<&dyn LlmClient>,
    provider: Option<&ResolvedProvider>,
    now: DateTime<Utc>,
) -> Result<ReplayForumResponse, EngineError> {
    let start = Instant::now();
    let capped = &items[..items.len().min(MAX_REPLAY_ITEMS)];
    let model_cap = max_model_calls
        .unwrap_or(DEFAULT_REPLAY_MODEL_CALLS)
        .min(MAX_REPLAY_MODEL_CALLS);
    let same_standard = baseline_preset.is_none_or(|b| same_review_standard(candidate_preset, b));

    // 第一遍：零模型成本的本地管线 + 决策缓存查表
    let mut drafts = Vec::with_capacity(capped.len());
    for item in capped {
        let req = InspectItemRequest {
            preset_id: Some(candidate_preset.id.clone()),
            preset_override: None,
            fid,
            forum_name: forum_name.to_string(),
            tid: Some(item.tid),
            pid: item.pid,
            thread_title: item.thread_title.clone(),
            parent_content: item.parent_content.clone(),
            content: item.content.clone(),
            content_type: Some(item.content_type.clone()),
            author_name: item.author_name.clone(),
            author_level: item.author_level,
            author_ip: item.author_ip.clone(),
            user_tags: item.user_tags.clone(),
            has_images: item.has_images,
            run_model: false,
            force_refresh: false,
            is_protected_user: item.is_protected_user,
        };
        let candidate = inspect_single_content_with_profile(
            &req,
            candidate_preset,
            cleaners,
            lore,
            forum_profile,
            decision_cache,
            None,
            provider,
            now,
        )
        .await?;
        let baseline = match baseline_preset {
            Some(base) => Some(
                inspect_single_content_with_profile(
                    &req,
                    base,
                    cleaners,
                    lore,
                    forum_profile,
                    decision_cache,
                    None,
                    provider,
                    now,
                )
                .await?,
            ),
            None => None,
        };
        drafts.push(ReplayDraft {
            req,
            candidate,
            baseline,
            model_error: false,
            model_skipped: false,
        });
        // 本地正则计算是同步的，逐条让出执行权，避免长时间占住异步线程
        tokio::task::yield_now().await;
    }

    // 第二遍：先排出需要复核的条目，再按上限截断，最后限流并发执行
    let mut plan: Vec<(usize, ReplaySide)> = Vec::new();
    if run_model_for_changed && llm.is_some() && provider.is_some() {
        for (idx, draft) in drafts.iter().enumerate() {
            let base_pending = draft
                .baseline
                .as_ref()
                .is_some_and(|b| b.awaiting_model_review);
            // 判定标准相同且双方都命中初筛时结论必然一致，不必花钱
            let base_matched = draft
                .baseline
                .as_ref()
                .is_some_and(|b| b.quick_filter_matched);
            if same_standard && base_matched && draft.candidate.quick_filter_matched {
                continue;
            }
            if draft.candidate.awaiting_model_review {
                plan.push((idx, ReplaySide::Candidate));
            }
            if base_pending {
                plan.push((idx, ReplaySide::Baseline));
            }
        }
    }
    let model_calls_skipped = plan.len().saturating_sub(model_cap);
    for (idx, _) in plan.iter().skip(model_cap) {
        drafts[*idx].model_skipped = true;
    }
    plan.truncate(model_cap);
    let model_calls = plan.len();

    let deadline = tokio::time::Instant::now() + REPLAY_MODEL_DEADLINE;
    let jobs: Vec<_> = plan
        .into_iter()
        .filter_map(|(idx, side)| {
            let preset = match side {
                ReplaySide::Candidate => candidate_preset,
                ReplaySide::Baseline => baseline_preset?,
            };
            let mut req = drafts[idx].req.clone();
            req.run_model = true;
            Some(async move {
                let res = tokio::time::timeout_at(
                    deadline,
                    inspect_single_content_with_profile(
                        &req,
                        preset,
                        cleaners,
                        lore,
                        forum_profile,
                        decision_cache,
                        llm,
                        provider,
                        now,
                    ),
                )
                .await
                .unwrap_or_else(|_| Err(EngineError::Llm("智能复核超时".to_string())));
                (idx, side, res)
            })
        })
        .collect();
    let mut model_failures = 0usize;
    let mut outcomes = stream::iter(jobs).buffer_unordered(REPLAY_MODEL_CONCURRENCY);
    while let Some((idx, side, res)) = outcomes.next().await {
        let draft = &mut drafts[idx];
        match res {
            Ok(done) => match side {
                ReplaySide::Candidate => draft.candidate = done,
                ReplaySide::Baseline => draft.baseline = Some(done),
            },
            Err(err) => {
                tracing::warn!(fid, error = %err, "回放中的单条智能复核失败，保留初筛结果");
                model_failures = model_failures.saturating_add(1);
                draft.model_error = true;
            }
        }
    }
    drop(outcomes);

    let mut results = Vec::with_capacity(drafts.len());
    let mut summary = ReplaySummary {
        total_items: drafts.len(),
        auto_count: 0,
        review_count: 0,
        clean_count: 0,
        newly_caught: 0,
        newly_released: 0,
        escalated: 0,
        relaxed: 0,
        unchanged: 0,
        cache_hits: 0,
        model_calls,
        estimated_daily_calls: 0,
        elapsed_ms: 0,
        unverified: 0,
        prompt_changed_unverified: 0,
        model_failures,
        model_calls_skipped,
        max_model_calls: model_cap,
        candidate_dry_run: candidate_preset.dry_run,
        live_auto_count: 0,
    };
    let both_dry_run =
        candidate_preset.dry_run && baseline_preset.is_some_and(|base| base.dry_run);
    let mut needs_model = 0usize;

    for (item, draft) in capped.iter().zip(drafts) {
        let ReplayDraft {
            candidate: cand,
            baseline: base,
            model_error,
            model_skipped,
            ..
        } = draft;
        let cand_bucket =
            bucket_for_outcome(candidate_preset, cand.quick_filter_matched, &cand.final_action);
        let base_bucket = base
            .as_ref()
            .zip(baseline_preset)
            .map(|(r, p)| bucket_for_outcome(p, r.quick_filter_matched, &r.final_action));

        let mut diff_status = {
            let cand_action = comparable_action(&cand, both_dry_run);
            let base_action = base.as_ref().map(|r| comparable_action(r, both_dry_run));
            compute_diff_status(
                candidate_preset.scope,
                base.as_ref()
                    .zip(baseline_preset)
                    .zip(base_action)
                    .map(|((r, p), action)| bucket_for_outcome(p, r.quick_filter_matched, action)),
                base_action,
                bucket_for_outcome(candidate_preset, cand.quick_filter_matched, cand_action),
                cand_action,
            )
        };

        let base_pending = base.as_ref().is_some_and(|b| b.awaiting_model_review);
        let base_matched = base.as_ref().is_some_and(|b| b.quick_filter_matched);
        let same_conclusion = same_standard && base_matched && cand.quick_filter_matched;
        let missing_verdict = cand.awaiting_model_review || base_pending;
        let mut prompt_changed_unverified = false;
        if base.is_some() && missing_verdict && !same_conclusion {
            // 初筛本身新增或放行的变化不依赖复核；其余缺少结论的一律单列
            let decided_by_quick_filter =
                base_matched != cand.quick_filter_matched && !model_error;
            if !decided_by_quick_filter {
                diff_status = ReplayDiffStatus::Unverified;
                prompt_changed_unverified = !same_standard && base_matched;
            }
        }
        if same_conclusion && cand.awaiting_model_review != base_pending {
            // 判定标准相同但只有一侧恰好有缓存结论：不能把「有没有缓存」误报成处置变化
            diff_status = if baseline_preset.is_some_and(|b| b.dry_run == candidate_preset.dry_run)
            {
                ReplayDiffStatus::Unchanged
            } else {
                ReplayDiffStatus::Unverified
            };
        }
        if model_error {
            diff_status = ReplayDiffStatus::Unverified;
        }

        let verification_note = if model_error {
            Some("智能复核没有成功，以下仅为初筛结果".to_string())
        } else if model_skipped && missing_verdict {
            Some("已达到本次复核次数上限，本条未复核".to_string())
        } else if prompt_changed_unverified && cand.awaiting_model_review {
            Some("判定标准已修改，尚未复核，不能确定有无变化".to_string())
        } else if prompt_changed_unverified {
            Some("原方案没有复核结论，无法比较前后变化".to_string())
        } else if missing_verdict
            && (!same_conclusion || diff_status == ReplayDiffStatus::Unverified)
        {
            Some("已命中初筛，最终结果需要智能复核后确定".to_string())
        } else if (cand.model_called || cand.cache_hit) && item.has_images {
            Some("图片未参与复核，结论可能与正式巡检不同".to_string())
        } else {
            None
        };

        if cand.cache_hit {
            summary.cache_hits += 1;
        }
        if candidate_preset.use_ai_review && (cand.awaiting_model_review || cand.model_called) {
            needs_model += 1;
        }
        match cand_bucket {
            "auto" => summary.auto_count += 1,
            "review" => summary.review_count += 1,
            _ => summary.clean_count += 1,
        }
        match diff_status {
            ReplayDiffStatus::NewlyCaught => summary.newly_caught += 1,
            ReplayDiffStatus::NewlyReleased => summary.newly_released += 1,
            ReplayDiffStatus::Escalated => summary.escalated += 1,
            ReplayDiffStatus::Relaxed => summary.relaxed += 1,
            ReplayDiffStatus::Unchanged => summary.unchanged += 1,
            ReplayDiffStatus::Unverified => summary.unverified += 1,
        }
        if prompt_changed_unverified {
            summary.prompt_changed_unverified += 1;
        }
        let live_bucket_preview = cand.live_action_preview.as_deref().map(|action| {
            bucket_for_outcome(candidate_preset, cand.quick_filter_matched, action).to_string()
        });
        if live_bucket_preview.as_deref().unwrap_or(cand_bucket) == "auto" {
            summary.live_auto_count += 1;
        }

        results.push(ReplayItemResult {
            tid: item.tid,
            pid: item.pid,
            thread_title: item.thread_title.clone(),
            author_name: item.author_name.clone(),
            author_level: item.author_level,
            content_preview: truncate_preview(&item.content, 80),
            cleaned_preview: truncate_preview(&cand.cleaned_content, 80),
            quick_filter_matched: cand.quick_filter_matched,
            matched_lore_titles: cand.matched_lore_titles,
            candidate_bucket: cand_bucket.to_string(),
            candidate_action: cand.final_action,
            candidate_reason: cand.reason,
            candidate_confidence: cand.confidence,
            baseline_bucket: base_bucket.map(ToString::to_string),
            baseline_action: base.as_ref().map(|r| r.final_action.clone()),
            baseline_reason: base.map(|r| r.reason),
            diff_status,
            cache_hit: cand.cache_hit,
            model_called: cand.model_called,
            elapsed_ms: cand.elapsed_ms,
            prompt_changed_unverified,
            verification_note,
            live_action_preview: cand.live_action_preview,
            live_bucket_preview,
        });
    }

    if candidate_preset.use_ai_review && !results.is_empty() {
        summary.estimated_daily_calls =
            ((needs_model as f64 / results.len() as f64) * ESTIMATED_DAILY_FORUM_ITEMS).round()
                as u32;
    }
    summary.elapsed_ms = start.elapsed().as_millis() as u64;

    Ok(ReplayForumResponse {
        fid,
        forum_name: forum_name.to_string(),
        candidate_preset_name: candidate_preset.name.clone(),
        baseline_preset_name: baseline_preset.map(|p| p.name.clone()),
        summary,
        items: results,
    })
}
