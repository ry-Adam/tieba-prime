use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow};
use tieba_prime_domain::{
    ContentSnapshot, ForumAnalysisProfile, HistoryAnalysisLayer, HistoryAnalysisResult, LoreEntry,
    TextCleaner,
};
use tieba_prime_engine::{
    ANALYSIS_KNOWLEDGE_TOKEN_BUDGET, KnowledgeConsumer, KnowledgeResolveInput, KnowledgeResolver,
    ResolvedKnowledge,
};

use crate::state::AppState;

use super::heuristics::run_quick_analysis_pure_with_ip;
use super::profile::{cache_key_for_layer, resolve_effective_profile};

/// 推算用户在历史采样发言中最常活跃的贴吧 fid（用于通用查成分模式 fid=0 场景）
pub fn dominant_forum_fid(posts: &[ContentSnapshot]) -> Option<i64> {
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for p in posts {
        if p.fid > 0 {
            *counts.entry(p.fid).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|(fid_a, cnt_a), (fid_b, cnt_b)| cnt_a.cmp(cnt_b).then_with(|| fid_b.cmp(fid_a)))
        .map(|(fid, _)| fid)
}

/// 为查成分 L1/L2 统一解析命中的贴吧黑话与本吧词条（支持通用模式自动挂载最常活跃吧词条）
pub fn resolve_analysis_knowledge(
    all_lore: &[LoreEntry],
    cleaners: &[TextCleaner],
    fid: i64,
    profile: Option<&ForumAnalysisProfile>,
    posts: &[ContentSnapshot],
) -> ResolvedKnowledge {
    let effective_fid = if fid > 0 {
        Some(fid)
    } else {
        dominant_forum_fid(posts)
    };
    let mut owned_texts: Vec<String> = Vec::with_capacity(posts.len());
    for p in posts {
        let mut combined = String::new();
        if !p.title.trim().is_empty() {
            combined.push_str(p.title.trim());
            combined.push('\n');
        }
        if !p.content.trim().is_empty() {
            combined.push_str(p.content.trim());
        }
        if !combined.is_empty() {
            owned_texts.push(combined);
        }
    }
    let text_refs: Vec<&str> = owned_texts.iter().map(String::as_str).collect();
    KnowledgeResolver::resolve(
        all_lore,
        &KnowledgeResolveInput {
            fid: effective_fid,
            texts: &text_refs,
            consumer: KnowledgeConsumer::HistoryAnalysis,
            max_tokens: ANALYSIS_KNOWLEDGE_TOKEN_BUDGET,
            cleaners,
            profile,
            mounted_lore_ids: None,
        },
    )
}

/// 收集用户近期公开记录与本地归档记录（去重合并，供 L1/L2 使用）。
pub async fn collect_user_history_samples(
    state: &AppState,
    portrait: &str,
    max_items: usize,
) -> Vec<ContentSnapshot> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Ok((_, bduss, _)) = state.auth_tuple_or_guest(None).await
        && let Ok(live) = state.tieba.get_user_posts(portrait, 1, &bduss).await
    {
        for p in live {
            let key = format!(
                "{}:{}:{}:{}",
                p.fid,
                p.tid,
                p.pid.unwrap_or(0),
                p.cid.unwrap_or(0)
            );
            if seen.insert(key) {
                out.push(p);
            }
            if out.len() >= max_items {
                return out;
            }
        }
    }

    if let Ok(local) = state.store.list_archived_posts(portrait).await {
        for p in local {
            let key = format!(
                "{}:{}:{}:{}",
                p.fid,
                p.tid,
                p.pid.unwrap_or(0),
                p.cid.unwrap_or(0)
            );
            if seen.insert(key) {
                out.push(p);
            }
            if out.len() >= max_items {
                return out;
            }
        }
    }

    out
}

/// 第一层「历史智能分析」规则初筛（带 6 小时缓存，零模型额度）。
pub async fn run_quick_analysis(
    state: &AppState,
    portrait: &str,
    fid: i64,
    force_refresh: bool,
) -> Result<HistoryAnalysisResult> {
    let portrait = portrait.trim();
    if portrait.is_empty() {
        return Err(anyhow!("缺少目标用户标识 portrait"));
    }
    let forum_fname = state
        .store
        .get_forum(fid)
        .await
        .ok()
        .flatten()
        .map(|f| f.fname)
        .unwrap_or_default();
    let profile = resolve_effective_profile(state, fid, &forum_fname).await?;
    let all_lore = state.store.list_lore_entries().await.unwrap_or_default();
    let cleaners = state.store.list_text_cleaners().await.unwrap_or_default();
    let base_knowledge = resolve_analysis_knowledge(
        &all_lore,
        &cleaners,
        fid,
        (fid > 0).then_some(&profile),
        &[],
    );
    let raw_hash = format!("{}:{}", profile.compute_hash(), base_knowledge.fingerprint);
    let cache_hash = cache_key_for_layer(&raw_hash, HistoryAnalysisLayer::Statistical);

    if !force_refresh
        && let Some(mut cached) = state
            .store
            .get_history_analysis_cache(portrait, fid, &cache_hash)
            .await?
    {
        cached.profile_hash = raw_hash;
        cached.cached = true;
        return Ok(cached);
    }

    let posts = collect_user_history_samples(state, portrait, 60).await;
    let active_profile = if fid > 0 {
        Some(profile.clone())
    } else if let Some(top_fid) = dominant_forum_fid(&posts) {
        state
            .store
            .get_forum_analysis_profile(top_fid)
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let resolved_knowledge = resolve_analysis_knowledge(
        &all_lore,
        &cleaners,
        fid,
        active_profile.as_ref(),
        &posts,
    );
    let ip_location = state
        .build_user_card_lite(portrait)
        .await
        .map(|c| c.ip_location)
        .unwrap_or_default();
    let mut result =
        run_quick_analysis_pure_with_ip(portrait, fid, &forum_fname, &profile, &posts, &ip_location);
    result.matched_slang_notes = resolved_knowledge.matched_slang_notes;
    let mut to_store = result.clone();
    to_store.profile_hash = cache_hash;
    let _ = state.store.upsert_history_analysis_cache(&to_store).await;
    result.profile_hash = raw_hash;
    Ok(result)
}

