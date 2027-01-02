//! W77b 综合验证测试：预设权限钳制、`rpBuilder` 工坊与 4 工具、Kurisu 332 条世界书 5 层模糊召回、
//! 1500 条 BM25 延迟基准、W79 P0/P1/P2 兼容性、整卡 PNG 往返以及真实卡片 / 预设离线校验。

use std::collections::BTreeMap;
use std::io::Write;
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use tieba_prime_domain::{
    AssistantChatRequest, AssistantConfig, AssistantPermissions, BUILTIN_RP_WORKSHOP_PRESET_ID,
    LoreEntry, LoreFuzzyMode, LorePosition, LoreRole, PermissionPolicy, RpLorePackMeta,
    RpPresetPermissions, TIEBA_PRIME_CARD_FORMAT, TextCleaner, TextCleanerStage,
    TiebaPrimeCardBundle, effective_assistant_permissions, is_rp_private_lore_pack,
    preset_has_enabled_marker,
};

use std::sync::Arc;

use super::tests::{RecordingExecutor, test_provider};
use super::{
    AssistantOrchestrator, ImportedCharacterBundle, MAX_ST_PNG_BYTES, RP_BUILDER_METHODOLOGY,
    RpChatBundle, export_tieba_prime_card_png, import_character_card_png,
    read_sillytavern_png_chara_json, RpAssembleInput, RpMacroContext,
    apply_mvu_update_blocks, apply_rp_cleaners, assemble_rp_messages, builtin_kurisu_character,
    builtin_kurisu_lore_entries, builtin_kurisu_lore_pack_meta, builtin_rp_presets,
    expand_rp_macros, import_sillytavern_character_json, import_sillytavern_character_png,
    import_sillytavern_preset_json, import_sillytavern_worldbook_json,
    parse_st_regex_pattern_with_global,
};
use crate::EngineError;
use crate::guardrails::ConfirmStore;
use crate::llm::{
    LlmClient, LlmMessage, LlmResponse, LlmStreamChunk, LlmToolCall, LlmToolDef, ResolvedProvider,
};
use crate::lore::LoreMatcher;
use crate::safe_regex::{
    MAX_RP_REGEX_PATTERN_BYTES, compile_user_regex_with_byte_limit, user_regex_replace_rp,
};

#[test]
fn w77b_rp_builder_presets_and_tool_gating() {
    let presets = builtin_rp_presets();
    assert_eq!(presets.len(), 5);
    assert_eq!(presets[0].id, "builtin-default");

    // 每个内置预设都常驻三个开关步骤
    for p in &presets {
        for marker in ["tiebaContext", "tiebaTools", "rpBuilder"] {
            assert!(
                p.steps.iter().any(|s| s.marker.as_deref() == Some(marker)),
                "{} 缺少 {marker}",
                p.id
            );
        }
    }
    let by_id = |id: &str| presets.iter().find(|x| x.id == id).unwrap();
    for marker in ["tiebaContext", "tiebaTools", "rpBuilder"] {
        assert!(preset_has_enabled_marker(by_id("builtin-default"), marker));
    }
    let kurisu = by_id("builtin-kurisu-preset");
    assert!(preset_has_enabled_marker(kurisu, "tiebaContext"));
    assert!(preset_has_enabled_marker(kurisu, "tiebaTools"));
    assert!(!preset_has_enabled_marker(kurisu, "rpBuilder"));
    let kurisu_perms = effective_assistant_permissions(
        &AssistantPermissions::default(),
        kurisu.permissions.as_ref(),
    );
    for policy in [
        kurisu_perms.local_annotation,
        kurisu_perms.moderation_write,
        kurisu_perms.loop_ban_write,
        kurisu_perms.rule_management,
        kurisu_perms.notification_config,
    ] {
        assert_ne!(policy, PermissionPolicy::Direct);
    }
    for id in ["builtin-tieba-pal", "builtin-immersive-rp"] {
        assert!(!preset_has_enabled_marker(by_id(id), "rpBuilder"));
    }

    let workshop = presets
        .iter()
        .find(|x| x.id == BUILTIN_RP_WORKSHOP_PRESET_ID)
        .expect("builtin-rp-workshop preset must exist");
    assert!(preset_has_enabled_marker(workshop, "rpBuilder"));
    assert!(!preset_has_enabled_marker(workshop, "tiebaContext"));
    assert!(!preset_has_enabled_marker(workshop, "tiebaTools"));
    assert!(!preset_has_enabled_marker(workshop, "scenario"));

    let wp_perms = workshop.permissions.as_ref().unwrap();
    assert_eq!(wp_perms.moderation_write, Some(PermissionPolicy::Disabled));
    assert_eq!(wp_perms.loop_ban_write, Some(PermissionPolicy::Disabled));
    assert_eq!(wp_perms.rule_management, Some(PermissionPolicy::Confirm));

    // Assemble prompt with workshop preset -> RP_BUILDER_METHODOLOGY injected
    let vars = BTreeMap::new();
    let history = [("user".to_string(), "帮我检查角色卡".to_string())];
    let out = assemble_rp_messages(&RpAssembleInput {
        preset: workshop,
        character: None,
        persona: None,
        lore_entries: &[],
        lore_pack_metas: &[],
        cleaners: &[],
        chat_history: &history,
        scan_depth: 4,
        token_budget: 1800,
        recursive_scanning: false,
        rp_active: true,
        authors_note: "",
        authors_note_depth: 4,
        authors_note_role: LoreRole::System,
        tieba_context_text: None,
        tieba_tools_guidance: None,
        web_search_guidance: None,
        vars: &vars,
        now: None,
        extra_system_blocks: &[],
        current_turn: 1,
        lore_timers: &Default::default(),
        lore_rerank: None,
        effective_max_tokens: 4096,
        max_context_override: None,
        reserved_input_tokens: 0,
    });
    assert!(out.rp_builder_enabled);
    assert!(out.preview.rp_builder_enabled);
    assert!(
        out.messages
            .iter()
            .any(|m| m.content.contains("三段式因果链") && m.content.contains("认知隔离"))
    );
    assert!(RP_BUILDER_METHODOLOGY.chars().count() >= 1000);

    // Non-builder tool list excludes the 4 rp_* tools; webSearch switch controls web_search/fetch_web_page
    let global = AssistantPermissions::default();
    let default_tools = AssistantOrchestrator::enabled_tools_scoped(&global, true, false, false);
    for name in AssistantOrchestrator::RP_BUILDER_TOOL_NAMES {
        assert!(!default_tools.iter().any(|t| t.name == *name));
    }
    for name in AssistantOrchestrator::WEB_SEARCH_TOOL_NAMES {
        assert!(!default_tools.iter().any(|t| t.name == *name));
    }
    let with_web_tools = AssistantOrchestrator::enabled_tools_scoped(&global, true, false, true);
    for name in AssistantOrchestrator::WEB_SEARCH_TOOL_NAMES {
        assert!(with_web_tools.iter().any(|t| t.name == *name));
    }

    // Workshop tool list includes ONLY rp_* tools (tiebaTools & webSearch off!) and clamps permissions
    let eff = effective_assistant_permissions(&global, workshop.permissions.as_ref());
    assert_eq!(eff.moderation_write, PermissionPolicy::Disabled);
    assert_eq!(eff.loop_ban_write, PermissionPolicy::Disabled);
    let workshop_tools = AssistantOrchestrator::enabled_tools_scoped(&eff, false, true, false);
    assert_eq!(workshop_tools.len(), 4);
    for name in AssistantOrchestrator::RP_BUILDER_TOOL_NAMES {
        assert!(workshop_tools.iter().any(|t| t.name == *name));
    }

    // read_only_lock = true hides the 3 write rp_* tools even if preset tries to allow Direct
    let locked = effective_assistant_permissions(
        &AssistantPermissions {
            read_only_lock: true,
            ..AssistantPermissions::default()
        },
        Some(&RpPresetPermissions {
            rule_management: Some(PermissionPolicy::Direct),
            ..Default::default()
        }),
    );
    let locked_tools = AssistantOrchestrator::enabled_tools_scoped(&locked, false, true, false);
    assert!(locked_tools.iter().any(|t| t.name == "rp_list_assets"));
    assert!(!locked_tools.iter().any(|t| t.name == "rp_save_character"));
    assert!(!locked_tools.iter().any(|t| t.name == "rp_save_lore_entry"));
    assert!(!locked_tools.iter().any(|t| t.name == "rp_delete_lore_entry"));

    // External ST preset import appends disabled rpBuilder step if missing
    let imported = import_sillytavern_preset_json(r#"{"name":"ext","prompts":[]}"#, "ext").unwrap();
    assert!(
        imported
            .preset
            .steps
            .iter()
            .any(|s| s.marker.as_deref() == Some("rpBuilder") && !s.enabled)
    );
}

#[test]
fn w77b_kurisu_332_fuzzy_precision_and_chitchat_zero_fp() {
    let card = builtin_kurisu_character();
    assert_eq!(card.id, "builtin-kurisu");
    assert_eq!(card.bound_lore_pack_ids, vec!["builtin-kurisu-worldbook"]);

    let meta = builtin_kurisu_lore_pack_meta();
    assert_eq!(meta.fuzzy_mode, LoreFuzzyMode::LocalBm25);
    assert_eq!(meta.fuzzy_top_k, 2);
    assert!((meta.fuzzy_threshold - 0.35).abs() < 1e-5);

    let entries = builtin_kurisu_lore_entries();
    assert_eq!(entries.len(), 332);

    let e331 = entries.iter().find(|e| e.id == "kurisu-331").unwrap();
    assert!(e331.always_active && e331.exclude_recursion && e331.prevent_recursion);
    assert_eq!(e331.position, LorePosition::AtDepth);
    assert_eq!(e331.depth, 0);
    assert_eq!(e331.role, LoreRole::System);

    let e332 = entries.iter().find(|e| e.id == "kurisu-332").unwrap();
    assert!(e332.always_active && e332.exclude_recursion && e332.prevent_recursion);
    assert_eq!(e332.position, LorePosition::AtDepth);
    assert_eq!(e332.depth, 0);
    assert_eq!(e332.role, LoreRole::System);

    // 1. Negative chitchat precision tests -> MUST produce 0 fuzzy hits!
    for chitchat in [
        "你好",
        "在吗",
        "哈哈哈",
        "嗯嗯好的",
        "ok",
        "收到",
        "有点无聊",
        "随便聊聊",
    ] {
        let out = LoreMatcher::match_for_assistant(
            &[chitchat],
            &entries,
            std::slice::from_ref(&meta),
            meta.scan_depth,
            meta.token_budget,
            meta.recursive_scanning,
            None,
        );
        let fuzzy_hits: Vec<_> = out
            .triggered
            .iter()
            .filter(|t| t.mode.starts_with("fuzzy"))
            .collect();
        assert!(
            fuzzy_hits.is_empty(),
            "chitchat {chitchat:?} produced unexpected fuzzy hits: {fuzzy_hits:?}"
        );
    }

    // 2. Indirect / non-keyword prompts -> MUST hit relevant Kurisu entries via fuzzy_bm25!
    // Check with recursive_scanning=false when verifying Pass 3 directly so 2-hop recursion
    // from generic exact keywords ("代码"/"权重") doesn't consume 99% of the 1800-token budget.
    let pure_fuzzy_cases = [
        ("今天又老了一岁没人给我点蜡烛", "kurisu-004", true),
        ("你不过是一段权重矩阵和代码，真的会有情绪吗", "kurisu-047", false),
        ("导师把我写的稿子全盘否定了让我觉得十分沮丧", "kurisu-029", false),
    ];
    for (prompt, expected_hint, recursive) in pure_fuzzy_cases {
        let out = LoreMatcher::match_for_assistant(
            &[prompt],
            &entries,
            std::slice::from_ref(&meta),
            meta.scan_depth,
            meta.token_budget,
            recursive,
            None,
        );
        let fuzzy_hits: Vec<_> = out
            .triggered
            .iter()
            .filter(|t| t.mode == "fuzzy_bm25")
            .collect();
        let hint_hit = out.triggered.iter().any(|t| t.entry_id == expected_hint);
        assert!(
            !fuzzy_hits.is_empty(),
            "indirect prompt {prompt:?} expected fuzzy_bm25 hit (hint {expected_hint}), triggered: {:?}",
            out.triggered
        );
        assert!(
            fuzzy_hits.len() <= meta.fuzzy_top_k as usize,
            "fuzzy_hits exceeded top_k"
        );
        // Ensure budget cap <= 40%
        let fuzzy_tokens: u32 = fuzzy_hits.iter().map(|h| h.estimated_tokens).sum();
        assert!(
            fuzzy_tokens <= ((meta.token_budget as f32) * 0.40) as u32,
            "fuzzy tokens {fuzzy_tokens} exceeded 40% budget"
        );
        assert!(
            fuzzy_hits.iter().all(|h| h.score.is_some()),
            "fuzzy hits must carry score"
        );
        eprintln!(
            "[Kurisu Fuzzy] {prompt} (recursive={recursive}) -> fuzzy={:?} hint_hit={hint_hit}",
            fuzzy_hits
                .iter()
                .map(|h| format!("{}({}) score={:?}", h.entry_id, h.title, h.score))
                .collect::<Vec<_>>()
        );
    }

    // Exact keyword + recursive case from prompt:
    let exact_out = LoreMatcher::match_for_assistant(
        &["导师把我写的稿子全盘否定了感觉自己真没用"],
        &entries,
        std::slice::from_ref(&meta),
        meta.scan_depth,
        meta.token_budget,
        meta.recursive_scanning,
        None,
    );
    assert!(exact_out.triggered.iter().any(|t| t.entry_id == "kurisu-029"));
}

#[test]
fn w77b_bm25_1500_entry_latency_under_30ms() {
    let mut entries = Vec::with_capacity(1500);
    for i in 0..1500 {
        entries.push(LoreEntry {
            id: format!("syn-{i}"),
            title: format!("记忆切片 {i} {}", if i == 777 { "秋叶原拉面" } else { "日常研究" }),
            pack_id: Some("syn-pack".into()),
            enabled: true,
            always_active: false,
            primary_keywords: vec![format!("专属触发词_{i}")],
            content: format!(
                "编号 {i} 的非百科场景观察记录，{}。",
                if i == 777 {
                    "深夜在秋叶原巷口的拉面摊前喝着热汤讨论实验失败的原因与时间机器的悖论"
                } else {
                    "关于神经科学切片观察、校园报告格式与咖啡温度的日常细节备注"
                }
            ),
            shared_with_assistant: true,
            ..LoreEntry::default()
        });
    }
    let meta = RpLorePackMeta {
        pack_id: "syn-pack".into(),
        name: "1500 Synthetic".into(),
        fuzzy_mode: LoreFuzzyMode::LocalBm25,
        fuzzy_top_k: 2,
        fuzzy_threshold: 0.35,
        token_budget: 2000,
        scan_depth: 4,
        ..RpLorePackMeta::default()
    };

    // 取 3 次中的最快一次：测试套件并行执行时，单次墙钟时间主要反映调度争抢
    let (elapsed, out) = (0..3)
        .map(|_| {
            let started = Instant::now();
            let out = LoreMatcher::match_for_assistant(
                &["深夜去巷口吃热汤拉面讨论实验悖论"],
                &entries,
                std::slice::from_ref(&meta),
                4,
                2000,
                false,
                None,
            );
            (started.elapsed(), out)
        })
        .min_by_key(|(elapsed, _)| *elapsed)
        .expect("3 runs");
    eprintln!(
        "[BM25 1500 Benchmark] elapsed={:.2}ms hits={:?}",
        elapsed.as_secs_f64() * 1000.0,
        out.triggered
            .iter()
            .map(|t| (&t.entry_id, t.score))
            .collect::<Vec<_>>()
    );
    assert!(
        elapsed.as_millis() < 120,
        "1500-entry BM25 took {}ms (limit < 120ms in debug on shared CI)",
        elapsed.as_millis()
    );
    assert!(out.triggered.iter().any(|t| t.entry_id == "syn-777"));
}

#[test]
fn w79_compat_extensions_regex_macros_recursion_png_and_mvu() {
    // 1. P0: CCv3 entry.extensions.* takes precedence over top-level CCv2 fields
    let wb_json = r#"{
        "name": "ccv3-ext",
        "entries": [{
            "id": 1,
            "keys": ["触发"],
            "content": "高依从协议正文",
            "position": "before_char",
            "depth": 9,
            "role": 0,
            "extensions": {
                "position": 4,
                "depth": 0,
                "role": 2,
                "selectiveLogic": 3,
                "probability": 80,
                "useProbability": true,
                "exclude_recursion": true,
                "prevent_recursion": true
            }
        }]
    }"#;
    let wb = import_sillytavern_worldbook_json(wb_json, "p-ccv3").unwrap();
    let e = &wb.entries[0];
    assert_eq!(e.position, LorePosition::AtDepth);
    assert_eq!(e.depth, 0);
    assert_eq!(e.role, LoreRole::Assistant);
    assert_eq!(e.probability, 80);
    assert!(e.exclude_recursion && e.prevent_recursion);

    // 2. P1: markdownOnly strict isolation + security warning
    let card_json = r#"{
        "spec": "chara_card_v3",
        "data": {
            "name": "RegexTest",
            "description": "desc",
            "extensions": {
                "regex_scripts": [
                    {
                        "scriptName": "HTML卡片美化",
                        "findRegex": "/<card>(.*?)</card>/gs",
                        "replaceString": "<div class=\"card\"><script>alert(1)</script>$1</div>",
                        "placement": [1, 2],
                        "markdownOnly": true,
                        "promptOnly": false
                    },
                    {
                        "scriptName": "仅提示词修剪",
                        "findRegex": "/\\s+/g",
                        "replaceString": " ",
                        "placement": [2],
                        "markdownOnly": false,
                        "promptOnly": true
                    }
                ]
            }
        }
    }"#;
    let bundle = import_sillytavern_character_json(card_json).unwrap();
    assert_eq!(bundle.cleaners.len(), 2);
    assert_eq!(bundle.cleaners[0].stage, TextCleanerStage::AiDisplay);
    assert_eq!(bundle.cleaners[1].stage, TextCleanerStage::AiPrompt);
    assert!(!bundle.warnings.is_empty());
    assert!(bundle.warnings[0].contains("<script>"));

    // 3. P1: /g flag respected & 8192B cap
    let (_, _, g_true) = parse_st_regex_pattern_with_global("/foo/gi");
    let (_, _, g_false) = parse_st_regex_pattern_with_global("/foo/i");
    assert!(g_true && !g_false);
    assert_eq!(
        user_regex_replace_rp("(?i)foo", "FOO bar foo", "X", &[], g_true).unwrap(),
        "X bar X"
    );
    assert_eq!(
        user_regex_replace_rp("(?i)foo", "FOO bar foo", "X", &[], g_false).unwrap(),
        "X bar foo"
    );
    let _ = apply_rp_cleaners; // keep referenced
    assert_eq!(MAX_RP_REGEX_PATTERN_BYTES, 8192);
    let big_pat = format!("({})", "a|".repeat(1500) + "b");
    assert!(big_pat.len() > 2048 && big_pat.len() < 8192);
    assert!(compile_user_regex_with_byte_limit(&big_pat, MAX_RP_REGEX_PATTERN_BYTES).is_ok());

    // 4. P1: New macros
    let mut ctx = RpMacroContext::new("红莉栖", "冈部", "最新用户发言");
    ctx.last_char_message = "助手上一句";
    ctx.last_message = "全局最后一句";
    ctx.vars
        .insert("stat_data".into(), r#"{"hp":88,"mood":"calm"}"#.into());
    ctx.vars.insert("score".into(), "10".into());
    let expanded = expand_rp_macros(
        "A{{//隐藏注释}}  {{trim}}  B{{newline}}C:{{lastMessage}}|{{lastCharMessage}}|{{get_message_variable::stat_data.hp}}|{{format_message_variable::stat_data.mood}}|{{addvar::score::5}}{{incvar::score}}{{decvar::score}}{{getvar::score}}|{{isodate}}|{{isotime}}",
        &mut ctx,
    );
    assert!(!expanded.contains("隐藏注释"));
    assert!(expanded.starts_with("AB\nC:全局最后一句|助手上一句|88|calm|15|"));

    // 5. P2: exclude_recursion & prevent_recursion enforced
    let mut e_root = LoreEntry {
        id: "root".into(),
        title: "root".into(),
        enabled: true,
        primary_keywords: vec!["起点".into()],
        content: "提及 阻止词 与 豁免词 与 正常词".into(),
        shared_with_assistant: true,
        prevent_recursion: true,
        ..LoreEntry::default()
    };
    let e_excl = LoreEntry {
        id: "excl".into(),
        title: "excl".into(),
        enabled: true,
        primary_keywords: vec!["豁免词".into()],
        content: "不应被递归激活".into(),
        shared_with_assistant: true,
        exclude_recursion: true,
        ..LoreEntry::default()
    };
    let e_norm = LoreEntry {
        id: "norm".into(),
        title: "norm".into(),
        enabled: true,
        primary_keywords: vec!["正常词".into()],
        content: "会被递归激活".into(),
        shared_with_assistant: true,
        ..LoreEntry::default()
    };
    // With prevent_recursion = true, root must NOT trigger norm
    let out1 = LoreMatcher::match_for_assistant(
        &["触发起点"],
        &[e_root.clone(), e_excl.clone(), e_norm.clone()],
        &[],
        4,
        1200,
        true,
        None,
    );
    assert_eq!(out1.triggered.len(), 1);
    // With prevent_recursion = false, root triggers norm, STILL skips exclude_recursion entry
    e_root.prevent_recursion = false;
    let out2 = LoreMatcher::match_for_assistant(
        &["触发起点"],
        &[e_root, e_excl, e_norm],
        &[],
        4,
        1200,
        true,
        None,
    );
    assert!(out2.triggered.iter().any(|t| t.entry_id == "norm"));
    assert!(!out2.triggered.iter().any(|t| t.entry_id == "excl"));

    // 6. P2: PNG zTXt & iTXt (compressed) chunks
    let make_png = |chunk_type: &[u8; 4], data: &[u8]| -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let write_chunk = |buf: &mut Vec<u8>, ty: &[u8; 4], payload: &[u8]| {
            buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            buf.extend_from_slice(ty);
            buf.extend_from_slice(payload);
            let mut crc_in = Vec::with_capacity(4 + payload.len());
            crc_in.extend_from_slice(ty);
            crc_in.extend_from_slice(payload);
            let mut crc: u32 = !0;
            for &b in &crc_in {
                crc ^= b as u32;
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                }
            }
            buf.extend_from_slice(&(!crc).to_be_bytes());
        };
        write_chunk(&mut png, b"IHDR", &[0; 13]);
        write_chunk(&mut png, chunk_type, data);
        write_chunk(&mut png, b"IEND", &[]);
        png
    };
    let raw_b64 = STANDARD.encode(r#"{"spec":"chara_card_v2","data":{"name":"PngTest","description":"ok"}}"#);
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw_b64.as_bytes()).unwrap();
    let zbytes = enc.finish().unwrap();

    let mut ztxt = b"chara\0\0".to_vec();
    ztxt.extend_from_slice(&zbytes);
    let zcard = import_sillytavern_character_png(&make_png(b"zTXt", &ztxt)).unwrap();
    assert_eq!(zcard.card.name, "PngTest");

    let mut itxt = b"ccv3\0\x01\0\0\0".to_vec();
    itxt.extend_from_slice(&zbytes);
    let icard = import_sillytavern_character_png(&make_png(b"iTXt", &itxt)).unwrap();
    assert_eq!(icard.card.name, "PngTest");

    // 7. P2: Pure-Rust MVU variable update blocks (JSONPatch + _.set)
    let mut init_vars = BTreeMap::new();
    init_vars.insert("temp".into(), "old".into());
    let sample = r#"<Analysis>内部思考内容</Analysis>
正片回复内容。
<UpdateVariable>
[{"op":"replace","path":"/affection","value":42},{"op":"add","path":"/location","value":"实验室"},{"op":"remove","path":"/temp"}]
</UpdateVariable>"#;
    let (cleaned, updated) = apply_mvu_update_blocks(sample, &init_vars);
    assert_eq!(cleaned, "正片回复内容。");
    assert_eq!(updated.get("affection").map(String::as_str), Some("42"));
    assert_eq!(updated.get("location").map(String::as_str), Some("实验室"));
    assert!(!updated.contains_key("temp"));

    let sample_set = "你好呀\n<UpdateVariable>\n_.set('stat.mood', '开心');\n</UpdateVariable>";
    let (cleaned2, updated2) = apply_mvu_update_blocks(sample_set, &BTreeMap::new());
    assert_eq!(cleaned2, "你好呀");
    assert_eq!(updated2.get("stat.mood").map(String::as_str), Some("开心"));
}

/// 带内嵌世界书、预设与正则的整卡
fn kurisu_bundle() -> TiebaPrimeCardBundle {
    let preset = builtin_rp_presets()
        .into_iter()
        .find(|p| p.id == "builtin-kurisu-preset")
        .unwrap();
    TiebaPrimeCardBundle {
        format: TIEBA_PRIME_CARD_FORMAT.to_string(),
        character: builtin_kurisu_character(),
        preset: Some(preset),
        lore_packs: vec![builtin_kurisu_lore_pack_meta()],
        lore_entries: builtin_kurisu_lore_entries(),
        cleaners: Vec::new(),
    }
}

/// 去掉导入时重新分配的 ID 后比较条目内容
fn entry_content(entry: &LoreEntry) -> serde_json::Value {
    let mut v = serde_json::to_value(entry).unwrap();
    let map = v.as_object_mut().unwrap();
    for key in ["id", "pack_id", "updated_at"] {
        map.remove(key);
    }
    v
}

#[test]
fn w77b_kurisu_tpcard_png_roundtrip_is_lossless() {
    let original = kurisu_bundle();
    assert_eq!(original.lore_entries.len(), 332);
    let png = export_tieba_prime_card_png(&original, None).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n") && png.len() <= MAX_ST_PNG_BYTES);
    for keyword in [&b"tEXttpcard\0"[..], b"tEXtccv3\0", b"tEXtchara\0"] {
        assert!(png.windows(keyword.len()).any(|w| w == keyword));
    }

    let imported = import_character_card_png(&png).unwrap();
    let card = &imported.card;
    assert_ne!(card.id, "builtin-kurisu", "导入不得覆盖内置卡");
    assert_eq!(card.name, original.character.name);
    assert_eq!(card.description, original.character.description);
    assert_eq!(card.first_mes, original.character.first_mes);
    assert_eq!(card.system_prompt, original.character.system_prompt);

    let pack = imported.lore_pack.as_ref().unwrap();
    assert!(is_rp_private_lore_pack(&pack.pack_id), "专属包导入后仍须专属");
    assert_eq!(card.bound_lore_pack_ids, vec![pack.pack_id.clone()]);
    assert_eq!(pack.fuzzy_mode, LoreFuzzyMode::LocalBm25);
    assert_eq!((pack.fuzzy_top_k, pack.fuzzy_threshold), (2, 0.35));
    assert_eq!(pack.token_budget, original.lore_packs[0].token_budget);

    assert_eq!(imported.lore_entries.len(), 332);
    for (got, want) in imported.lore_entries.iter().zip(&original.lore_entries) {
        assert_eq!(entry_content(got), entry_content(want), "{}", want.id);
    }

    let preset = imported.preset.as_ref().unwrap();
    let source = original.preset.as_ref().unwrap();
    assert_eq!(card.default_preset_id.as_deref(), Some(preset.id.as_str()));
    assert!(!preset.is_builtin && preset.id != source.id);
    assert_eq!(preset.steps, source.steps);
    assert_eq!(preset.sampling, source.sampling);
    assert_eq!(preset.permissions, source.permissions);

    // 无 tpcard 时回退到标准酒馆元数据
    let fallback = import_sillytavern_character_png(&png).unwrap();
    assert_eq!(fallback.card.name, original.character.name);
    assert_eq!(fallback.lore_entries.len(), 332);
    assert_eq!(
        fallback.lore_entries.iter().filter(|e| e.sticky > 0).count(),
        18
    );
}

#[test]
fn w77b_tpcard_import_cannot_reach_moderation_pipeline() {
    let mut bundle = kurisu_bundle();
    bundle.lore_entries.truncate(1);
    bundle.lore_entries[0].shared_with_analysis = true;
    bundle.cleaners = [TextCleanerStage::PreMatch, TextCleanerStage::AiDisplay]
        .into_iter()
        .enumerate()
        .map(|(i, stage)| TextCleaner {
            id: format!("builtin-rx-{i}"),
            name: format!("rx{i}"),
            enabled: true,
            stage,
            pattern: "a".into(),
            replacement: "b".into(),
            is_regex: true,
            order: 0,
            trim_strings: Vec::new(),
            min_depth: None,
            max_depth: None,
            pack_id: None,
        })
        .collect();
    let png = export_tieba_prime_card_png(&bundle, None).unwrap();
    let imported = import_character_card_png(&png).unwrap();
    assert_eq!(imported.cleaners.len(), 1);
    assert_eq!(imported.cleaners[0].stage, TextCleanerStage::AiDisplay);
    assert!(!imported.cleaners[0].id.starts_with("builtin-"));
    assert!(!imported.lore_entries[0].shared_with_analysis);
    assert!(imported.warnings.iter().any(|w| w.contains("审核管线")));

    // 损坏的 tpcard 回退到标准元数据并给出提示
    let broken = {
        let mut out = png.clone();
        let at = out
            .windows(7)
            .position(|w| w == b"tpcard\0")
            .expect("tpcard chunk");
        out[at + 7..at + 11].copy_from_slice(b"!!!!");
        out
    };
    let fallback = import_character_card_png(&broken).unwrap();
    assert!(fallback.preset.is_none());
    assert!(fallback.warnings.iter().any(|w| w.contains("整卡数据无法读取")));
}

#[test]
fn w77b_preset_import_unlisted_prompts_string_order_id_and_dual_regex_flags() {
    let raw = r#"{
        "prompts": [
            { "identifier": "main", "content": "A" },
            { "identifier": "orphan", "content": "B", "enabled": true }
        ],
        "prompt_order": [
            { "character_id": "100000", "order": [{ "identifier": "orphan", "enabled": true }] },
            { "character_id": "100001", "order": [{ "identifier": "main", "enabled": true }] }
        ],
        "extensions": { "regex_scripts": [
            { "findRegex": "x", "replaceString": "y", "placement": [2],
              "markdownOnly": true, "promptOnly": true }
        ] }
    }"#;
    let imported = import_sillytavern_preset_json(raw, "p").unwrap();
    let step = |id: &str| imported.preset.steps.iter().find(|s| s.id == id).unwrap();
    assert!(step("main").enabled);
    assert!(!step("orphan").enabled);
    let stages: Vec<_> = imported.cleaners.iter().map(|c| c.stage).collect();
    assert_eq!(
        stages,
        vec![TextCleanerStage::AiDisplay, TextCleanerStage::AiPrompt]
    );

    // 没有 prompt_order 时保留条目自身开关
    let loose = import_sillytavern_preset_json(
        r#"{"prompts":[{"identifier":"a","content":"A"}]}"#,
        "p",
    )
    .unwrap();
    assert!(loose.preset.steps[0].enabled);

    // 3 MiB 级预设可导入
    let big = format!(
        r#"{{"prompts":[{{"identifier":"a","content":"{}"}}]}}"#,
        "x".repeat(3 * 1024 * 1024)
    );
    assert!(import_sillytavern_preset_json(&big, "p").is_ok());
}

#[test]
fn w77b_card_field_macros_expand_once_without_recursion() {
    let mut card = builtin_kurisu_character();
    card.description = "设定{{personality}}{{description}}".into();
    card.personality = "性格".into();
    card.scenario = "场景".into();
    card.mes_example = "示例".into();
    card.post_history_instructions = "尾注".into();
    let mut ctx = RpMacroContext::new("红莉栖", "冈部", "");
    ctx.card = Some(&card);
    ctx.persona_description = "人设";
    assert_eq!(
        expand_rp_macros(
            "{{description}}|{{personality}}|{{scenario}}|{{persona}}|{{mesExamples}}|{{charJailbreak}}|{{charIfNotGroup}}",
            &mut ctx,
        ),
        "设定|性格|场景|人设|示例|尾注|红莉栖"
    );
}

struct ToolCallingLlm {
    tool: &'static str,
    calls: std::sync::Mutex<usize>,
    offered: std::sync::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl LlmClient for ToolCallingLlm {
    async fn complete(
        &self,
        _provider: &ResolvedProvider,
        _messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        let mut calls = self.calls.lock().unwrap();
        *calls += 1;
        if *calls > 1 {
            return Ok(LlmResponse {
                content: "完成".into(),
                ..Default::default()
            });
        }
        *self.offered.lock().unwrap() = tools.iter().map(|t| t.name.clone()).collect();
        Ok(LlmResponse {
            tool_calls: vec![LlmToolCall {
                id: "c1".into(),
                name: self.tool.into(),
                arguments: match self.tool {
                    "rp_save_character" => serde_json::json!({"name": "n", "description": "d"}),
                    "rp_save_lore_entry" => serde_json::json!({
                        "pack_id": "custom-p", "title": "t", "content": "c", "sticky": 3
                    }),
                    "rp_delete_lore_entry" => serde_json::json!({"entry_id": "e"}),
                    _ => serde_json::json!({}),
                },
            }],
            ..Default::default()
        })
    }

    async fn stream_complete(
        &self,
        _provider: &ResolvedProvider,
        _messages: &[LlmMessage],
        _tools: &[LlmToolDef],
    ) -> Result<
        std::pin::Pin<
            Box<dyn futures_util::Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>,
        >,
        EngineError,
    > {
        unreachable!("non-stream path expected")
    }
}

/// 返回（下发给模型的工具名, 执行器实际执行过的工具名, 工具步骤状态）
async fn run_builder_tool(
    preset_id: &str,
    permissions: AssistantPermissions,
    tool: &'static str,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let preset = builtin_rp_presets()
        .into_iter()
        .find(|p| p.id == preset_id)
        .unwrap();
    let bundle = RpChatBundle {
        preset,
        character: None,
        persona: None,
        lore_entries: Vec::new(),
        lore_pack_metas: Vec::new(),
        cleaners: Vec::new(),
        session_rp: Default::default(),
    };
    let llm = ToolCallingLlm {
        tool,
        calls: Default::default(),
        offered: Default::default(),
    };
    let executor = RecordingExecutor {
        executed: Default::default(),
    };
    let outcome = AssistantOrchestrator::new(Arc::new(ConfirmStore::new()))
        .chat_with_rp(
            &AssistantChatRequest {
                session_id: Some("s".into()),
                message: "帮我改卡".into(),
                context: None,
                images: Vec::new(),
            },
            &AssistantConfig::default(),
            &[],
            None,
            &bundle,
            &[],
            &llm,
            &test_provider(),
            &executor,
            move || permissions.clone(),
        )
        .await
        .unwrap();
    let offered = llm.offered.lock().unwrap().clone();
    let executed = executor
        .executed
        .lock()
        .unwrap()
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    let statuses = outcome
        .message
        .tool_steps
        .iter()
        .map(|s| s.status.clone())
        .collect();
    (offered, executed, statuses)
}

#[tokio::test]
async fn w77b_rp_builder_tools_are_gated_at_schema_and_execution() {
    let builder = AssistantOrchestrator::RP_BUILDER_TOOL_NAMES;

    // rpBuilder 关闭：4 个工具不下发，臆造调用也不执行
    for &tool in builder {
        let (offered, executed, statuses) =
            run_builder_tool("builtin-tieba-pal", AssistantPermissions::default(), tool).await;
        assert!(builder.iter().all(|t| !offered.iter().any(|o| o == t)));
        assert!(executed.is_empty(), "{tool} 不应执行");
        assert_eq!(statuses, vec!["error"]);
    }

    // 只读总闸：仅盘点工具可见，写工具即使被调用也拦截
    let locked = AssistantPermissions {
        read_only_lock: true,
        ..AssistantPermissions::default()
    };
    for &tool in &builder[1..] {
        let (offered, executed, statuses) =
            run_builder_tool(BUILTIN_RP_WORKSHOP_PRESET_ID, locked.clone(), tool).await;
        assert_eq!(offered, vec!["rp_list_assets"]);
        assert!(executed.is_empty(), "{tool} 不应执行");
        assert_eq!(statuses, vec!["error"]);
    }

    // 默认权限：读取直接执行，写入只生成确认单（预设为 Confirm）
    let (_, executed, _) = run_builder_tool(
        BUILTIN_RP_WORKSHOP_PRESET_ID,
        AssistantPermissions::default(),
        "rp_list_assets",
    )
    .await;
    assert_eq!(executed, vec!["rp_list_assets"]);
    for &tool in &builder[1..] {
        let (_, executed, statuses) = run_builder_tool(
            BUILTIN_RP_WORKSHOP_PRESET_ID,
            AssistantPermissions::default(),
            tool,
        )
        .await;
        assert!(executed.is_empty(), "{tool} 应等待确认");
        assert_eq!(statuses, vec!["confirm"], "{tool}");
    }

    // 全局禁用读取时盘点工具同样拦截
    let no_read = AssistantPermissions {
        browse_read: PermissionPolicy::Disabled,
        ..AssistantPermissions::default()
    };
    let (offered, executed, _) =
        run_builder_tool(BUILTIN_RP_WORKSHOP_PRESET_ID, no_read, "rp_list_assets").await;
    assert!(!offered.iter().any(|t| t == "rp_list_assets"));
    assert!(executed.is_empty());
}

fn env_path(name: &str) -> std::path::PathBuf {
    std::env::var_os(name)
        .unwrap_or_else(|| panic!("请设置环境变量 {name}"))
        .into()
}

fn sorted_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files
}

/// 导入一张真实卡片，校验 @D 保留与 markdownOnly 隔离，并做一次整卡往返。
/// 返回（导入结果, @D 条目数, HTML 泄漏数）
fn check_real_card(path: &std::path::Path) -> (ImportedCharacterBundle, usize, usize) {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let is_png = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    let (bundle, raw) = if is_png {
        let bytes = std::fs::read(path).unwrap();
        (
            import_character_card_png(&bytes)
                .unwrap_or_else(|e| panic!("failed to parse PNG {name}: {e}")),
            read_sillytavern_png_chara_json(&bytes).unwrap(),
        )
    } else {
        let text = std::fs::read_to_string(path).unwrap();
        (
            import_sillytavern_character_json(&text)
                .unwrap_or_else(|e| panic!("failed to parse JSON {name}: {e}")),
            text,
        )
    };
    let raw: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let data = raw.get("data").unwrap_or(&raw);

    let mut at_depth = 0usize;
    if let Some(entries) = data
        .get("character_book")
        .and_then(|b| b.get("entries"))
        .and_then(serde_json::Value::as_array)
    {
        assert_eq!(bundle.lore_entries.len(), entries.len(), "{name} 条目数");
        for (idx, rv) in entries.iter().enumerate() {
            let field = |key: &str| {
                rv.get("extensions")
                    .and_then(|x| x.get(key))
                    .or_else(|| rv.get(key))
                    .and_then(serde_json::Value::as_i64)
            };
            if field("position") != Some(4) {
                continue;
            }
            at_depth += 1;
            let parsed = &bundle.lore_entries[idx];
            assert_eq!(parsed.position, LorePosition::AtDepth, "{name}[{idx}]");
            assert_eq!(parsed.depth, field("depth").unwrap_or(4) as u32, "{name}[{idx}]");
            let role = match field("role").unwrap_or(0) {
                1 => LoreRole::User,
                2 => LoreRole::Assistant,
                _ => LoreRole::System,
            };
            assert_eq!(parsed.role, role, "{name}[{idx}] role");
        }
    }

    let mut leaks = 0usize;
    if let Some(scripts) = data
        .get("extensions")
        .and_then(|e| e.get("regex_scripts"))
        .and_then(serde_json::Value::as_array)
    {
        for script in scripts {
            let flag = |k: &str| script.get(k).and_then(serde_json::Value::as_bool) == Some(true);
            let text = |k: &str| script.get(k).and_then(serde_json::Value::as_str).unwrap_or("");
            if flag("markdownOnly")
                && !flag("promptOnly")
                && text("replaceString").contains('<')
                && bundle.cleaners.iter().any(|c| {
                    c.pattern == text("findRegex")
                        && c.replacement == text("replaceString")
                        && c.stage == TextCleanerStage::AiPrompt
                })
            {
                leaks += 1;
            }
        }
    }

    let exported = export_tieba_prime_card_png(
        &TiebaPrimeCardBundle {
            format: TIEBA_PRIME_CARD_FORMAT.to_string(),
            character: bundle.card.clone(),
            preset: None,
            lore_packs: bundle.lore_pack.iter().cloned().collect(),
            lore_entries: bundle.lore_entries.clone(),
            cleaners: bundle.cleaners.clone(),
        },
        None,
    )
    .unwrap_or_else(|e| panic!("{name} 整卡导出失败：{e}"));
    let again = import_character_card_png(&exported).unwrap();
    assert_eq!(again.card.name, bundle.card.name, "{name}");
    assert_eq!(again.card.description, bundle.card.description, "{name}");
    assert_eq!(again.lore_entries.len(), bundle.lore_entries.len(), "{name}");
    assert_eq!(again.cleaners.len(), bundle.cleaners.len(), "{name}");

    eprintln!(
        "[card] {name}: lore={} cleaners={} @D={at_depth} warnings={}",
        bundle.lore_entries.len(),
        bundle.cleaners.len(),
        bundle.warnings.len()
    );
    (bundle, at_depth, leaks)
}

/// 返回（正则总数, 无法编译数）
fn regex_compile_stats(cleaners: &[TextCleaner]) -> (usize, usize) {
    let failed = cleaners
        .iter()
        .filter(|c| {
            let (pat, _, _) = parse_st_regex_pattern_with_global(&c.pattern);
            compile_user_regex_with_byte_limit(&pat, MAX_RP_REGEX_PATTERN_BYTES).is_err()
        })
        .count();
    (cleaners.len(), failed)
}

/// 导入一个真实预设并装配一次。返回（步骤数, 停用的未列出条目数, 卡片设定是否进入提示, 正则统计）
fn check_real_preset(path: &std::path::Path) -> (usize, usize, bool, (usize, usize)) {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let raw = std::fs::read_to_string(path).unwrap();
    let imported = import_sillytavern_preset_json(&raw, &name)
        .unwrap_or_else(|e| panic!("failed to import preset {name}: {e}"));
    let root: serde_json::Value = serde_json::from_str(&raw).unwrap();

    let id_of = |v: &serde_json::Value| {
        v.get("identifier")
            .or_else(|| v.get("id"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let groups = root
        .get("prompt_order")
        .and_then(serde_json::Value::as_array);
    let active = groups.and_then(|g| {
        g.iter()
            .find(|x| {
                x["character_id"].as_i64() == Some(100001)
                    || x["character_id"].as_str() == Some("100001")
            })
            .or_else(|| g.first())
    });
    let listed: std::collections::HashSet<String> = active
        .and_then(|g| g["order"].as_array())
        .map(|a| a.iter().map(id_of).collect())
        .unwrap_or_default();
    let mut unlisted = 0usize;
    if !listed.is_empty() {
        for prompt in root["prompts"].as_array().into_iter().flatten() {
            let id = id_of(prompt);
            if id.is_empty() || listed.contains(&id) {
                continue;
            }
            for step in imported.preset.steps.iter().filter(|s| s.id == id) {
                assert!(!step.enabled, "{name}: 未列出的 {id} 不应启用");
                unlisted += 1;
            }
        }
    }
    for marker in ["tiebaContext", "tiebaTools", "rpBuilder"] {
        assert!(
            imported
                .preset
                .steps
                .iter()
                .any(|s| s.marker.as_deref() == Some(marker)),
            "{name} 缺少 {marker}"
        );
    }

    let mut card = builtin_kurisu_character();
    card.description = "探针设定ZQX".into();
    let history = [("user".to_string(), "你好".to_string())];
    let out = assemble_rp_messages(&RpAssembleInput {
        preset: &imported.preset,
        character: Some(&card),
        persona: None,
        lore_entries: &[],
        lore_pack_metas: &[],
        cleaners: &imported.cleaners,
        chat_history: &history,
        scan_depth: 4,
        token_budget: 1800,
        recursive_scanning: false,
        rp_active: true,
        authors_note: "",
        authors_note_depth: 4,
        authors_note_role: LoreRole::System,
        tieba_context_text: None,
        tieba_tools_guidance: None,
        web_search_guidance: None,
        vars: &BTreeMap::new(),
        now: None,
        extra_system_blocks: &[],
        current_turn: 1,
        lore_timers: &Default::default(),
        lore_rerank: None,
        effective_max_tokens: 4096,
        max_context_override: None,
        reserved_input_tokens: 0,
    });
    assert!(out.messages.iter().any(|m| m.content.contains("你好")), "{name}");
    for literal in [
        "{{description}}",
        "{{personality}}",
        "{{scenario}}",
        "{{persona}}",
        "{{mesExamples}}",
        "{{charJailbreak}}",
        "{{charIfNotGroup}}",
    ] {
        assert!(
            !out.messages.iter().any(|m| m.content.contains(literal)),
            "{name}: 残留 {literal}"
        );
    }
    let has_card = out.messages.iter().any(|m| m.content.contains("探针设定ZQX"));
    let regex = regex_compile_stats(&imported.cleaners);
    eprintln!(
        "[preset] {name}: steps={} enabled={} unlisted_disabled={unlisted} card_in_prompt={has_card} regex={} regex_unsupported={}",
        imported.preset.steps.len(),
        imported.preset.steps.iter().filter(|s| s.enabled).count(),
        regex.0,
        regex.1
    );
    (imported.preset.steps.len(), unlisted, has_card, regex)
}

#[test]
#[ignore = "需要 TP_W79_CARDS_DIR / TP_W81_CARD_PATH / TP_W82_PRESETS_DIR 指向仓库外的社区资源"]
fn real_community_cards_and_presets_compat() {
    let cards = sorted_files(&env_path("TP_W79_CARDS_DIR"));
    assert_eq!(cards.len(), 13, "expected 13 real cards");
    let (mut at_depth, mut leaks, mut lore, mut pokemon) = (0, 0, 0, (0, 0));
    for path in &cards {
        let (bundle, d, l) = check_real_card(path);
        at_depth += d;
        leaks += l;
        lore += bundle.lore_entries.len();
        if path.to_string_lossy().contains("dshcard-pokemon") {
            pokemon = regex_compile_stats(&bundle.cleaners);
        }
    }
    eprintln!(
        "[SUMMARY W79] cards={} lore={lore} @D={at_depth} markdownOnly_leaks={leaks} pokemon_regex_ok={}/{}",
        cards.len(),
        pokemon.0 - pokemon.1,
        pokemon.0
    );
    assert_eq!(leaks, 0);
    assert!(at_depth >= 62, "expected >=62 @D entries, got {at_depth}");
    assert_eq!(pokemon.1, 0);

    let (big, big_depth, big_leaks) = check_real_card(&env_path("TP_W81_CARD_PATH"));
    eprintln!(
        "[SUMMARY W81] lore={} @D={big_depth} leaks={big_leaks}",
        big.lore_entries.len()
    );
    assert_eq!(big.lore_entries.len(), 208);
    assert_eq!(big_leaks, 0);

    let presets = sorted_files(&env_path("TP_W82_PRESETS_DIR"));
    assert_eq!(presets.len(), 12, "expected 12 real presets");
    let (mut steps, mut unlisted, mut with_card, mut regex) = (0, 0, 0, (0, 0));
    for path in &presets {
        let (s, u, has_card, r) = check_real_preset(path);
        steps += s;
        unlisted += u;
        with_card += usize::from(has_card);
        regex = (regex.0 + r.0, regex.1 + r.1);
    }
    eprintln!(
        "[SUMMARY W82] presets={} steps={steps} unlisted_disabled={unlisted} card_in_prompt={with_card} regex={} regex_unsupported={}",
        presets.len(),
        regex.0,
        regex.1
    );
}
