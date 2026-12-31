use std::sync::Arc;

use chrono::{Duration, Utc};
use tieba_prime_domain::{DimensionScoreItem, HistoryAnalysisLayer, HistoryAnalysisResult};
use crate::state::AppState;

use super::{MAX_DEEP_POSTS, MAX_DIMENSIONS};
use super::deep_llm::{
    DeepLlmOutput, build_deep_analysis_prompt_with_knowledge_and_ip, extract_json_object,
    parse_hint_level, verify_deep_evidences,
};
use super::profile::{
    cache_key_for_layer, resolve_effective_profile, sanitize_keywords, sanitize_untrusted_text,
};
use super::sampling::{collect_user_history_samples, dominant_forum_fid, resolve_analysis_knowledge};
use super::L2_CACHE_TTL_HOURS;

#[derive(Debug, Clone)]
pub enum DeepAnalysisError {
    NoModelConfigured(String),
    BudgetExceeded(String),
    UpstreamOrParse(String),
}

type DeepFlightSlot =
    Arc<tokio::sync::Mutex<Option<std::result::Result<HistoryAnalysisResult, DeepAnalysisError>>>>;

fn deep_analysis_inflight_map()
-> &'static tokio::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>> {
    static INFLIGHT: std::sync::OnceLock<
        tokio::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>>,
    > = std::sync::OnceLock::new();
    INFLIGHT.get_or_init(|| tokio::sync::Mutex::new(std::collections::HashMap::new()))
}

fn deep_analysis_results_map()
-> &'static tokio::sync::Mutex<std::collections::HashMap<String, DeepFlightSlot>> {
    static RESULTS: std::sync::OnceLock<
        tokio::sync::Mutex<std::collections::HashMap<String, DeepFlightSlot>>,
    > = std::sync::OnceLock::new();
    RESULTS.get_or_init(|| tokio::sync::Mutex::new(std::collections::HashMap::new()))
}

struct DeepFlightGuard {
    key: String,
    notify: Arc<tokio::sync::Notify>,
}

impl Drop for DeepFlightGuard {
    fn drop(&mut self) {
        let key = self.key.clone();
        let notify = self.notify.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let mut map = deep_analysis_inflight_map().lock().await;
                if map
                    .get(&key)
                    .is_some_and(|cur| Arc::ptr_eq(cur, &notify))
                {
                    map.remove(&key);
                }
                drop(map);
                notify.notify_waiters();
            });
        }
    }
}

/// 第二层「历史智能分析」语义深度分析（带 24h 缓存，严格防指令注入隔离与 JSON 校验）。
pub async fn run_deep_analysis(
    state: &AppState,
    portrait: &str,
    fid: i64,
    force_refresh: bool,
) -> std::result::Result<HistoryAnalysisResult, DeepAnalysisError> {
    let portrait = portrait.trim();
    if portrait.is_empty() {
        return Err(DeepAnalysisError::UpstreamOrParse(
            "缺少目标用户标识 portrait".to_string(),
        ));
    }
    let forum_fname = state
        .store
        .get_forum(fid)
        .await
        .ok()
        .flatten()
        .map(|f| f.fname)
        .unwrap_or_default();
    let profile = resolve_effective_profile(state, fid, &forum_fname)
        .await
        .map_err(|e| DeepAnalysisError::UpstreamOrParse(format!("读取本吧分析口径失败：{e}")))?;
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
    let cache_hash = cache_key_for_layer(&raw_hash, HistoryAnalysisLayer::LlmAssisted);

    if !force_refresh
        && let Ok(Some(mut cached)) = state
            .store
            .get_history_analysis_cache(portrait, fid, &cache_hash)
            .await
    {
        cached.profile_hash = raw_hash;
        cached.cached = true;
        return Ok(cached);
    }

    let cfg = state
        .store
        .get_assistant_config()
        .await
        .map_err(|e| DeepAnalysisError::UpstreamOrParse(format!("读取助手配置失败：{e}")))?;
    if !state
        .budget
        .check_budget(cfg.routing.daily_token_budget, Utc::now())
        .is_ok()
    {
        return Err(DeepAnalysisError::BudgetExceeded(
            "已达到今日模型调用额度上限，请明日再试或在设置中调整上限".to_string(),
        ));
    }

    let (adapter, provider) = state
        .build_routed_llm_for_role("assistant", None)
        .await
        .map_err(|e| DeepAnalysisError::UpstreamOrParse(format!("加载模型配置失败：{e}")))?
        .ok_or_else(|| {
            DeepAnalysisError::NoModelConfigured(
                "尚未配置可用模型接口，请前往「设置 → 模型」添加并启用后再试".to_string(),
            )
        })?;

    let posts = collect_user_history_samples(state, portrait, MAX_DEEP_POSTS).await;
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
    // Wave 3C (R5-P2-15): fid == 0 通用模式下把主导贴吧画像/术语指纹纳入缓存键，避免串吧复用
    let effective_cache_hash = if fid == 0
        && let Some(ref ap) = active_profile
    {
        let dom_json = serde_json::to_string(ap).unwrap_or_default();
        let mut s = format!("{cache_hash}:dom:{}:{dom_json}:", ap.fid);
        s.push_str(&resolved_knowledge.fingerprint);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&s, &mut h);
        format!("{:016x}", std::hash::Hasher::finish(&h))
    } else {
        cache_hash
    };
    if !force_refresh
        && let Ok(Some(cached)) = state
            .store
            .get_history_analysis_cache(portrait, fid, &effective_cache_hash)
            .await
    {
        return Ok(cached);
    }

    // Wave 3C (R5-P2-15): 同 (portrait, fid, mode, effective_cache_hash) 单飞去重，避免并发重复调用 LLM
    let flight_key = format!("{portrait}:{fid}:deep:{effective_cache_hash}");
    let (is_leader, notify, slot) = {
        let mut inflight = deep_analysis_inflight_map().lock().await;
        let mut results = deep_analysis_results_map().lock().await;
        if let Some(existing_notify) = inflight.get(&flight_key).cloned() {
            let slot = results
                .entry(flight_key.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(None)))
                .clone();
            (false, existing_notify, slot)
        } else {
            let n = Arc::new(tokio::sync::Notify::new());
            let slot = Arc::new(tokio::sync::Mutex::new(None));
            inflight.insert(flight_key.clone(), n.clone());
            results.insert(flight_key.clone(), slot.clone());
            (true, n, slot)
        }
    };
    if !is_leader {
        notify.notified().await;
        if let Some(res) = slot.lock().await.clone() {
            return res;
        }
        if let Ok(Some(cached)) = state
            .store
            .get_history_analysis_cache(portrait, fid, &effective_cache_hash)
            .await
        {
            return Ok(cached);
        }
        return Err(DeepAnalysisError::UpstreamOrParse(
            "并发分析任务提前结束，请重试".to_string(),
        ));
    }
    let _flight_guard = DeepFlightGuard {
        key: flight_key.clone(),
        notify: notify.clone(),
    };
    let ip_location = state
        .build_user_card_lite(portrait)
        .await
        .map(|c| c.ip_location)
        .unwrap_or_default();
    let messages = build_deep_analysis_prompt_with_knowledge_and_ip(
        portrait,
        &profile,
        &posts,
        Some(&resolved_knowledge),
        &ip_location,
    );
    // RoleRoutedLlmAdapter 内部通过 RoutedLlmClient 执行 try_reserve + settle_completed 统一记账，
    // 此处不再重复调用 record_usage，避免双倍计费。
    let resp = match adapter.complete(&provider, &messages, &[]).await {
        Ok(r) => r,
        Err(e) => {
            let err = DeepAnalysisError::UpstreamOrParse(format!("深度语义分析请求失败：{e}"));
            *slot.lock().await = Some(Err(err.clone()));
            deep_analysis_results_map().lock().await.remove(&flight_key);
            return Err(err);
        }
    };

    let json_slice = match extract_json_object(&resp.content) {
        Some(s) => s,
        None => {
            let err = DeepAnalysisError::UpstreamOrParse(
                "模型未返回合法的结构化分析结果（缺少 JSON 对象），请重试或更换模型".to_string(),
            );
            *slot.lock().await = Some(Err(err.clone()));
            deep_analysis_results_map().lock().await.remove(&flight_key);
            return Err(err);
        }
    };
    let parsed: DeepLlmOutput = match serde_json::from_str(json_slice) {
        Ok(p) => p,
        Err(e) => {
            let err = DeepAnalysisError::UpstreamOrParse(format!(
                "解析深度语义分析结果失败：{e}（已拒绝编造结论）"
            ));
            *slot.lock().await = Some(Err(err.clone()));
            deep_analysis_results_map().lock().await.remove(&flight_key);
            return Err(err);
        }
    };

    let now = Utc::now();
    let mut result = HistoryAnalysisResult {
        portrait: portrait.to_string(),
        fid,
        fname: if !forum_fname.is_empty() {
            forum_fname
        } else {
            profile.fname.clone()
        },
        profile_hash: raw_hash.clone(),
        layer: HistoryAnalysisLayer::LlmAssisted,
        overall_hint: parse_hint_level(&parsed.overall_hint),
        summary: sanitize_untrusted_text(&parsed.summary, 600),
        dimension_scores: parsed
            .dimension_scores
            .into_iter()
            .take(MAX_DIMENSIONS)
            .map(|d| DimensionScoreItem {
                dimension_id: sanitize_untrusted_text(&d.dimension_id, 48),
                label: sanitize_untrusted_text(&d.label, 48),
                score: if d.score.is_finite() {
                    d.score.clamp(0.0, 1.0)
                } else {
                    0.0
                },
                hit_count: d.hit_count,
                hint_level: parse_hint_level(&d.hint),
                matched_keywords: sanitize_keywords(d.matched_keywords),
            })
            .collect(),
        evidences: verify_deep_evidences(parsed.evidences, &posts),
        exempted_notes: parsed
            .exempted_notes
            .into_iter()
            .take(12)
            .map(|n| sanitize_untrusted_text(&n, 200))
            .collect(),
        matched_slang_notes: resolved_knowledge.matched_slang_notes,
        sampled_posts: posts.len() as u32,
        cached: false,
        analyzed_at: now,
        expires_at: now + Duration::hours(L2_CACHE_TTL_HOURS),
    };

    if result.summary.is_empty() {
        let err = DeepAnalysisError::UpstreamOrParse(
            "模型返回的分析摘要为空，已拒绝写入缓存".to_string(),
        );
        *slot.lock().await = Some(Err(err.clone()));
        deep_analysis_results_map().lock().await.remove(&flight_key);
        return Err(err);
    }

    let mut to_store = result.clone();
    to_store.profile_hash = effective_cache_hash;
    let _ = state.store.upsert_history_analysis_cache(&to_store).await;
    result.profile_hash = raw_hash;
    *slot.lock().await = Some(Ok(result.clone()));
    deep_analysis_results_map().lock().await.remove(&flight_key);
    Ok(result)
}

