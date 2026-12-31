//! 提示词装配、逛吧覆盖评估与吧务自动巡检核心调度

use std::sync::Arc;
use std::time::Instant;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tieba_prime_domain::{
    ContentBadge, DisplayMode, LoreEntry, PromptBlockPreview, PromptStep, RulePreset,
    RuleScope, RuleTestRequest, RuleTestResult, TextCleaner, TextCleanerStage,
};

use crate::EngineError;
use crate::cleaner::apply_cleaners;
use crate::guardrails::{CircuitBreaker, escape_boundary_tags, wrap_untrusted_content};
use crate::knowledge::{
    KnowledgeConsumer, KnowledgeResolveInput, KnowledgeResolver, PATROL_KNOWLEDGE_TOKEN_BUDGET,
};
use crate::llm::{LlmClient, LlmMessage, ResolvedProvider, parse_verdict_json};

use super::cache::{DecisionCacheStats, DecisionFingerprintCache};
use super::quick_match::{QuickConditionMatcher, has_external_link};
use super::{
    EvalContext, ModerationAction, PromptVars, intersect_moderation_action,
};

pub fn estimate_tokens(text: &str) -> u32 {
    if text.is_empty() {
        return 0;
    }
    let mut cjk = 0f64;
    let mut other = 0f64;
    for ch in text.chars() {
        if is_cjk_char(ch) {
            cjk += 1.0;
        } else {
            other += 1.0;
        }
    }
    ((cjk / 1.5) + (other / 4.0)).ceil().max(1.0) as u32
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{4E00}'..='\u{9FFF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{3000}'..='\u{303F}'
            | '\u{FF00}'..='\u{FFEF}'
            | '\u{3040}'..='\u{30FF}'
            | '\u{AC00}'..='\u{D7AF}'
    )
}

pub(super) fn pinned_rank(pos: &str) -> u8 {
    match pos {
        "top" => 0,
        "before_context" => 1,
        "after_context" => 2,
        "bottom" => 3,
        _ => 2,
    }
}

/// 单条内容拼装后的提示词总量上限；超出时不调用模型，直接转人工待审
pub const MAX_PROMPT_TOKENS: u32 = 12_000;

/// 对原始模板做单次扫描填充。
///
/// 填入的值直接写入输出，绝不再次解析，因此帖子正文里的 `{{author_ip}}` 等字样只会原样保留，
/// 既不能突破隔离区，也不能让提示词成倍膨胀。未知变量保持原文。
pub(super) fn render_template_once<'a>(template: &str, lookup: impl Fn(&str) -> Option<&'a str>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        if let Some(close) = after.find("}}")
            && let Some(value) = lookup(&after[..close])
        {
            out.push_str(value);
            rest = &after[close + 2..];
        } else {
            // 只前进一个花括号，兼容 `{{{content}}` 这类紧邻写法
            out.push('{');
            rest = &rest[open + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// 判定步骤拼装器
pub struct PromptAssembler;

impl PromptAssembler {
    pub fn assemble(steps: &[PromptStep], vars: &PromptVars) -> (Vec<PromptBlockPreview>, u32) {
        let mut active: Vec<&PromptStep> = steps.iter().filter(|s| s.enabled).collect();
        active.sort_by(|a, b| {
            pinned_rank(&a.pinned_position)
                .cmp(&pinned_rank(&b.pinned_position))
                .then_with(|| a.order.cmp(&b.order))
                .then_with(|| a.id.cmp(&b.id))
        });

        let wrapped_title = wrap_untrusted_content("thread_title", &vars.thread_title);
        let wrapped_parent = vars
            .parent_content
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|p| wrap_untrusted_content("parent_content", p))
            .unwrap_or_default();
        let wrapped_content = wrap_untrusted_content("content", &vars.content);
        let wrapped_author = wrap_untrusted_content("author_name", &vars.author_name);
        let wrapped_ip = wrap_untrusted_content("author_ip", &vars.author_ip);
        let level_str = vars.author_level.to_string();

        let mut blocks = Vec::with_capacity(active.len());
        let mut total_tokens = 0u32;

        let safe_forum_name = escape_boundary_tags(&vars.forum_name);
        // 命中的吧规词库作为可信策略指导置于 <untrusted_data> 之外，仅转义边界标签防止词条摘录伪造指令
        let safe_matched_lore = if vars.matched_lore.trim().is_empty() {
            String::new()
        } else {
            format!(
                "<forum_rules>\n{}\n</forum_rules>",
                escape_boundary_tags(&vars.matched_lore)
            )
        };

        for step in active {
            // 动态吧规块在无命中词条时跳过输出，避免发送空标题噪声
            if safe_matched_lore.is_empty()
                && step.content.trim() == "参考吧规词库：\n{{matched_lore}}"
            {
                continue;
            }
            let rendered = render_template_once(&step.content, |name| match name {
                "forum_name" => Some(safe_forum_name.as_str()),
                "thread_title" => Some(wrapped_title.as_str()),
                "parent_content" => Some(wrapped_parent.as_str()),
                "content" => Some(wrapped_content.as_str()),
                "author_name" => Some(wrapped_author.as_str()),
                "author_level" => Some(level_str.as_str()),
                "author_ip" => Some(wrapped_ip.as_str()),
                "matched_lore" => Some(safe_matched_lore.as_str()),
                _ => None,
            });

            let tokens = estimate_tokens(&rendered);
            total_tokens = total_tokens.saturating_add(tokens);
            blocks.push(PromptBlockPreview {
                name: step.name.clone(),
                role: step.role.clone(),
                estimated_tokens: tokens,
                content: rendered,
            });
        }

        (blocks, total_tokens)
    }
}

/// 逛吧显示控制与兴趣雷达单条评估输入
#[derive(Debug, Clone)]
pub struct BrowseItemInput {
    pub fid: i64,
    pub tid: i64,
    pub pid: Option<i64>,
    pub forum_name: String,
    pub title: String,
    pub content: String,
    pub content_type: String,
    pub author_name: String,
    pub author_level: u32,
    pub author_ip: String,
    pub user_tags: Vec<String>,
    pub has_images: bool,
    pub has_external_links: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadarHit {
    pub preset_id: String,
    pub preset_name: String,
    pub fid: i64,
    pub tid: i64,
    pub pid: Option<i64>,
    pub title: String,
    pub badge_label: Option<String>,
    pub notify_event: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseItemOverlay {
    pub display_mode: DisplayMode,
    pub badges: Vec<ContentBadge>,
    pub matched_preset_ids: Vec<String>,
    pub radar_hits: Vec<RadarHit>,
}

fn parse_display_mode(mode: Option<&str>) -> DisplayMode {
    match mode.unwrap_or("normal") {
        "dimmed" => DisplayMode::Dimmed,
        "collapsed" => DisplayMode::Collapsed,
        "hidden" => DisplayMode::Hidden,
        "highlighted" => DisplayMode::Highlighted,
        _ => DisplayMode::Normal,
    }
}

fn display_mode_rank(mode: DisplayMode) -> u8 {
    match mode {
        DisplayMode::Normal => 0,
        DisplayMode::Highlighted => 1,
        DisplayMode::Dimmed => 2,
        DisplayMode::Collapsed => 3,
        DisplayMode::Hidden => 4,
    }
}

/// 逛吧控制与兴趣雷达评估器
pub struct BrowseEvaluation;

impl BrowseEvaluation {
    pub fn evaluate_browse_item(
        item: &BrowseItemInput,
        presets: &[RulePreset],
        cleaners: &[TextCleaner],
    ) -> BrowseItemOverlay {
        let cleaned_title = apply_cleaners(&item.title, cleaners, TextCleanerStage::PreMatch);
        let cleaned_content = apply_cleaners(&item.content, cleaners, TextCleanerStage::PreMatch);

        let ctx = EvalContext {
            fid: item.fid,
            forum_name: item.forum_name.clone(),
            thread_title: cleaned_title,
            parent_content: None,
            content: cleaned_content,
            content_type: item.content_type.clone(),
            author_name: item.author_name.clone(),
            author_level: item.author_level,
            author_ip: item.author_ip.clone(),
            user_tags: item.user_tags.clone(),
            has_images: item.has_images,
            has_external_links: item.has_external_links,
            is_protected_user: false,
            ..Default::default()
        };

        let mut display_mode = DisplayMode::Normal;
        let mut badges = Vec::new();
        let mut matched_preset_ids = Vec::new();
        let mut radar_hits = Vec::new();

        for preset in presets {
            if !preset.enabled {
                continue;
            }
            if !matches!(
                preset.scope,
                RuleScope::BrowseControl | RuleScope::InterestRadar
            ) {
                continue;
            }
            if !preset.forum_fids.is_empty() && !preset.forum_fids.contains(&item.fid) {
                continue;
            }
            if !QuickConditionMatcher::matches(&preset.quick_condition, &ctx) {
                continue;
            }

            matched_preset_ids.push(preset.id.clone());

            let candidate_mode = parse_display_mode(preset.action.display_mode.as_deref());
            if display_mode_rank(candidate_mode) > display_mode_rank(display_mode) {
                display_mode = candidate_mode;
            }

            if let Some(label) = preset.action.badge_label.as_deref().filter(|s| !s.is_empty()) {
                let default_tone = match preset.scope {
                    RuleScope::InterestRadar => "info",
                    _ => match candidate_mode {
                        DisplayMode::Hidden => "danger",
                        DisplayMode::Collapsed | DisplayMode::Dimmed => "warn",
                        DisplayMode::Highlighted => "info",
                        DisplayMode::Normal => "neutral",
                    },
                };
                badges.push(ContentBadge {
                    label: label.to_string(),
                    tone: preset
                        .action
                        .badge_tone
                        .clone()
                        .unwrap_or_else(|| default_tone.to_string()),
                    source: "rule".to_string(),
                });
            }

            if preset.scope == RuleScope::InterestRadar {
                radar_hits.push(RadarHit {
                    preset_id: preset.id.clone(),
                    preset_name: preset.name.clone(),
                    fid: item.fid,
                    tid: item.tid,
                    pid: item.pid,
                    title: item.title.clone(),
                    badge_label: preset.action.badge_label.clone(),
                    notify_event: preset.action.notify_event.clone(),
                });
            }
        }

        BrowseItemOverlay {
            display_mode,
            badges,
            matched_preset_ids,
            radar_hits,
        }
    }
}

/// 吧务自动巡检评估结果
#[derive(Debug, Clone)]
pub enum PatrolOutcome {
    Skipped { reason: String },
    DryRunMatched { result: RuleTestResult },
    SendToReview { result: RuleTestResult },
    AutoExecute { result: RuleTestResult, action: String },
    CircuitBreakerTripped { key: String, result: RuleTestResult },
}


/// 核心规则执行与试跑引擎
pub struct RuleEngine {
    decision_cache: Arc<DecisionFingerprintCache>,
}

impl Default for RuleEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl RuleEngine {
    pub fn new() -> Self {
        Self {
            decision_cache: Arc::new(DecisionFingerprintCache::default()),
        }
    }

    pub fn with_decision_cache(decision_cache: Arc<DecisionFingerprintCache>) -> Self {
        Self { decision_cache }
    }

    pub fn decision_cache(&self) -> Arc<DecisionFingerprintCache> {
        Arc::clone(&self.decision_cache)
    }

    pub fn decision_cache_stats(&self) -> DecisionCacheStats {
        self.decision_cache.stats()
    }

    pub fn invalidate_preset_cache(&self, preset_id: &str) {
        self.decision_cache.invalidate_preset(preset_id);
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn evaluate_patrol_item_cached(
        &self,
        ctx: &EvalContext,
        preset: &RulePreset,
        cleaners: &[TextCleaner],
        lore: &[LoreEntry],
        breaker: &CircuitBreaker,
        llm: Option<&dyn LlmClient>,
        provider: Option<&ResolvedProvider>,
        now: DateTime<Utc>,
        images: Vec<crate::llm::LlmImagePart>,
    ) -> Result<PatrolOutcome, EngineError> {
        Self::evaluate_patrol_item_with_images_and_cache(
            ctx,
            preset,
            cleaners,
            lore,
            breaker,
            llm,
            provider,
            now,
            images,
            Some(&self.decision_cache),
        )
        .await
    }

    pub async fn test_rule(
        req: &RuleTestRequest,
        preset: &RulePreset,
        cleaners: &[TextCleaner],
        lore: &[LoreEntry],
        llm: Option<&dyn LlmClient>,
        provider: Option<&ResolvedProvider>,
    ) -> Result<RuleTestResult, EngineError> {
        let start = Instant::now();
        let cleaned_title = apply_cleaners(&req.thread_title, cleaners, TextCleanerStage::PreMatch);
        let cleaned_parent = req
            .parent_content
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|p| apply_cleaners(p, cleaners, TextCleanerStage::PreMatch));
        let cleaned_content = apply_cleaners(&req.content, cleaners, TextCleanerStage::PreMatch);

        let ctx = EvalContext {
            fid: req.fid.unwrap_or(0),
            forum_name: req.forum_name.clone(),
            thread_title: cleaned_title.clone(),
            parent_content: cleaned_parent.clone(),
            content: cleaned_content.clone(),
            content_type: "post".to_string(),
            author_name: req.author_name.clone(),
            author_level: req.author_level,
            author_ip: req.author_ip.clone(),
            user_tags: Vec::new(),
            has_images: false,
            has_external_links: has_external_link(&cleaned_content)
                || has_external_link(&cleaned_title),
            is_protected_user: false,
            ..Default::default()
        };

        let quick_filter_matched = QuickConditionMatcher::matches(&preset.quick_condition, &ctx);
        let texts = [cleaned_title.as_str(), cleaned_content.as_str()];
        let resolved_knowledge = KnowledgeResolver::resolve(
            lore,
            &KnowledgeResolveInput {
                fid: req.fid,
                texts: &texts,
                consumer: KnowledgeConsumer::Patrol,
                max_tokens: PATROL_KNOWLEDGE_TOKEN_BUDGET,
                cleaners: &[],
                profile: None,
                mounted_lore_ids: None,
            },
        );
        let matched_lore_ids: Vec<String> = resolved_knowledge
            .matched_entries
            .iter()
            .map(|e| e.id.clone())
            .collect();
        let matched_lore_titles: Vec<String> = resolved_knowledge
            .matched_entries
            .iter()
            .map(|e| e.title.clone())
            .collect();

        let vars = PromptVars {
            forum_name: req.forum_name.clone(),
            thread_title: cleaned_title.clone(),
            parent_content: cleaned_parent.clone(),
            content: cleaned_content.clone(),
            author_name: req.author_name.clone(),
            author_level: req.author_level,
            author_ip: req.author_ip.clone(),
            matched_lore: resolved_knowledge.rendered_plain_escaped,
        };
        let (prompt_blocks, total_estimated_tokens) = PromptAssembler::assemble(&preset.steps, &vars);

        let verdict = if quick_filter_matched
            && req.run_model
            && preset.use_ai_review
            && total_estimated_tokens <= MAX_PROMPT_TOKENS
        {
            if let (Some(client), Some(prov)) = (llm, provider) {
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
                let post_cleaned =
                    apply_cleaners(&resp.content, cleaners, TextCleanerStage::PostModel);
                let mut v = parse_verdict_json(&post_cleaned)?;
                if v.thinking.is_none() {
                    v.thinking = resp.thinking;
                }
                Some(v)
            } else {
                None
            }
        } else {
            None
        };

        let final_action = resolve_final_action(quick_filter_matched, preset, verdict.as_ref());
        let elapsed_ms = start.elapsed().as_millis() as u64;

        Ok(RuleTestResult {
            cleaned_content,
            quick_filter_matched,
            matched_lore_ids,
            matched_lore_titles,
            prompt_blocks,
            total_estimated_tokens,
            verdict,
            final_action,
            elapsed_ms,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn evaluate_patrol_item(
        ctx: &EvalContext,
        preset: &RulePreset,
        cleaners: &[TextCleaner],
        lore: &[LoreEntry],
        breaker: &CircuitBreaker,
        llm: Option<&dyn LlmClient>,
        provider: Option<&ResolvedProvider>,
        now: DateTime<Utc>,
    ) -> Result<PatrolOutcome, EngineError> {
        Self::evaluate_patrol_item_with_images(
            ctx,
            preset,
            cleaners,
            lore,
            breaker,
            llm,
            provider,
            now,
            Vec::new(),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn evaluate_patrol_item_with_images(
        ctx: &EvalContext,
        preset: &RulePreset,
        cleaners: &[TextCleaner],
        lore: &[LoreEntry],
        breaker: &CircuitBreaker,
        llm: Option<&dyn LlmClient>,
        provider: Option<&ResolvedProvider>,
        now: DateTime<Utc>,
        images: Vec<crate::llm::LlmImagePart>,
    ) -> Result<PatrolOutcome, EngineError> {
        Self::evaluate_patrol_item_with_images_and_cache(
            ctx,
            preset,
            cleaners,
            lore,
            breaker,
            llm,
            provider,
            now,
            images,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn evaluate_patrol_item_with_images_and_cache(
        ctx: &EvalContext,
        preset: &RulePreset,
        cleaners: &[TextCleaner],
        lore: &[LoreEntry],
        breaker: &CircuitBreaker,
        llm: Option<&dyn LlmClient>,
        provider: Option<&ResolvedProvider>,
        now: DateTime<Utc>,
        images: Vec<crate::llm::LlmImagePart>,
        decision_cache: Option<&DecisionFingerprintCache>,
    ) -> Result<PatrolOutcome, EngineError> {
        if !preset.enabled {
            return Ok(PatrolOutcome::Skipped {
                reason: "策略方案未启用".to_string(),
            });
        }
        if preset.scope != RuleScope::ForumPatrol {
            return Ok(PatrolOutcome::Skipped {
                reason: "非吧务巡检策略方案".to_string(),
            });
        }
        if !preset.forum_fids.is_empty() && !preset.forum_fids.contains(&ctx.fid) {
            return Ok(PatrolOutcome::Skipped {
                reason: "当前贴吧不在策略适用范围内".to_string(),
            });
        }
        if ctx.is_protected_user {
            return Ok(PatrolOutcome::Skipped {
                reason: "受保护用户（吧务或白名单）".to_string(),
            });
        }

        let cleaned_title = apply_cleaners(&ctx.thread_title, cleaners, TextCleanerStage::PreMatch);
        let cleaned_parent = ctx
            .parent_content
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|p| apply_cleaners(p, cleaners, TextCleanerStage::PreMatch));
        let cleaned_content = apply_cleaners(&ctx.content, cleaners, TextCleanerStage::PreMatch);
        let has_images = ctx.has_images || !images.is_empty();
        let has_external_links = ctx.has_external_links
            || has_external_link(&cleaned_content)
            || has_external_link(&cleaned_title);
        let eval_ctx = EvalContext {
            thread_title: cleaned_title.clone(),
            parent_content: cleaned_parent.clone(),
            content: cleaned_content.clone(),
            has_images,
            has_external_links,
            ..ctx.clone()
        };

        let quick_filter_matched = QuickConditionMatcher::matches(&preset.quick_condition, &eval_ctx);
        let start = Instant::now();
        let texts = [cleaned_title.as_str(), cleaned_content.as_str()];
        let resolved_knowledge = KnowledgeResolver::resolve(
            lore,
            &KnowledgeResolveInput {
                fid: (ctx.fid > 0).then_some(ctx.fid),
                texts: &texts,
                consumer: KnowledgeConsumer::Patrol,
                max_tokens: PATROL_KNOWLEDGE_TOKEN_BUDGET,
                cleaners: &[],
                profile: ctx.forum_profile.as_ref(),
                mounted_lore_ids: None,
            },
        );
        let matched_lore_ids: Vec<String> = resolved_knowledge
            .matched_entries
            .iter()
            .map(|e| e.id.clone())
            .collect();
        let matched_lore_titles: Vec<String> = resolved_knowledge
            .matched_entries
            .iter()
            .map(|e| e.title.clone())
            .collect();

        let vars = PromptVars {
            forum_name: ctx.forum_name.clone(),
            thread_title: cleaned_title.clone(),
            parent_content: cleaned_parent.clone(),
            content: cleaned_content.clone(),
            author_name: ctx.author_name.clone(),
            author_level: ctx.author_level,
            author_ip: ctx.author_ip.clone(),
            matched_lore: resolved_knowledge.rendered_plain_escaped,
        };
        let (prompt_blocks, total_estimated_tokens) = PromptAssembler::assemble(&preset.steps, &vars);

        let prompt_too_large = total_estimated_tokens > MAX_PROMPT_TOKENS;
        if prompt_too_large && quick_filter_matched && preset.use_ai_review {
            tracing::warn!(
                preset_id = %preset.id,
                fid = ctx.fid,
                estimated_tokens = total_estimated_tokens,
                "单条内容过长，已跳过智能复核并转入人工待审"
            );
        }
        let verdict = if quick_filter_matched && preset.use_ai_review && !prompt_too_large {
            if let (Some(client), Some(prov)) = (llm, provider) {
                // 仅纯文本巡检参与内容指纹缓存；带图多模态调用依赖图片字节，始终实时调用模型
                let cache_key = if images.is_empty() && decision_cache.is_some() {
                    let version_hash = format!(
                        "{}:{}",
                        DecisionFingerprintCache::compute_preset_version_hash(preset, lore),
                        resolved_knowledge.fingerprint
                    );
                    let model_key = format!("{}:{}", prov.provider.id, prov.provider.model_name);
                    Some(DecisionFingerprintCache::build_key(
                        &preset.id,
                        &version_hash,
                        &model_key,
                        &ctx.forum_name,
                        ctx.author_level,
                        &cleaned_title,
                        &cleaned_content,
                        cleaned_parent.as_deref(),
                        has_images,
                    ))
                } else {
                    None
                };

                let cached_verdict = match (decision_cache, cache_key.as_deref()) {
                    (Some(cache), Some(key)) => cache.get(key, now),
                    _ => None,
                };

                if let Some(v) = cached_verdict {
                    Some(v)
                } else {
                    let last_user_idx = prompt_blocks.iter().rposition(|b| b.role == "user");
                    let mut pending_images = if images.is_empty() {
                        None
                    } else {
                        Some(images)
                    };
                    let mut messages: Vec<LlmMessage> = prompt_blocks
                        .iter()
                        .enumerate()
                        .map(|(idx, b)| {
                            let msg = LlmMessage {
                                role: b.role.clone(),
                                content: b.content.clone(),
                                reasoning_content: None,
                                thinking_signature: None,
                                images: Vec::new(),
                                tool_call_id: None,
                                tool_name: None,
                                tool_calls: Vec::new(),
                            };
                            if Some(idx) == last_user_idx
                                && let Some(imgs) = pending_images.take()
                            {
                                msg.with_images(imgs)
                            } else {
                                msg
                            }
                        })
                        .collect();
                    if let Some(imgs) = pending_images.take() {
                        messages.push(
                            LlmMessage::user("请结合附带图片判断是否违规。").with_images(imgs),
                        );
                    }
                    let resp = client.complete(prov, &messages, &[]).await?;
                    let post_cleaned =
                        apply_cleaners(&resp.content, cleaners, TextCleanerStage::PostModel);
                    let mut v = parse_verdict_json(&post_cleaned)?;
                    if v.thinking.is_none() {
                        v.thinking = resp.thinking;
                    }
                    if let (Some(cache), Some(key)) = (decision_cache, cache_key) {
                        cache.insert(key, preset.id.clone(), v.clone(), now);
                    }
                    Some(v)
                }
            } else {
                None
            }
        } else {
            None
        };

        let final_action = resolve_final_action(quick_filter_matched, preset, verdict.as_ref());
        let result = RuleTestResult {
            cleaned_content,
            quick_filter_matched,
            matched_lore_ids,
            matched_lore_titles,
            prompt_blocks,
            total_estimated_tokens,
            verdict,
            final_action: final_action.clone(),
            elapsed_ms: start.elapsed().as_millis() as u64,
        };

        if !quick_filter_matched {
            return Ok(PatrolOutcome::Skipped {
                reason: "未命中初筛条件".to_string(),
            });
        }
        if result.verdict.as_ref().is_some_and(|v| !v.violated) || final_action == "none" {
            return Ok(PatrolOutcome::Skipped {
                reason: "复核未判定违规".to_string(),
            });
        }
        if preset.dry_run {
            return Ok(PatrolOutcome::DryRunMatched { result });
        }
        let Some(parsed_final) = ModerationAction::parse(&final_action) else {
            tracing::warn!(
                preset_id = %preset.id,
                final_action = %final_action,
                "巡检最终动作不在允许枚举内，已强制转入人工待审"
            );
            return Ok(PatrolOutcome::SendToReview { result });
        };
        if !parsed_final.is_auto_executable() {
            return Ok(PatrolOutcome::SendToReview { result });
        }
        let preset_allowed = ModerationAction::parse(&preset.action.moderation_action)
            .unwrap_or(ModerationAction::Review);
        let safe_action = intersect_moderation_action(preset_allowed, Some(parsed_final));
        if !safe_action.is_auto_executable() {
            return Ok(PatrolOutcome::SendToReview { result });
        }

        let key = format!("{}:{}", preset.id, ctx.fid);
        if !breaker.check_and_record(&key, preset.max_actions_per_10min, now) {
            return Ok(PatrolOutcome::CircuitBreakerTripped { key, result });
        }

        Ok(PatrolOutcome::AutoExecute {
            result,
            action: safe_action.as_str().to_string(),
        })
    }
}

pub(crate) fn resolve_final_action(
    quick_filter_matched: bool,
    preset: &RulePreset,
    verdict: Option<&tieba_prime_domain::AiVerdict>,
) -> String {
    if !quick_filter_matched {
        return ModerationAction::None.as_str().to_string();
    }

    let allowed = match ModerationAction::parse(&preset.action.moderation_action) {
        Some(a) => a,
        None => {
            tracing::warn!(
                preset_id = %preset.id,
                moderation_action = %preset.action.moderation_action,
                "策略动作配置无法识别，已降级为人工待审"
            );
            ModerationAction::Review
        }
    };

    if let Some(v) = verdict {
        if !v.violated {
            return ModerationAction::None.as_str().to_string();
        }
        if preset.dry_run {
            return "dry_run_match".to_string();
        }
        if allowed == ModerationAction::None {
            return ModerationAction::None.as_str().to_string();
        }
        if allowed == ModerationAction::Review {
            return ModerationAction::Review.as_str().to_string();
        }
        if v.confidence >= preset.auto_execute_confidence {
            let suggested = ModerationAction::parse(&v.suggested_action);
            if suggested.is_none() {
                tracing::warn!(
                    preset_id = %preset.id,
                    suggested_action = %v.suggested_action,
                    "模型建议动作不在允许枚举内，已降级为人工待审"
                );
            }
            return intersect_moderation_action(allowed, suggested)
                .as_str()
                .to_string();
        }
        if v.confidence >= preset.review_confidence {
            return ModerationAction::Review.as_str().to_string();
        }
        return ModerationAction::None.as_str().to_string();
    }

    if preset.dry_run {
        return "dry_run_match".to_string();
    }
    if preset.use_ai_review {
        return ModerationAction::Review.as_str().to_string();
    }
    allowed.as_str().to_string()
}

