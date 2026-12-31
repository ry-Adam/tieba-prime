use super::*;
use super::scoring::compute_diff_status;
use crate::EngineError;
use crate::cleaner::default_cleaners;
use crate::llm::{LlmClient, LlmMessage, LlmResponse, MockLlmClient, ResolvedProvider};
use crate::rules::{DecisionFingerprintCache, default_lore_entries, default_rule_presets};
use chrono::{Duration, Utc};
use tieba_prime_domain::{
    InspectItemRequest, ModelProtocol, ModelProvider, ReplayDiffStatus, ReplayItemInput,
    RulePreset, RuleScope, TemplateAudience,
};

fn test_provider() -> ResolvedProvider {
    ResolvedProvider::new(
        ModelProvider {
            id: "p1".into(),
            name: "测试模型".into(),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: "https://example.com".into(),
            model_name: "demo".into(),
            has_api_key: false,
            extra_headers: Vec::new(),
            supports_vision: false,
            supports_tools: false,
            thinking_effort: Default::default(),
            max_tokens: 256,
            temperature: 0.0,
            timeout_secs: 10,
            enabled: true,
            updated_at: Utc::now(),
        },
        None,
    )
}

#[tokio::test]
async fn inspect_single_content_traces_cleaner_quick_condition_lore_and_cache() {
    let presets = default_rule_presets();
    let patrol = presets
        .iter()
        .find(|p| p.id == "default-patrol-spam")
        .cloned()
        .unwrap();
    let cleaners = default_cleaners();
    let lore = default_lore_entries();
    let cache = DecisionFingerprintCache::new(32, Duration::hours(1));
    let prov = test_provider();
    let mock = MockLlmClient::new(vec![Ok(LlmResponse {
        content: r#"{"violated":true,"category":"引流广告","confidence":0.95,"suggested_action":"review","reason":"疑似引导加站外联系方式"}"#.into(),
        thinking: None,
        thinking_signature: None,
        tool_calls: Vec::new(),
        usage: Default::default(),
        finish_reason: Some("stop".into()),
    })]);

    let req = InspectItemRequest {
        preset_id: Some(patrol.id.clone()),
        preset_override: None,
        fid: 1,
        forum_name: "rust".into(),
        tid: Some(10),
        pid: None,
        thread_title: "分享资料".into(),
        parent_content: None,
        content: "加 薇·信 领资料".into(),
        content_type: Some("thread".into()),
        author_name: "新人".into(),
        author_level: 1,
        author_ip: "广东".into(),
        user_tags: Vec::new(),
        has_images: false,
        run_model: true,
        force_refresh: false,
        is_protected_user: false,
    };
    let now = Utc::now();

    let first = inspect_single_content(
        &req,
        &patrol,
        &cleaners,
        &lore,
        Some(&cache),
        Some(&mock),
        Some(&prov),
        now,
    )
    .await
    .unwrap();
    assert!(first.content_changed);
    assert!(first.cleaned_content.contains("微信"));
    assert!(!first.applied_cleaner_names.is_empty());
    assert!(first.quick_filter_matched);
    assert!(first.matched_lore_titles.iter().any(|t| t.contains("引流")));
    assert!(first.model_called);
    assert!(!first.cache_hit);
    assert_eq!(first.category.as_deref(), Some("引流广告"));
    assert_eq!(first.confidence, Some(0.95));

    // 第二次调用应直接命中缓存，不消耗模型调用
    let second = inspect_single_content(
        &req,
        &patrol,
        &cleaners,
        &lore,
        Some(&cache),
        Some(&mock),
        Some(&prov),
        now,
    )
    .await
    .unwrap();
    assert!(second.cache_hit);
    assert!(!second.model_called);
    assert_eq!(second.category.as_deref(), Some("引流广告"));
    assert_eq!(mock.recorded_calls().len(), 1);
}

#[tokio::test]
async fn replay_forum_batch_computes_before_after_diff_and_caps_at_20() {
    let cleaners = default_cleaners();
    let lore = default_lore_entries();
    let mut baseline = default_rule_presets()
        .into_iter()
        .find(|p| p.id == "default-patrol-spam")
        .unwrap();
    baseline.dry_run = false;
    baseline.use_ai_review = false;
    baseline.action.moderation_action = "review".into();
    baseline.quick_condition.keywords = vec!["加微信".into()];
    baseline.quick_condition.regex_patterns.clear();

    let mut candidate = baseline.clone();
    candidate.id = "cand".into();
    candidate.name = "候选方案".into();
    candidate.action.moderation_action = "delete".into();
    candidate.quick_condition.keywords = vec!["私聊领".into()];

    let mut items = vec![
        ReplayItemInput {
            tid: 1,
            pid: None,
            thread_title: "福利".into(),
            parent_content: None,
            content: "私聊领资料".into(),
            content_type: "thread".into(),
            author_name: "甲".into(),
            author_level: 1,
            author_ip: "上海".into(),
            user_tags: Vec::new(),
            has_images: false,
            is_protected_user: false,
        },
        ReplayItemInput {
            tid: 2,
            pid: None,
            thread_title: "求助".into(),
            parent_content: None,
            content: "加微信联系".into(),
            content_type: "thread".into(),
            author_name: "乙".into(),
            author_level: 2,
            author_ip: "北京".into(),
            user_tags: Vec::new(),
            has_images: false,
            is_protected_user: false,
        },
    ];
    for i in 3..=25 {
        items.push(ReplayItemInput {
            tid: i,
            pid: None,
            thread_title: "日常交流".into(),
            parent_content: None,
            content: "今天天气真不错".into(),
            content_type: "thread".into(),
            author_name: "丙".into(),
            author_level: 5,
            author_ip: "浙江".into(),
            user_tags: Vec::new(),
            has_images: false,
            is_protected_user: false,
        });
    }

    let resp = replay_forum_batch(
        42,
        "测试吧",
        &items,
        &candidate,
        Some(&baseline),
        &cleaners,
        &lore,
        false,
        None,
        None,
        None,
        None,
        Utc::now(),
    )
    .await
    .unwrap();

    assert_eq!(resp.summary.total_items, MAX_REPLAY_ITEMS);
    assert_eq!(resp.summary.auto_count, 1);
    assert_eq!(resp.summary.clean_count, 19);
    assert_eq!(resp.summary.newly_caught, 1);
    assert_eq!(resp.summary.newly_released, 1);
    assert_eq!(resp.summary.unchanged, 18);
    assert_eq!(resp.items[0].diff_status, ReplayDiffStatus::NewlyCaught);
    assert_eq!(resp.items[1].diff_status, ReplayDiffStatus::NewlyReleased);
    assert_eq!(resp.summary.estimated_daily_calls, 0);
}

#[tokio::test]
async fn replay_forum_batch_only_calls_model_for_changed_items() {
    let cleaners = default_cleaners();
    let lore = default_lore_entries();
    let mut baseline = default_rule_presets()
        .into_iter()
        .find(|p| p.id == "default-patrol-spam")
        .unwrap();
    baseline.dry_run = false;
    baseline.use_ai_review = true;
    baseline.quick_condition.keywords = vec!["加微信".into()];
    baseline.quick_condition.regex_patterns.clear();

    let mut candidate = baseline.clone();
    candidate.id = "cand-ai".into();
    candidate.quick_condition.keywords = vec!["加微信".into(), "私聊领".into()];

    let items = vec![
        ReplayItemInput {
            tid: 1,
            pid: None,
            thread_title: "没变化的".into(),
            parent_content: None,
            content: "加微信聊聊".into(),
            content_type: "thread".into(),
            author_name: "甲".into(),
            author_level: 1,
            author_ip: "上海".into(),
            user_tags: Vec::new(),
            has_images: false,
            is_protected_user: false,
        },
        ReplayItemInput {
            tid: 2,
            pid: None,
            thread_title: "新增命中的".into(),
            parent_content: None,
            content: "私聊领内部教程".into(),
            content_type: "thread".into(),
            author_name: "乙".into(),
            author_level: 1,
            author_ip: "广东".into(),
            user_tags: Vec::new(),
            has_images: false,
            is_protected_user: false,
        },
    ];

    let mock = MockLlmClient::new(vec![Ok(LlmResponse {
        content: r#"{"violated":true,"category":"引流","confidence":0.88,"suggested_action":"review","reason":"疑似私聊导流"}"#.into(),
        thinking: None,
        thinking_signature: None,
        tool_calls: Vec::new(),
        usage: Default::default(),
        finish_reason: Some("stop".into()),
    })]);
    let prov = test_provider();
    let cache = DecisionFingerprintCache::new(16, Duration::hours(1));

    let resp = replay_forum_batch(
        1,
        "测试吧",
        &items,
        &candidate,
        Some(&baseline),
        &cleaners,
        &lore,
        true,
        None,
        Some(&cache),
        Some(&mock),
        Some(&prov),
        Utc::now(),
    )
    .await
    .unwrap();

    assert_eq!(mock.recorded_calls().len(), 1);
    assert_eq!(resp.summary.model_calls, 1);
    assert!(!resp.items[0].model_called);
    assert!(resp.items[1].model_called);
    assert_eq!(resp.items[1].diff_status, ReplayDiffStatus::NewlyCaught);
}

#[test]
fn replay_diff_detects_escalation_and_relaxation() {
    assert_eq!(
        compute_diff_status(RuleScope::ForumPatrol, Some("review"), Some("review"), "auto", "delete"),
        ReplayDiffStatus::Escalated
    );
    assert_eq!(
        compute_diff_status(RuleScope::ForumPatrol, Some("auto"), Some("delete_and_block"), "review", "review"),
        ReplayDiffStatus::Relaxed
    );
    assert_eq!(
        compute_diff_status(
            RuleScope::ForumPatrol,
            Some("auto"),
            Some("delete"),
            "auto",
            "delete_and_block"
        ),
        ReplayDiffStatus::Escalated
    );
    assert_eq!(
        compute_diff_status(
            RuleScope::ForumPatrol,
            Some("auto"),
            Some("delete_and_block"),
            "auto",
            "delete"
        ),
        ReplayDiffStatus::Relaxed
    );
}

#[test]
fn builtin_templates_are_safe_zero_jargon_and_reference_valid_cleaners() {
    let templates = builtin_scenario_templates();
    assert_eq!(templates.len(), 6);

    let browser_count = templates
        .iter()
        .filter(|t| t.audience == TemplateAudience::Browser)
        .count();
    let mod_count = templates
        .iter()
        .filter(|t| t.audience == TemplateAudience::Moderator)
        .count();
    assert_eq!(browser_count, 3);
    assert_eq!(mod_count, 3);

    let valid_cleaner_ids: std::collections::HashSet<String> = default_cleaners()
        .into_iter()
        .map(|c| c.id)
        .collect();
    let forbidden = [
        "SillyTavern",
        "TauriTavern",
        "Prompt Manager",
        "Lorebook",
        "World Info",
        "WebContentsView",
        "Confirm Token",
        "C0/C1/C2",
        "Token 桶",
        "Sidecar",
    ];

    for tpl in &templates {
        if tpl.audience == TemplateAudience::Moderator {
            assert_eq!(tpl.preset.scope, RuleScope::ForumPatrol);
            assert!(
                tpl.preset.dry_run,
                "吧务模板 {} 必须默认开启演练模式",
                tpl.id
            );
        } else {
            assert_eq!(tpl.preset.scope, RuleScope::BrowseControl);
            assert_eq!(tpl.preset.action.moderation_action, "none");
        }
        for cid in &tpl.recommended_cleaners {
            assert!(
                valid_cleaner_ids.contains(cid),
                "模板 {} 引用了不存在的清洗规则 {cid}",
                tpl.id
            );
        }
        let combined = format!(
            "{}\n{}\n{}\n{}\n{}",
            tpl.name,
            tpl.tagline,
            tpl.highlights.join("\n"),
            tpl.preset.name,
            tpl.preset.description
        );
        for term in forbidden {
            assert!(
                !combined.contains(term),
                "模板 {} 文案泄漏了内部术语 {term}",
                tpl.id
            );
        }
    }
}

fn verdict_response(action: &str, confidence: f32) -> Result<LlmResponse, EngineError> {
    Ok(LlmResponse {
        content: format!(
            r#"{{"violated":true,"category":"引流","confidence":{confidence},"suggested_action":"{action}","reason":"疑似导流"}}"#
        ),
        thinking: None,
        thinking_signature: None,
        tool_calls: Vec::new(),
        usage: Default::default(),
        finish_reason: Some("stop".into()),
    })
}

fn ad_items(count: i64) -> Vec<ReplayItemInput> {
    (1..=count)
        .map(|tid| ReplayItemInput {
            tid,
            pid: None,
            thread_title: format!("分享 {tid}"),
            parent_content: None,
            content: format!("加微信领资料 第{tid}份"),
            content_type: "thread".into(),
            author_name: "新人".into(),
            author_level: 1,
            author_ip: "上海".into(),
            user_tags: Vec::new(),
            has_images: false,
            is_protected_user: false,
        })
        .collect()
}

fn ai_preset(id: &str) -> RulePreset {
    let mut p = default_rule_presets()
        .into_iter()
        .find(|p| p.id == "default-patrol-spam")
        .unwrap();
    p.id = id.into();
    p.dry_run = false;
    p.use_ai_review = true;
    p.action.moderation_action = "delete".into();
    p.quick_condition.keywords = vec!["加微信".into()];
    p.quick_condition.regex_patterns.clear();
    p
}

/// 记录同时在途的调用数，并让指定正文失败
struct GaugeLlm {
    in_flight: std::sync::atomic::AtomicUsize,
    peak: std::sync::atomic::AtomicUsize,
    calls: std::sync::atomic::AtomicUsize,
    fail_when_contains: Option<&'static str>,
}

impl GaugeLlm {
    fn new(fail_when_contains: Option<&'static str>) -> Self {
        Self {
            in_flight: Default::default(),
            peak: Default::default(),
            calls: Default::default(),
            fail_when_contains,
        }
    }
}

#[async_trait::async_trait]
impl LlmClient for GaugeLlm {
    async fn complete(
        &self,
        _provider: &ResolvedProvider,
        messages: &[LlmMessage],
        _tools: &[crate::llm::LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        use std::sync::atomic::Ordering::SeqCst;
        self.calls.fetch_add(1, SeqCst);
        let current = self.in_flight.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(current, SeqCst);
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        self.in_flight.fetch_sub(1, SeqCst);
        if let Some(marker) = self.fail_when_contains
            && messages.iter().any(|m| m.content.contains(marker))
        {
            return Err(EngineError::Llm("模拟失败".into()));
        }
        verdict_response("delete", 0.95)
    }

    async fn stream_complete(
        &self,
        _provider: &ResolvedProvider,
        _messages: &[LlmMessage],
        _tools: &[crate::llm::LlmToolDef],
    ) -> Result<
        std::pin::Pin<
            Box<
                dyn futures_util::Stream<
                        Item = Result<crate::llm::LlmStreamChunk, EngineError>,
                    > + Send,
            >,
        >,
        EngineError,
    > {
        Err(EngineError::Llm("回放不使用流式调用".into()))
    }
}

#[tokio::test]
async fn replay_marks_changed_prompt_as_unverified_instead_of_unchanged() {
    let baseline = ai_preset("base");
    let mut candidate = ai_preset("cand");
    candidate.steps[0].content = "全新的判定标准：只处理明确售卖的内容".into();
    candidate.auto_execute_confidence = 0.1;
    let items = ad_items(2);
    let resp = replay_forum_batch(
        1, "测试", &items, &candidate, Some(&baseline), &[], &[], false, None, None, None,
        None, Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(resp.summary.unchanged, 0);
    assert_eq!(resp.summary.unverified, 2);
    assert_eq!(resp.summary.prompt_changed_unverified, 2);
    assert_eq!(resp.summary.model_calls, 0);
    for item in &resp.items {
        assert_eq!(item.diff_status, ReplayDiffStatus::Unverified);
        assert!(item.prompt_changed_unverified);
        assert!(item.verification_note.as_deref().unwrap().contains("判定标准已修改"));
    }

    // 判定标准没有改动时，仍可如实报告「没有变化」
    let same = replay_forum_batch(
        1, "测试", &items, &ai_preset("copy"), Some(&baseline), &[], &[], false, None, None,
        None, None, Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(same.summary.unchanged, 2);
    assert_eq!(same.summary.unverified, 0);
}

#[tokio::test]
async fn replay_caps_calls_limits_concurrency_and_keeps_paid_results_on_failure() {
    use std::sync::atomic::Ordering::SeqCst;
    let candidate = ai_preset("cand");
    let items = ad_items(20);
    let prov = test_provider();

    let llm = GaugeLlm::new(Some("第2份"));
    let resp = replay_forum_batch(
        1, "测试", &items, &candidate, None, &[], &[], true, None, None, Some(&llm),
        Some(&prov), Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(llm.calls.load(SeqCst), DEFAULT_REPLAY_MODEL_CALLS);
    assert!(llm.peak.load(SeqCst) <= REPLAY_MODEL_CONCURRENCY);
    assert_eq!(resp.summary.model_calls, DEFAULT_REPLAY_MODEL_CALLS);
    assert_eq!(resp.summary.model_calls_skipped, 12);
    assert_eq!(resp.summary.model_failures, 1);
    // 失败的一条单列，其余已付费结果照常返回
    assert_eq!(resp.items[1].diff_status, ReplayDiffStatus::Unverified);
    assert_eq!(resp.items[1].candidate_action, "review");
    assert_eq!(resp.summary.auto_count, DEFAULT_REPLAY_MODEL_CALLS - 1);
    assert_eq!(resp.items[0].candidate_action, "delete");

    let llm = GaugeLlm::new(None);
    let resp = replay_forum_batch(
        1, "测试", &items, &candidate, None, &[], &[], true, Some(500), None, Some(&llm),
        Some(&prov), Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(llm.calls.load(SeqCst), MAX_REPLAY_MODEL_CALLS);
    assert_eq!(resp.summary.max_model_calls, MAX_REPLAY_MODEL_CALLS);

    // 新旧标准不同：双方都有结论后才给出变化，且旧方案的复核同样计入上限
    let mut changed = ai_preset("changed");
    changed.action.moderation_action = "review".into();
    let llm = GaugeLlm::new(None);
    let resp = replay_forum_batch(
        1, "测试", &items[..5], &changed, Some(&candidate), &[], &[], true, Some(4), None,
        Some(&llm), Some(&prov), Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(llm.calls.load(SeqCst), 4);
    assert_eq!(resp.summary.relaxed, 2);
    assert_eq!(resp.summary.unverified, 3);
    let s = &resp.summary;
    assert_eq!(
        s.newly_caught + s.newly_released + s.escalated + s.relaxed + s.unchanged + s.unverified,
        s.total_items
    );
}

#[tokio::test]
async fn replay_exposes_live_preview_for_dry_run_and_skips_protected_users() {
    let mut baseline = ai_preset("base");
    baseline.use_ai_review = false;
    baseline.dry_run = true;
    let mut candidate = baseline.clone();
    candidate.id = "cand".into();
    candidate.action.moderation_action = "delete_and_block".into();
    let mut items = ad_items(3);
    items[2].is_protected_user = true;
    let resp = replay_forum_batch(
        1, "测试", &items, &candidate, Some(&baseline), &[], &[], false, None, None, None,
        None, Utc::now(),
    )
    .await
    .unwrap();
    assert!(resp.summary.candidate_dry_run);
    assert_eq!(resp.items[0].candidate_action, "dry_run_match");
    assert_eq!(resp.items[0].candidate_bucket, "review");
    assert_eq!(resp.items[0].live_action_preview.as_deref(), Some("delete_and_block"));
    assert_eq!(resp.items[0].live_bucket_preview.as_deref(), Some("auto"));
    assert_eq!(resp.items[0].diff_status, ReplayDiffStatus::Escalated);
    assert_eq!(resp.summary.live_auto_count, 2);
    // 吧务或白名单用户：真实巡检会跳过，回放必须一致
    assert_eq!(resp.items[2].candidate_action, "none");
    assert_eq!(resp.items[2].live_action_preview.as_deref(), Some("none"));
    assert_eq!(resp.items[2].candidate_bucket, "clean");
    assert_eq!(resp.items[2].diff_status, ReplayDiffStatus::Unchanged);
}

#[tokio::test]
async fn force_refresh_writes_new_verdict_back_to_cache() {
    let preset = ai_preset("p");
    let cache = DecisionFingerprintCache::new(8, Duration::hours(1));
    let prov = test_provider();
    let mock = MockLlmClient::new(vec![
        verdict_response("review", 0.6),
        verdict_response("delete", 0.99),
    ]);
    let mut req = InspectItemRequest {
        preset_id: None,
        preset_override: None,
        fid: 1,
        forum_name: "测试".into(),
        tid: None,
        pid: None,
        thread_title: "资料".into(),
        parent_content: None,
        content: "加微信".into(),
        content_type: None,
        author_name: "甲".into(),
        author_level: 1,
        author_ip: String::new(),
        user_tags: Vec::new(),
        has_images: false,
        run_model: true,
        force_refresh: false,
        is_protected_user: false,
    };
    let mut actions = Vec::new();
    for refresh in [false, true, false] {
        req.force_refresh = refresh;
        let res = inspect_single_content(
            &req, &preset, &[], &[], Some(&cache), Some(&mock), Some(&prov), Utc::now(),
        )
        .await
        .unwrap();
        actions.push((res.final_action, res.cache_hit));
    }
    assert_eq!(
        actions,
        vec![
            ("review".to_string(), false),
            ("delete".to_string(), false),
            ("delete".to_string(), true)
        ]
    );
    assert_eq!(mock.recorded_calls().len(), 2);
}
