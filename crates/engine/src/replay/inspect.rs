//! 单条内容「验一下」就地透明透视（复用唯一规则管线）

use std::time::Instant;

use chrono::{DateTime, Utc};
use tieba_prime_domain::{
    ForumAnalysisProfile, InspectItemRequest, InspectItemResponse, InspectTraceHit, LoreEntry,
    RulePreset, RuleScope, TextCleaner, TextCleanerStage,
};

use crate::EngineError;
use crate::cleaner::apply_cleaners_with_trace;
use crate::knowledge::{
    KnowledgeConsumer, KnowledgeResolveInput, KnowledgeResolver, PATROL_KNOWLEDGE_TOKEN_BUDGET,
};
use crate::llm::{LlmClient, LlmMessage, ResolvedProvider, parse_verdict_json};
use crate::rules::{
    DecisionFingerprintCache, EvalContext, MAX_PROMPT_TOKENS, ModerationAction, PromptAssembler,
    PromptVars, QuickConditionMatcher, has_external_link, resolve_final_action,
};

use super::scoring::{action_to_display_label, resolve_non_patrol_action};

/// 复用唯一规则管线执行单条内容「验一下」就地透明透视。
#[allow(clippy::too_many_arguments)]
pub async fn inspect_single_content(
    req: &InspectItemRequest,
    preset: &RulePreset,
    cleaners: &[TextCleaner],
    lore: &[LoreEntry],
    decision_cache: Option<&DecisionFingerprintCache>,
    llm: Option<&dyn LlmClient>,
    provider: Option<&ResolvedProvider>,
    now: DateTime<Utc>,
) -> Result<InspectItemResponse, EngineError> {
    inspect_single_content_with_profile(
        req,
        preset,
        cleaners,
        lore,
        None,
        decision_cache,
        llm,
        provider,
        now,
    )
    .await
}

/// 复用唯一规则管线执行单条内容「验一下」就地透明透视（支持传入本吧分析画像以启用单吧词库包与简介）。
#[allow(clippy::too_many_arguments)]
pub async fn inspect_single_content_with_profile(
    req: &InspectItemRequest,
    preset: &RulePreset,
    cleaners: &[TextCleaner],
    lore: &[LoreEntry],
    forum_profile: Option<&ForumAnalysisProfile>,
    decision_cache: Option<&DecisionFingerprintCache>,
    llm: Option<&dyn LlmClient>,
    provider: Option<&ResolvedProvider>,
    now: DateTime<Utc>,
) -> Result<InspectItemResponse, EngineError> {
    let start = Instant::now();
    let mut traces = Vec::new();

    let (cleaned_title, title_cleaners) =
        apply_cleaners_with_trace(&req.thread_title, cleaners, TextCleanerStage::PreMatch);
    let cleaned_parent = req
        .parent_content
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|p| apply_cleaners_with_trace(p, cleaners, TextCleanerStage::PreMatch).0);
    let (cleaned_content, content_cleaners) =
        apply_cleaners_with_trace(&req.content, cleaners, TextCleanerStage::PreMatch);

    let mut applied_cleaner_names = Vec::new();
    for name in title_cleaners.into_iter().chain(content_cleaners) {
        if !applied_cleaner_names.contains(&name) {
            applied_cleaner_names.push(name);
        }
    }
    let content_changed =
        cleaned_title != req.thread_title || cleaned_content != req.content;
    if !applied_cleaner_names.is_empty() {
        traces.push(InspectTraceHit {
            stage: "cleaner".to_string(),
            label: "文本清洗已生效".to_string(),
            detail: format!("已应用：{}", applied_cleaner_names.join("、")),
        });
    } else {
        traces.push(InspectTraceHit {
            stage: "cleaner".to_string(),
            label: "文本无需改写".to_string(),
            detail: "未检测到需要还原的变体或隐形字符".to_string(),
        });
    }

    let content_type = req
        .content_type
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("post")
        .to_string();
    let has_external_links =
        has_external_link(&cleaned_content) || has_external_link(&cleaned_title);
    let ctx = EvalContext {
        fid: req.fid,
        forum_name: req.forum_name.clone(),
        thread_title: cleaned_title.clone(),
        parent_content: cleaned_parent.clone(),
        content: cleaned_content.clone(),
        content_type,
        author_name: req.author_name.clone(),
        author_level: req.author_level,
        author_ip: req.author_ip.clone(),
        user_tags: req.user_tags.clone(),
        has_images: req.has_images,
        has_external_links,
        is_protected_user: req.is_protected_user,
        ..Default::default()
    };

    let (quick_filter_matched, quick_condition_hits) =
        QuickConditionMatcher::explain(&preset.quick_condition, &ctx);
    traces.extend(quick_condition_hits.clone());

    let texts = [cleaned_title.as_str(), cleaned_content.as_str()];
    let resolved_knowledge = KnowledgeResolver::resolve(
        lore,
        &KnowledgeResolveInput {
            fid: (req.fid > 0).then_some(req.fid),
            texts: &texts,
            consumer: KnowledgeConsumer::Patrol,
            max_tokens: PATROL_KNOWLEDGE_TOKEN_BUDGET,
            cleaners: &[],
            profile: forum_profile,
            mounted_lore_ids: None,
        },
    );
    let matched_lore = resolved_knowledge.matched_entries;
    let matched_lore_ids: Vec<String> = matched_lore.iter().map(|e| e.id.clone()).collect();
    let matched_lore_titles: Vec<String> = matched_lore.iter().map(|e| e.title.clone()).collect();
    for entry in &matched_lore {
        traces.push(InspectTraceHit {
            stage: "lore".to_string(),
            label: if entry.always_active {
                "常驻吧规词条生效".to_string()
            } else {
                "吧规词库命中".to_string()
            },
            detail: format!("{}（{}）", entry.title, entry.category),
        });
    }

    // 与真实巡检相同的准入判断：吧务与白名单用户、不在适用范围内的贴吧一律不处置
    let skip_reason = if preset.scope != RuleScope::ForumPatrol {
        None
    } else if req.is_protected_user {
        Some("作者是吧务或已加入白名单，巡检不会处置")
    } else if !preset.forum_fids.is_empty() && !preset.forum_fids.contains(&req.fid) {
        Some("本吧不在该方案的适用范围内，巡检不会处置")
    } else {
        None
    };
    if let Some(reason) = skip_reason {
        traces.push(InspectTraceHit {
            stage: "quick_condition".to_string(),
            label: "不在处置范围".to_string(),
            detail: reason.to_string(),
        });
    }
    if !preset.enabled {
        traces.push(InspectTraceHit {
            stage: "quick_condition".to_string(),
            label: "方案尚未启用".to_string(),
            detail: "以下为启用后的预期结果".to_string(),
        });
    }

    let mut cache_hit = false;
    let mut model_called = false;
    let mut prompt_too_large = false;
    let needs_verdict = quick_filter_matched && preset.use_ai_review && skip_reason.is_none();
    let verdict = if needs_verdict {
        let model_key = provider
            .map(|p| format!("{}:{}", p.provider.id, p.provider.model_name))
            .unwrap_or_else(|| format!("role:{}", preset.model_role));
        let cache_key = if !req.has_images && decision_cache.is_some() {
            let version_hash =
                DecisionFingerprintCache::compute_preset_version_hash(preset, lore);
            Some(DecisionFingerprintCache::build_key(
                &preset.id,
                &version_hash,
                &model_key,
                &req.forum_name,
                req.author_level,
                &cleaned_title,
                &cleaned_content,
                cleaned_parent.as_deref(),
                req.has_images,
            ))
        } else {
            None
        };

        let cached_verdict = match (decision_cache, cache_key.as_deref()) {
            // 「重新判断」只跳过读取，新结论仍会写回
            (Some(cache), Some(key)) if !req.force_refresh => cache.get(key, now),
            _ => None,
        };

        if let Some(v) = cached_verdict {
            cache_hit = true;
            traces.push(InspectTraceHit {
                stage: "cache".to_string(),
                label: "命中近期判定缓存".to_string(),
                detail: "相同内容与策略已判定过，本次免去重复调用".to_string(),
            });
            Some(v)
        } else if req.run_model
            && let (Some(client), Some(prov)) = (llm, provider)
        {
            let vars = PromptVars {
                forum_name: req.forum_name.clone(),
                thread_title: cleaned_title.clone(),
                parent_content: cleaned_parent.clone(),
                content: cleaned_content.clone(),
                author_name: req.author_name.clone(),
                author_level: req.author_level,
                author_ip: req.author_ip.clone(),
                matched_lore: resolved_knowledge.rendered_plain_escaped.clone(),
            };
            let (prompt_blocks, prompt_tokens) = PromptAssembler::assemble(&preset.steps, &vars);
            if prompt_tokens > MAX_PROMPT_TOKENS {
                prompt_too_large = true;
                traces.push(InspectTraceHit {
                    stage: "model".to_string(),
                    label: "内容过长，未做智能复核".to_string(),
                    detail: "超出单条复核上限，将转入人工待审".to_string(),
                });
                None
            } else {
                let messages: Vec<LlmMessage> = prompt_blocks
                    .iter()
                    .map(|b| LlmMessage {
                        role: b.role.clone(),
                        content: b.content.clone(),
                        reasoning_content: None,
                        thinking_signature: None,
                        images: Vec::new(),
                        tool_call_id: None,
                        tool_name: None,
                        tool_calls: Vec::new(),
                    })
                    .collect();
                let resp = client.complete(prov, &messages, &[]).await?;
                model_called = true;
                let (post_cleaned, _) =
                    apply_cleaners_with_trace(&resp.content, cleaners, TextCleanerStage::PostModel);
                let mut v = parse_verdict_json(&post_cleaned)?;
                if v.thinking.is_none() {
                    v.thinking = resp.thinking;
                }
                if let (Some(cache), Some(key)) = (decision_cache, cache_key) {
                    cache.insert(key, preset.id.clone(), v.clone(), now);
                }
                traces.push(InspectTraceHit {
                    stage: "model".to_string(),
                    label: if v.violated {
                        "智能复核判定风险".to_string()
                    } else {
                        "智能复核判定正常".to_string()
                    },
                    detail: format!("分类：{}，把握 {:.0}%", v.category, v.confidence * 100.0),
                });
                Some(v)
            }
        } else {
            None
        }
    } else {
        None
    };

    if model_called && req.has_images {
        traces.push(InspectTraceHit {
            stage: "model".to_string(),
            label: "图片未参与复核".to_string(),
            detail: "本次只检查了文字，结论可能与正式巡检不同".to_string(),
        });
    }

    let awaiting_model_review = needs_verdict && verdict.is_none();
    let resolve_with = |p: &RulePreset| match p.scope {
        _ if skip_reason.is_some() => ModerationAction::None.as_str().to_string(),
        RuleScope::ForumPatrol => resolve_final_action(quick_filter_matched, p, verdict.as_ref()),
        RuleScope::BrowseControl | RuleScope::InterestRadar => {
            resolve_non_patrol_action(quick_filter_matched, p, verdict.as_ref())
        }
    };
    let final_action = resolve_with(preset);
    // 演练方案另算一份「关闭演练后会怎样」；这里只有纯计算，不接触任何执行器
    let live_action_preview = (preset.dry_run && preset.scope == RuleScope::ForumPatrol).then(|| {
        let mut live = preset.clone();
        live.dry_run = false;
        resolve_with(&live)
    });

    let (category, confidence, suggested_action, reason) = if let Some(v) = verdict.as_ref() {
        let suggested = if v.violated {
            v.suggested_action.clone()
        } else {
            ModerationAction::None.as_str().to_string()
        };
        (
            Some(v.category.clone()),
            Some(v.confidence),
            suggested,
            v.reason.clone(),
        )
    } else if let Some(reason) = skip_reason {
        (None, None, "none".to_string(), reason.to_string())
    } else if !quick_filter_matched {
        (
            None,
            None,
            "none".to_string(),
            "未命中快速初筛条件，直接放行".to_string(),
        )
    } else if preset.use_ai_review {
        let suggested = match preset.scope {
            RuleScope::ForumPatrol => {
                if preset.dry_run {
                    "dry_run_match".to_string()
                } else {
                    "review".to_string()
                }
            }
            RuleScope::BrowseControl | RuleScope::InterestRadar => "review".to_string(),
        };
        let detail = if prompt_too_large {
            "已命中初筛条件，但内容过长无法智能复核，将转入人工待审".to_string()
        } else if !matched_lore_titles.is_empty() {
            format!(
                "已命中初筛条件与词库（{}），等待智能复核最终拍板",
                matched_lore_titles.join("、")
            )
        } else {
            "已命中初筛条件，等待智能复核最终拍板".to_string()
        };
        (None, None, suggested, detail)
    } else {
        let act = final_action.clone();
        let detail = if !matched_lore_titles.is_empty() {
            format!(
                "规则直接命中（关联词库：{}），将{}",
                matched_lore_titles.join("、"),
                action_to_display_label(&act)
            )
        } else {
            format!("规则直接命中，将{}", action_to_display_label(&act))
        };
        (None, None, act, detail)
    };

    Ok(InspectItemResponse {
        original_title: req.thread_title.clone(),
        cleaned_title,
        original_content: req.content.clone(),
        cleaned_content,
        content_changed,
        applied_cleaner_names,
        quick_filter_matched,
        quick_condition_hits,
        matched_lore_ids,
        matched_lore_titles,
        preset_id: preset.id.clone(),
        preset_name: preset.name.clone(),
        category,
        confidence,
        suggested_action,
        final_action,
        reason,
        verdict,
        cache_hit,
        model_called,
        elapsed_ms: start.elapsed().as_millis() as u64,
        traces,
        dry_run: preset.dry_run,
        live_action_preview,
        awaiting_model_review,
    })
}
