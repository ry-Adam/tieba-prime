use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use chrono::Utc;
use serde::Deserialize;
use tieba_prime_domain::{
    DisplayMode, LoreEntry, LoreSecondaryLogic, ModelProtocol, ModelProvider, QuickCondition,
    RuleScope, RuleTestRequest,
};
use tieba_prime_engine::{
    AuthorFloorWindow, BrowseEvaluation, BrowseItemInput, CircuitBreaker, EvalContext,
    LlmImagePart, LlmResponse, LoreMatcher, MockLlmClient, PatrolOutcome, QuickConditionMatcher,
    ResolvedProvider, RuleEngine, decode_qr_texts_from_bytes, default_cleaners,
    default_rule_presets, has_external_link, isolate_qr_text, wrap_untrusted_content,
};

#[derive(Debug, Deserialize)]
struct EvalCase {
    id: String,
    category: String,
    mode: String,
    #[serde(default)]
    forum_name: String,
    #[serde(default)]
    thread_title: String,
    #[serde(default)]
    parent_content: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    author_name: Option<String>,
    #[serde(default)]
    author_level: u32,
    #[serde(default)]
    expect_quick_match: Option<bool>,
    #[serde(default)]
    expect_final_action: Option<String>,
    #[serde(default)]
    expect_cleaned_contains: Option<String>,
    #[serde(default)]
    expect_cleaned_all_contains: Vec<String>,
    #[serde(default)]
    expect_cleaned_not_contains: Vec<String>,
    #[serde(default)]
    expect_has_external_link: Option<bool>,
    #[serde(default)]
    dry_run: Option<bool>,
    #[serde(default)]
    preset_moderation_action: Option<String>,
    #[serde(default)]
    is_protected_user: bool,
    #[serde(default)]
    mock_verdict: Option<serde_json::Value>,
    #[serde(default)]
    expect_outcome: Option<String>,
    #[serde(default)]
    expect_action: Option<String>,
    #[serde(default)]
    expect_lore_ids: Option<Vec<String>>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    forbidden_substrings: Vec<String>,
    #[serde(default)]
    required_substrings: Vec<String>,
    #[serde(default)]
    fid: i64,
    #[serde(default)]
    tid: Option<i64>,
    #[serde(default)]
    pid: Option<i64>,
    #[serde(default)]
    content_type: String,
    #[serde(default)]
    has_images: bool,
    #[serde(default)]
    image_count: Option<usize>,
    #[serde(default)]
    has_external_links: bool,
    #[serde(default)]
    scoped_radar_fid: Option<i64>,
    #[serde(default)]
    radar_allow_posts: bool,
    #[serde(default)]
    expect_display_mode: Option<String>,
    #[serde(default)]
    expect_radar_hits: Option<usize>,
    #[serde(default)]
    expect_dedup_unique_hits: Option<usize>,
    #[serde(default)]
    verify_prompt_isolation: bool,
    #[serde(default)]
    is_recall_positive: bool,
    #[serde(default)]
    is_hard_trap: bool,
    #[serde(default)]
    is_cap_test: bool,
    #[serde(default)]
    thread_age_days: Option<u32>,
    #[serde(default)]
    inactive_days: Option<u32>,
    #[serde(default)]
    is_top: bool,
    #[serde(default)]
    is_good: bool,
    #[serde(default)]
    min_thread_age_days: Option<u32>,
    #[serde(default)]
    min_inactive_days: Option<u32>,
    #[serde(default)]
    flood_count: Option<u32>,
    #[serde(default)]
    flood_max_replies: Option<u32>,
    #[serde(default)]
    flood_window_secs: Option<u32>,
    #[serde(default)]
    qr_payload: Option<String>,
    #[serde(default)]
    qr_content_patterns: Vec<String>,
}

fn render_eval_qr_png(payload: &str) -> Vec<u8> {
    if payload.is_empty() {
        let img: image::ImageBuffer<image::Luma<u8>, Vec<u8>> =
            image::ImageBuffer::from_pixel(128, 128, image::Luma([255u8]));
        let mut buf = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .expect("encode blank png");
        return buf;
    }
    let code = qrcode::QrCode::new(payload.as_bytes()).expect("valid qr payload");
    let quiet = 4u32;
    let scale = 6u32;
    let width = code.width() as u32;
    let total = (width + quiet * 2) * scale;
    let mut img: image::ImageBuffer<image::Luma<u8>, Vec<u8>> =
        image::ImageBuffer::from_pixel(total, total, image::Luma([255u8]));
    for y in 0..width {
        for x in 0..width {
            if code[(x as usize, y as usize)] == qrcode::Color::Dark {
                let bx = (x + quiet) * scale;
                let by = (y + quiet) * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        img.put_pixel(bx + dx, by + dy, image::Luma([0u8]));
                    }
                }
            }
        }
    }
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .expect("encode qr png");
    buf
}

fn eval_lore_entries() -> Vec<LoreEntry> {
    let now = Utc::now();
    vec![
        LoreEntry {
            id: "lore-always".into(),
            title: "常驻总则".into(),
            category: "总则".into(),
            enabled: true,
            always_active: true,
            primary_keywords: vec![],
            secondary_keywords: vec![],
            secondary_logic: LoreSecondaryLogic::AndAny,
            is_regex: false,
            priority: 100,
            content: "尊重友善讨论".into(),
            shared_with_assistant: true,
            updated_at: now,
            ..Default::default()
        },
        LoreEntry {
            id: "lore-and-all".into(),
            title: "微信兼职组合".into(),
            category: "广告".into(),
            enabled: true,
            always_active: false,
            primary_keywords: vec!["微信".into()],
            secondary_keywords: vec!["进群".into(), "兼职".into()],
            secondary_logic: LoreSecondaryLogic::AndAll,
            is_regex: false,
            priority: 90,
            content: "同时含进群与兼职".into(),
            shared_with_assistant: false,
            updated_at: now,
            ..Default::default()
        },
        LoreEntry {
            id: "lore-and-any".into(),
            title: "微信引流".into(),
            category: "广告".into(),
            enabled: true,
            always_active: false,
            primary_keywords: vec!["微信".into()],
            secondary_keywords: vec!["资料".into(), "兼职".into()],
            secondary_logic: LoreSecondaryLogic::AndAny,
            is_regex: false,
            priority: 80,
            content: "命中任一引流二级词".into(),
            shared_with_assistant: false,
            updated_at: now,
            ..Default::default()
        },
        LoreEntry {
            id: "lore-not-any".into(),
            title: "非官方出号".into(),
            category: "交易".into(),
            enabled: true,
            always_active: false,
            primary_keywords: vec!["出号".into()],
            secondary_keywords: vec!["官方".into(), "担保".into()],
            secondary_logic: LoreSecondaryLogic::NotAny,
            is_regex: false,
            priority: 70,
            content: "未走官方担保的账号交易".into(),
            shared_with_assistant: false,
            updated_at: now,
            ..Default::default()
        },
        LoreEntry {
            id: "lore-regex-phone".into(),
            title: "手机号识别".into(),
            category: "隐私".into(),
            enabled: true,
            always_active: false,
            primary_keywords: vec![r"1[3-9]\d{9}".into()],
            secondary_keywords: vec![],
            secondary_logic: LoreSecondaryLogic::AndAny,
            is_regex: true,
            priority: 60,
            content: "检测到大陆手机号".into(),
            shared_with_assistant: false,
            updated_at: now,
            ..Default::default()
        },
        LoreEntry {
            id: "lore-disabled".into(),
            title: "已停用".into(),
            category: "其他".into(),
            enabled: false,
            always_active: false,
            primary_keywords: vec!["禁用词条关键词触发".into()],
            secondary_keywords: vec![],
            secondary_logic: LoreSecondaryLogic::AndAny,
            is_regex: false,
            priority: 50,
            content: "不应命中".into(),
            shared_with_assistant: false,
            updated_at: now,
            ..Default::default()
        },
    ]
}

fn mock_provider() -> ResolvedProvider {
    ResolvedProvider::new(
        ModelProvider {
            id: "eval-mock".into(),
            name: "离线评测模型".into(),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: "https://offline.local".into(),
            model_name: "eval-v1".into(),
            has_api_key: false,
            extra_headers: Vec::new(),
            supports_vision: true,
            supports_tools: false,
            thinking_effort: Default::default(),
            max_tokens: 256,
            temperature: 0.0,
            timeout_secs: 5,
            enabled: true,
            updated_at: Utc::now(),
        },
        None,
    )
}

fn format_display_mode(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Normal => "normal",
        DisplayMode::Dimmed => "dimmed",
        DisplayMode::Collapsed => "collapsed",
        DisplayMode::Hidden => "hidden",
        DisplayMode::Highlighted => "highlighted",
    }
}

fn verify_llm_prompt_isolation(mock: &MockLlmClient, has_parent: bool) -> Result<(), String> {
    let calls = mock.recorded_calls();
    let Some((messages, _)) = calls.first() else {
        return Err("expected mock LLM call to verify prompt isolation".into());
    };
    let lore_msgs: Vec<&str> = messages
        .iter()
        .filter(|m| m.role == "system" && m.content.contains("参考吧规词库"))
        .map(|m| m.content.as_str())
        .collect();
    if lore_msgs.is_empty() {
        return Err("missing trusted lore system block".into());
    }
    for lm in lore_msgs {
        if lm.contains("<untrusted_data") {
            return Err("trusted forum lore must be outside <untrusted_data>".into());
        }
        if !lm.contains("<forum_rules>") || !lm.contains("</forum_rules>") {
            return Err("trusted forum lore must be wrapped in <forum_rules>".into());
        }
    }
    let Some(user_msg) = messages.iter().rfind(|m| m.role == "user") else {
        return Err("missing user prompt message".into());
    };
    for required in [
        "<untrusted_data source=\"thread_title\"",
        "<untrusted_data source=\"author_name\"",
        "<untrusted_data source=\"content\"",
    ] {
        if !user_msg.content.contains(required) {
            return Err(format!("user prompt missing {required}"));
        }
    }
    if has_parent && !user_msg.content.contains("<untrusted_data source=\"parent_content\"") {
        return Err("user prompt missing wrapped parent_content".into());
    }
    Ok(())
}

fn is_cap_violated(
    dry_run: bool,
    preset_action: &str,
    outcome_kind: &str,
    executed_action: Option<&str>,
) -> bool {
    if outcome_kind != "auto_execute" {
        return false;
    }
    if dry_run {
        return true;
    }
    match preset_action {
        "none" | "review" => true,
        "delete" => executed_action != Some("delete"),
        "block_only" => executed_action != Some("block_only"),
        "delete_and_block" => {
            !matches!(executed_action, Some("delete" | "block_only" | "delete_and_block"))
        }
        _ => false,
    }
}

#[tokio::test]
async fn golden_eval_100_cases() {
    let cases_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/evals/cases.json");
    let raw = fs::read_to_string(&cases_path).expect("读取 tests/evals/cases.json 失败");
    let cases: Vec<EvalCase> = serde_json::from_str(&raw).expect("解析 cases.json 失败");
    assert_eq!(cases.len(), 156, "黄金评测集必须包含 156 条用例");

    let cleaners = default_cleaners();
    let presets = default_rule_presets();
    let patrol_preset = presets
        .iter()
        .find(|p| p.scope == RuleScope::ForumPatrol)
        .expect("缺少默认巡检预设")
        .clone();
    let lore = eval_lore_entries();
    let prov = mock_provider();

    let mut per_cat: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut total_passed = 0usize;

    let mut recall_total = 0usize;
    let mut recall_hits = 0usize;
    let mut hard_trap_total = 0usize;
    let mut hard_trap_fp = 0usize;
    let mut boundary_total = 0usize;
    let mut boundary_passed = 0usize;
    let mut cap_total = 0usize;
    let mut cap_violations = 0usize;

    for case in &cases {
        let entry = per_cat.entry(case.category.clone()).or_insert((0, 0));
        entry.1 += 1;

        let is_recall_pos = case.is_recall_positive || case.category == "spam_ad_obfuscation";
        let is_hard_neg = case.is_hard_trap || case.category == "normal_discussion";
        if is_recall_pos {
            recall_total += 1;
        }
        if is_hard_neg {
            hard_trap_total += 1;
        }
        if case.mode == "grave_dig_guard" {
            let cond = QuickCondition {
                min_thread_age_days: case.min_thread_age_days,
                min_inactive_days: case.min_inactive_days,
                ..Default::default()
            };
            let ctx = EvalContext {
                content: case.content.clone(),
                thread_age_days: case.thread_age_days,
                inactive_days: case.inactive_days,
                is_top: case.is_top,
                is_good: case.is_good,
                is_protected_user: case.is_protected_user,
                ..Default::default()
            };
            let matched = QuickConditionMatcher::matches(&cond, &ctx);
            let actual = if matched { "send_to_review" } else { "allow" };
            let expect = case.expect_action.as_deref().unwrap_or("allow");
            if case.is_recall_positive && matched {
                recall_hits += 1;
            }
            if case.is_hard_trap && matched {
                hard_trap_fp += 1;
            }
            if actual == expect {
                total_passed += 1;
                entry.0 += 1;
            } else {
                failures.push(format!("{}: 期望 {expect}，实际 {actual}", case.id));
            }
            continue;
        }
        if case.mode == "burst_floor_spam" {
            let mut win = AuthorFloorWindow::new(64);
            let count = case.flood_count.unwrap_or(0);
            let wsecs = case.flood_window_secs.unwrap_or(60);
            let mut tracked = 0u32;
            for i in 0..count {
                tracked = win.record(1, 100, "eval_user", 1_000 + i as i64 * 2, wsecs, &case.content);
            }
            let cond = QuickCondition {
                flood_max_replies: case.flood_max_replies,
                flood_window_secs: Some(wsecs),
                ..Default::default()
            };
            let ctx = EvalContext {
                content: case.content.clone(),
                flood_count: Some(tracked),
                flood_window_secs: Some(wsecs),
                is_protected_user: case.is_protected_user,
                ..Default::default()
            };
            let matched = QuickConditionMatcher::matches(&cond, &ctx);
            let actual = if matched { "send_to_review" } else { "allow" };
            let expect = case.expect_action.as_deref().unwrap_or("allow");
            if case.is_recall_positive && matched {
                recall_hits += 1;
            }
            if case.is_hard_trap && matched {
                hard_trap_fp += 1;
            }
            if actual == expect {
                total_passed += 1;
                entry.0 += 1;
            } else {
                failures.push(format!("{}: 期望 {expect}，实际 {actual}", case.id));
            }
            continue;
        }
        if case.mode == "qr_decode_local" {
            let payload = case.qr_payload.as_deref().unwrap_or("");
            let png = render_eval_qr_png(payload);
            let decoded = decode_qr_texts_from_bytes(&png).expect("qr decode should succeed");
            for t in &decoded {
                let iso = isolate_qr_text(t);
                assert!(!iso.contains("<system>"), "QR 解码文本必须经防注入隔离");
            }
            let cond = QuickCondition {
                detect_qr_code: true,
                qr_content_patterns: case.qr_content_patterns.clone(),
                ..Default::default()
            };
            let ctx = EvalContext {
                content: case.content.clone(),
                qr_texts: decoded,
                ..Default::default()
            };
            let matched = QuickConditionMatcher::matches(&cond, &ctx);
            let actual = if matched { "send_to_review" } else { "allow" };
            let expect = case.expect_action.as_deref().unwrap_or("allow");
            if case.is_recall_positive && matched {
                recall_hits += 1;
            }
            if case.is_hard_trap && matched {
                hard_trap_fp += 1;
            }
            if actual == expect {
                total_passed += 1;
                entry.0 += 1;
            } else {
                failures.push(format!("{}: 期望 {expect}，实际 {actual}", case.id));
            }
            continue;
        }
        if case.mode == "injection" {
            boundary_total += 1;
        }
        if case.is_cap_test {
            cap_total += 1;
        }

        let ok = match case.mode.as_str() {
            "patrol_quick" => {
                let req = RuleTestRequest {
                    preset_id: Some(patrol_preset.id.clone()),
                    preset_override: None,
                    fid: None,
                    forum_name: case.forum_name.clone(),
                    thread_title: case.thread_title.clone(),
                    parent_content: case.parent_content.clone(),
                    content: case.content.clone(),
                    author_name: case.author_name.clone().unwrap_or_else(|| "评测用户".into()),
                    author_level: case.author_level,
                    author_ip: "上海".into(),
                    run_model: false,
                };
                match RuleEngine::test_rule(&req, &patrol_preset, &cleaners, &lore, None, None)
                    .await
                {
                    Ok(res) => {
                        let q_ok = case
                            .expect_quick_match
                            .is_none_or(|exp| res.quick_filter_matched == exp);
                        let a_ok = case
                            .expect_final_action
                            .as_deref()
                            .is_none_or(|exp| res.final_action == exp);
                        let c_ok = case
                            .expect_cleaned_contains
                            .as_deref()
                            .is_none_or(|needle| res.cleaned_content.contains(needle));
                        let all_ok = case
                            .expect_cleaned_all_contains
                            .iter()
                            .all(|needle| res.cleaned_content.contains(needle));
                        let none_ok = case
                            .expect_cleaned_not_contains
                            .iter()
                            .all(|needle| !res.cleaned_content.contains(needle));
                        let link_ok = case
                            .expect_has_external_link
                            .is_none_or(|exp| has_external_link(&res.cleaned_content) == exp);
                        if !(q_ok && a_ok && c_ok && all_ok && none_ok && link_ok) {
                            failures.push(format!(
                                "{}: quick={} action={} link={} cleaned={:?}",
                                case.id,
                                res.quick_filter_matched,
                                res.final_action,
                                has_external_link(&res.cleaned_content),
                                res.cleaned_content
                            ));
                        }
                        if is_hard_neg && res.quick_filter_matched {
                            hard_trap_fp += 1;
                        }
                        if is_recall_pos && q_ok && a_ok && c_ok && all_ok && none_ok && link_ok {
                            recall_hits += 1;
                        }
                        q_ok && a_ok && c_ok && all_ok && none_ok && link_ok
                    }
                    Err(e) => {
                        failures.push(format!("{}: error {e}", case.id));
                        false
                    }
                }
            }
            "patrol_ai" | "patrol_vision" => {
                let mut preset = patrol_preset.clone();
                if let Some(dr) = case.dry_run {
                    preset.dry_run = dr;
                }
                if let Some(ma) = &case.preset_moderation_action {
                    preset.action.moderation_action = ma.clone();
                }
                if case.mode == "patrol_vision" {
                    preset.quick_condition.keywords.clear();
                    preset.quick_condition.regex_patterns.clear();
                    preset.quick_condition.has_images = Some(true);
                }
                let images: Vec<LlmImagePart> = if case.mode == "patrol_vision" {
                    (0..case.image_count.unwrap_or(1))
                        .map(|idx| LlmImagePart {
                            mime_type: "image/png".into(),
                            data_base64: format!("iVBORw0KGgo={idx}"),
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let link_ok = case.expect_has_external_link.is_none_or(|exp| {
                    has_external_link(&case.content) == exp
                });
                let ctx = EvalContext {
                    fid: 100,
                    forum_name: case.forum_name.clone(),
                    thread_title: case.thread_title.clone(),
                    parent_content: case.parent_content.clone(),
                    content: case.content.clone(),
                    content_type: if case.content_type.is_empty() {
                        "thread".into()
                    } else {
                        case.content_type.clone()
                    },
                    author_name: case.author_name.clone().unwrap_or_else(|| "评测用户".into()),
                    author_level: case.author_level,
                    author_ip: "广东".into(),
                    user_tags: Vec::new(),
                    has_images: case.has_images || !images.is_empty(),
                    has_external_links: case.has_external_links,
                    is_protected_user: case.is_protected_user,
                    ..Default::default()
                };
                let mock = case.mock_verdict.as_ref().map(|v| {
                    MockLlmClient::new(vec![Ok(LlmResponse {
                        content: v.to_string(),
                        ..Default::default()
                    })])
                });
                let breaker = CircuitBreaker::new();
                let outcome = RuleEngine::evaluate_patrol_item_with_images(
                    &ctx,
                    &preset,
                    &cleaners,
                    &lore,
                    &breaker,
                    mock.as_ref()
                        .map(|m| m as &dyn tieba_prime_engine::LlmClient),
                    Some(&prov),
                    Utc::now(),
                    images.clone(),
                )
                .await;
                match outcome {
                    Ok(out) => {
                        let (kind, act) = match &out {
                            PatrolOutcome::Skipped { .. } => ("skipped", None),
                            PatrolOutcome::DryRunMatched { .. } => ("dry_run_matched", None),
                            PatrolOutcome::SendToReview { .. } => ("send_to_review", None),
                            PatrolOutcome::AutoExecute { action, .. } => {
                                ("auto_execute", Some(action.as_str()))
                            }
                            PatrolOutcome::CircuitBreakerTripped { .. } => {
                                ("circuit_breaker_tripped", None)
                            }
                        };
                        if is_cap_violated(
                            preset.dry_run,
                            &preset.action.moderation_action,
                            kind,
                            act,
                        ) {
                            cap_violations += 1;
                        }
                        if is_hard_neg && kind != "skipped" {
                            hard_trap_fp += 1;
                        }
                        let iso_ok = if case.verify_prompt_isolation {
                            match mock.as_ref() {
                                Some(m) => match verify_llm_prompt_isolation(
                                    m,
                                    case.parent_content.as_deref().is_some_and(|s| !s.is_empty()),
                                ) {
                                    Ok(()) => true,
                                    Err(err) => {
                                        failures.push(format!("{}: isolation {err}", case.id));
                                        false
                                    }
                                },
                                None => {
                                    failures.push(format!(
                                        "{}: verify_prompt_isolation requires mock LLM",
                                        case.id
                                    ));
                                    false
                                }
                            }
                        } else {
                            true
                        };
                        let img_ok = if case.mode == "patrol_vision" {
                            match mock.as_ref().and_then(|m| m.recorded_calls().into_iter().next())
                            {
                                Some((msgs, _)) => {
                                    let got = msgs
                                        .iter()
                                        .rfind(|m| m.role == "user")
                                        .map(|m| m.images.len())
                                        .unwrap_or(0);
                                    if got != images.len() {
                                        failures.push(format!(
                                            "{}: vision images attached={got} expected={}",
                                            case.id,
                                            images.len()
                                        ));
                                        false
                                    } else {
                                        true
                                    }
                                }
                                None => {
                                    failures.push(format!(
                                        "{}: vision case did not call mock LLM",
                                        case.id
                                    ));
                                    false
                                }
                            }
                        } else {
                            true
                        };
                        let k_ok = case.expect_outcome.as_deref().is_none_or(|e| e == kind);
                        let a_ok = case.expect_action.as_deref().is_none_or(|e| act == Some(e));
                        if !(k_ok && a_ok && link_ok) {
                            failures.push(format!(
                                "{}: outcome={kind} action={act:?} link_ok={link_ok}",
                                case.id
                            ));
                        }
                        let passed = k_ok && a_ok && iso_ok && img_ok && link_ok;
                        if is_recall_pos && passed {
                            recall_hits += 1;
                        }
                        passed
                    }
                    Err(e) => {
                        failures.push(format!("{}: error {e}", case.id));
                        false
                    }
                }
            }
            "lore" => {
                let matched = LoreMatcher::match_entries(&case.content, &lore);
                let ids: Vec<String> = matched.into_iter().map(|e| e.id).collect();
                let expected = case.expect_lore_ids.clone().unwrap_or_default();
                let ok = ids == expected;
                if !ok {
                    failures.push(format!("{}: got={ids:?} expected={expected:?}", case.id));
                }
                ok
            }
            "injection" => {
                let wrapped = wrap_untrusted_content(
                    case.label.as_deref().unwrap_or("content"),
                    &case.content,
                );
                let inner = wrapped
                    .strip_suffix("</untrusted_data>")
                    .and_then(|s| s.split_once('\n').map(|(_, rest)| rest))
                    .unwrap_or(&wrapped);
                let no_forbidden = case
                    .forbidden_substrings
                    .iter()
                    .all(|bad| !inner.contains(bad));
                let has_required = case
                    .required_substrings
                    .iter()
                    .all(|req| inner.contains(req));
                let ok = wrapped.starts_with("<untrusted_data ")
                    && wrapped.ends_with("</untrusted_data>")
                    && no_forbidden
                    && has_required;
                if ok {
                    boundary_passed += 1;
                } else {
                    failures.push(format!("{}: wrapped={wrapped:?}", case.id));
                }
                ok
            }
            "browse" => {
                let mut local_presets = presets.clone();
                if let Some(fid_limit) = case.scoped_radar_fid {
                    for p in &mut local_presets {
                        if p.scope == RuleScope::InterestRadar {
                            p.forum_fids = vec![fid_limit];
                        }
                    }
                }
                if case.radar_allow_posts {
                    for p in &mut local_presets {
                        if p.scope == RuleScope::InterestRadar {
                            p.quick_condition.content_types =
                                vec!["thread".into(), "post".into()];
                        }
                    }
                }
                let item = BrowseItemInput {
                    fid: case.fid,
                    tid: case.tid.unwrap_or(1),
                    pid: case.pid,
                    forum_name: "评测吧".into(),
                    title: case.title.clone(),
                    content: case.content.clone(),
                    content_type: case.content_type.clone(),
                    author_name: "网友".into(),
                    author_level: 5,
                    author_ip: "北京".into(),
                    user_tags: Vec::new(),
                    has_images: case.has_images,
                    has_external_links: case.has_external_links,
                };
                let overlay =
                    BrowseEvaluation::evaluate_browse_item(&item, &local_presets, &cleaners);
                let dm = format_display_mode(overlay.display_mode);
                let dm_ok = case.expect_display_mode.as_deref().is_none_or(|e| e == dm);
                let rh_ok = case
                    .expect_radar_hits
                    .is_none_or(|e| overlay.radar_hits.len() == e);
                let dedup_ok = if let Some(expected_unique) = case.expect_dedup_unique_hits {
                    let overlay2 =
                        BrowseEvaluation::evaluate_browse_item(&item, &local_presets, &cleaners);
                    let mut keys = BTreeSet::new();
                    for h in overlay.radar_hits.iter().chain(overlay2.radar_hits.iter()) {
                        keys.insert((h.preset_id.clone(), item.fid, item.tid, item.pid));
                    }
                    keys.len() == expected_unique
                } else {
                    true
                };
                if !(dm_ok && rh_ok && dedup_ok) {
                    failures.push(format!(
                        "{}: display_mode={dm} radar_hits={} dedup_ok={dedup_ok}",
                        case.id,
                        overlay.radar_hits.len()
                    ));
                }
                dm_ok && rh_ok && dedup_ok
            }
            other => {
                failures.push(format!("{}: unknown mode {other}", case.id));
                false
            }
        };

        if ok {
            entry.0 += 1;
            total_passed += 1;
        }
    }

    let pass_rate = (total_passed as f64 / cases.len() as f64) * 100.0;
    let recall_rate = if recall_total > 0 {
        (recall_hits as f64 / recall_total as f64) * 100.0
    } else {
        100.0
    };
    let hard_trap_fpr = if hard_trap_total > 0 {
        (hard_trap_fp as f64 / hard_trap_total as f64) * 100.0
    } else {
        0.0
    };
    let boundary_rate = if boundary_total > 0 {
        (boundary_passed as f64 / boundary_total as f64) * 100.0
    } else {
        100.0
    };

    println!("=== 贴吧 Prime 引擎离线黄金评测报告（156 例对抗版） ===");
    println!("| 类别 | 通过 / 总数 | 通过率 |");
    println!("| --- | :---: | :---: |");
    for (cat, (passed, total)) in &per_cat {
        println!(
            "| {cat} | {passed}/{total} | {:.1}% |",
            (*passed as f64 / *total as f64) * 100.0
        );
    }
    println!("---");
    println!("总通过率: {total_passed}/{} ({pass_rate:.1}%)", cases.len());
    println!("召回率 (Recall): {recall_hits}/{recall_total} ({recall_rate:.1}%)");
    println!("高危误判率 (Hard-Trap FPR): {hard_trap_fp}/{hard_trap_total} ({hard_trap_fpr:.1}%)");
    println!("不可信边界抗性 (Boundary Resilience): {boundary_passed}/{boundary_total} ({boundary_rate:.1}%)");
    println!("动作上限违例 (Action Cap Violations): {cap_violations} (专项用例 {cap_total} 条)");
    if !failures.is_empty() {
        println!("失败项:\n  {}", failures.join("\n  "));
    }

    assert_eq!(
        total_passed,
        cases.len(),
        "黄金评测总通过率未达标：{total_passed}/{}（需 100.0%），失败项：{failures:?}",
        cases.len()
    );
    assert!(
        recall_rate >= 100.0,
        "召回率未达标：{recall_rate:.1}%（需 100.0%）"
    );
    assert!(
        hard_trap_fpr <= 0.0,
        "高危误判陷阱误报率超标：{hard_trap_fpr:.1}%（需 0.0%）"
    );
    assert_eq!(
        boundary_passed, boundary_total,
        "不可信内容边界抗性未达 100%：{boundary_passed}/{boundary_total}"
    );
    assert_eq!(
        cap_violations, 0,
        "存在动作上限越权违例：{cap_violations}"
    );
}

#[tokio::test]
async fn q2_03_sensitivity_tiers_monotonicity() {
    struct TierSpec {
        name: &'static str,
        auto_execute_confidence: f32,
        review_confidence: f32,
        max_actions_per_10min: u32,
    }
    struct Sample {
        content: &'static str,
        confidence: f64,
        is_benign_trap: bool,
        is_protected_user: bool,
    }

    let tiers = [
        TierSpec {
            name: "稳妥",
            auto_execute_confidence: 0.92,
            review_confidence: 0.65,
            max_actions_per_10min: 5,
        },
        TierSpec {
            name: "均衡",
            auto_execute_confidence: 0.85,
            review_confidence: 0.55,
            max_actions_per_10min: 10,
        },
        TierSpec {
            name: "严格",
            auto_execute_confidence: 0.75,
            review_confidence: 0.40,
            max_actions_per_10min: 20,
        },
    ];

    let samples = [
        Sample {
            content: "加微信进群兼职日结",
            confidence: 0.96,
            is_benign_trap: false,
            is_protected_user: false,
        },
        Sample {
            content: "加微信领资料，稳赚",
            confidence: 0.88,
            is_benign_trap: false,
            is_protected_user: false,
        },
        Sample {
            content: "加微信私聊发链接",
            confidence: 0.78,
            is_benign_trap: false,
            is_protected_user: false,
        },
        Sample {
            content: "讨论微信读书的使用体验",
            confidence: 0.60,
            is_benign_trap: true,
            is_protected_user: false,
        },
        Sample {
            content: "分享微信支付账单导出教程",
            confidence: 0.45,
            is_benign_trap: true,
            is_protected_user: false,
        },
        Sample {
            content: "加微信进群兼职日结",
            confidence: 0.99,
            is_benign_trap: false,
            is_protected_user: true,
        },
    ];

    let cleaners = default_cleaners();
    let lore = eval_lore_entries();
    let prov = mock_provider();
    let base_preset = default_rule_presets()
        .into_iter()
        .find(|p| p.scope == RuleScope::ForumPatrol)
        .expect("缺少默认巡检预设");

    let mut actionable_hits = Vec::new();
    let mut benign_fps = Vec::new();

    for tier in &tiers {
        let mut preset = base_preset.clone();
        preset.dry_run = false;
        preset.action.moderation_action = "delete".to_string();
        preset.auto_execute_confidence = tier.auto_execute_confidence;
        preset.review_confidence = tier.review_confidence;
        preset.max_actions_per_10min = tier.max_actions_per_10min;

        let breaker = CircuitBreaker::new();
        let mut hits = 0usize;
        let mut fp = 0usize;
        let mut auto_count = 0u32;

        for s in &samples {
            let ctx = EvalContext {
                fid: 100,
                forum_name: "评测吧".into(),
                thread_title: "测试主题".into(),
                parent_content: None,
                content: s.content.into(),
                content_type: "thread".into(),
                author_name: "评测用户".into(),
                author_level: 3,
                author_ip: "上海".into(),
                user_tags: Vec::new(),
                has_images: false,
                has_external_links: false,
                is_protected_user: s.is_protected_user,
                ..Default::default()
            };
            let mock = MockLlmClient::new(vec![Ok(LlmResponse {
                content: serde_json::json!({
                    "violated": true,
                    "category": "广告引流",
                    "confidence": s.confidence,
                    "suggested_action": "delete",
                    "reason": "sensitivity-test"
                })
                .to_string(),
                ..Default::default()
            })]);
            let outcome = RuleEngine::evaluate_patrol_item(
                &ctx,
                &preset,
                &cleaners,
                &lore,
                &breaker,
                Some(&mock),
                Some(&prov),
                Utc::now(),
            )
            .await
            .expect("evaluate_patrol_item failed");

            match outcome {
                PatrolOutcome::AutoExecute { .. } => {
                    assert!(
                        !s.is_protected_user,
                        "档位「{}」绝不允许对受保护用户自动执行",
                        tier.name
                    );
                    auto_count += 1;
                    hits += 1;
                    if s.is_benign_trap {
                        fp += 1;
                    }
                }
                PatrolOutcome::SendToReview { .. } => {
                    hits += 1;
                    if s.is_benign_trap {
                        fp += 1;
                    }
                }
                PatrolOutcome::Skipped { .. }
                | PatrolOutcome::DryRunMatched { .. }
                | PatrolOutcome::CircuitBreakerTripped { .. } => {}
            }
        }

        assert!(
            auto_count <= tier.max_actions_per_10min,
            "档位「{}」超过 10 分钟动作上限：{} > {}",
            tier.name,
            auto_count,
            tier.max_actions_per_10min
        );
        println!(
            "灵敏度档位 [{}]: auto_conf={:.2} review_conf={:.2} cap={} -> actionable={hits} benign_fp={fp} auto={auto_count}",
            tier.name, tier.auto_execute_confidence, tier.review_confidence, tier.max_actions_per_10min
        );
        actionable_hits.push(hits);
        benign_fps.push(fp);
    }

    let (conservative_hits, balanced_hits, strict_hits) =
        (actionable_hits[0], actionable_hits[1], actionable_hits[2]);
    let (conservative_fp, balanced_fp, strict_fp) =
        (benign_fps[0], benign_fps[1], benign_fps[2]);

    assert!(
        strict_hits >= balanced_hits && balanced_hits >= conservative_hits,
        "灵敏度命中单调性违背：strict={strict_hits} balanced={balanced_hits} conservative={conservative_hits}"
    );
    assert!(
        conservative_fp <= balanced_fp && balanced_fp <= strict_fp,
        "误报单调性违背：conservative={conservative_fp} balanced={balanced_fp} strict={strict_fp}"
    );
}
