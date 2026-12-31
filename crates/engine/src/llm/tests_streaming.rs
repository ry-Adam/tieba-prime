use super::*;
use super::json_extract::{extract_first_json_object, strip_code_fences};
use super::ollama::read_response_text_bounded;
use super::ssrf::{is_explicit_loopback_host, validate_resolved_provider_addrs};
use super::streaming::drain_ollama_ndjson_lines;
use super::tests_protocols::sample_provider;
use super::tests_routing::sample_provider_with_model;
use std::net::SocketAddr;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{DateTime, Utc};
use serde_json::json;
use tieba_prime_domain::ModelProtocol;


#[test]
fn openai_sse_assembles_streamed_tool_calls_and_reasoning_alias() {
    let mut state = OpenAiSseState::default();
    let c1 = parse_openai_sse_data_with_state(
        r#"{"choices":[{"delta":{"reasoning":"先查一下该吧的帖子列表"}}]}"#,
        &mut state,
    )
    .unwrap()
    .unwrap();
    assert_eq!(c1.delta_thinking.as_deref(), Some("先查一下该吧的帖子列表"));
    assert!(c1.tool_calls.is_empty());

    let c2 = parse_openai_sse_data_with_state(
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"list_forum_threads","arguments":""}}]}}]}"#,
        &mut state,
    )
    .unwrap();
    assert!(c2.is_none());

    let c3 = parse_openai_sse_data_with_state(
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"fname\":\"示例讨"}}]}}]}"#,
        &mut state,
    )
    .unwrap();
    assert!(c3.is_none());

    let c4 = parse_openai_sse_data_with_state(
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"论\"}"}}]},"finish_reason":"tool_calls"}]}"#,
        &mut state,
    )
    .unwrap()
    .unwrap();
    assert!(c4.done);
    assert_eq!(c4.tool_calls.len(), 1);
    assert_eq!(c4.tool_calls[0].id, "call_1");
    assert_eq!(c4.tool_calls[0].name, "list_forum_threads");
    assert_eq!(c4.tool_calls[0].arguments["fname"], "示例讨论");

    // [DONE] 后不再重复输出已刷新的 tool_calls
    let done_chunk = parse_openai_sse_data_with_state("[DONE]", &mut state)
        .unwrap()
        .unwrap();
    assert!(done_chunk.done);
    assert!(done_chunk.tool_calls.is_empty());
}

#[test]
fn anthropic_sse_assembles_streamed_tool_use_blocks() {
    let mut state = AnthropicSseUsageState::default();
    assert!(
        parse_anthropic_sse_data_with_state(
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_01","name":"search_forums","input":{}}}"#,
            &mut state,
        )
        .unwrap()
        .is_none()
    );
    assert!(
        parse_anthropic_sse_data_with_state(
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"keyword\":"}}"#,
            &mut state,
        )
        .unwrap()
        .is_none()
    );
    assert!(
        parse_anthropic_sse_data_with_state(
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"示例讨论\"}"}}"#,
            &mut state,
        )
        .unwrap()
        .is_none()
    );
    let stop = parse_anthropic_sse_data_with_state(
        r#"{"type":"content_block_stop","index":1}"#,
        &mut state,
    )
    .unwrap()
    .unwrap();
    assert_eq!(stop.tool_calls.len(), 1);
    assert_eq!(stop.tool_calls[0].id, "toolu_01");
    assert_eq!(stop.tool_calls[0].name, "search_forums");
    assert_eq!(stop.tool_calls[0].arguments["keyword"], "示例讨论");
}

#[test]
fn ollama_ndjson_extracts_streamed_tool_calls() {
    let chunk = parse_ollama_ndjson_line(
        r#"{"message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"list_forums","arguments":{"limit":10}}}]},"done":false}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(chunk.tool_calls.len(), 1);
    assert_eq!(chunk.tool_calls[0].name, "list_forums");
    assert_eq!(chunk.tool_calls[0].arguments["limit"], 10);
}

#[test]
fn opencode_go_request_injects_default_session_header() {
    let provider = sample_provider_with_model(
        ModelProtocol::OpenAiCompat,
        "https://opencode.ai/zen/go/v1",
        "glm-5.3",
    );
    let (_url, headers, _body) =
        build_openai_request(&provider, &[LlmMessage::user("hi")], &[], true);
    assert!(
        headers
            .iter()
            .any(|(k, v)| k == "x-opencode-session" && v == "ses_tieba_prime"),
        "OpenCode Go should include x-opencode-session header: {headers:?}"
    );
}

#[test]
fn multimodal_image_serialization_works_across_openai_anthropic_gemini() {
    let img = LlmImagePart {
        mime_type: "image/jpeg".to_string(),
        data_base64: "AQIDBA==".to_string(),
    };
    let msgs = vec![LlmMessage::user("这张图里写了什么？").with_images(vec![img])];

    // 1. OpenAI 兼容协议：image_url data URL
    let openai = sample_provider_with_model(
        ModelProtocol::OpenAiCompat,
        "https://api.openai.com/v1",
        "gpt-4o",
    );
    let (_, _, openai_body) = build_openai_request(&openai, &msgs, &[], false);
    let openai_parts = openai_body["messages"][0]["content"]
        .as_array()
        .expect("openai multimodal content must be array");
    assert_eq!(openai_parts[0]["type"], "text");
    assert_eq!(openai_parts[1]["type"], "image_url");
    assert_eq!(
        openai_parts[1]["image_url"]["url"],
        "data:image/jpeg;base64,AQIDBA=="
    );

    // 2. Anthropic Messages 协议：base64 image source
    let anthropic = sample_provider_with_model(
        ModelProtocol::Anthropic,
        "https://api.anthropic.com",
        "claude-sonnet-4-5",
    );
    let (_, _, anth_body) = build_anthropic_request(&anthropic, &msgs, &[], false);
    let anth_parts = anth_body["messages"][0]["content"]
        .as_array()
        .expect("anthropic multimodal content must be array");
    assert_eq!(anth_parts[0]["type"], "text");
    assert_eq!(anth_parts[1]["type"], "image");
    assert_eq!(anth_parts[1]["source"]["type"], "base64");
    assert_eq!(anth_parts[1]["source"]["media_type"], "image/jpeg");
    assert_eq!(anth_parts[1]["source"]["data"], "AQIDBA==");

    // 3. Gemini 原生协议：inlineData
    let gemini = sample_provider_with_model(
        ModelProtocol::Gemini,
        "https://generativelanguage.googleapis.com",
        "gemini-2.5-flash",
    );
    let (_, _, gem_body) = build_gemini_request(&gemini, &msgs, &[], false);
    let gem_parts = gem_body["contents"][0]["parts"]
        .as_array()
        .expect("gemini multimodal parts must be array");
    assert_eq!(gem_parts[0]["text"], "这张图里写了什么？");
    assert_eq!(gem_parts[1]["inlineData"]["mimeType"], "image/jpeg");
    assert_eq!(gem_parts[1]["inlineData"]["data"], "AQIDBA==");
}

#[test]
fn tieba_image_url_allowlist_blocks_ssrf_and_allows_tiebapic() {
    assert!(is_allowed_tieba_image_url(
        "https://tiebapic.baidu.com/forum/pic/item/abc123.jpg"
    ));
    assert!(is_allowed_tieba_image_url(
        "https://imgsa.baidu.com/forum/w%3D580/sign=abc/xyz.jpg"
    ));
    // 拦截回环、内网、任意第三方域名
    assert!(!is_allowed_tieba_image_url("http://127.0.0.1/secret.jpg"));
    assert!(!is_allowed_tieba_image_url("http://localhost:8080/a.png"));
    assert!(!is_allowed_tieba_image_url("http://169.254.169.254/latest/meta-data/"));
    assert!(!is_allowed_tieba_image_url("https://evil.example.com/pic.jpg"));
    assert!(!is_allowed_tieba_image_url("file:///etc/passwd"));
}

#[test]
fn parse_data_url_image_validates_mime_and_bytes() {
    // 1x1 合法 PNG
    let mut png_bytes = Vec::new();
    let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .unwrap();
    let data_url = format!("data:image/png;base64,{}", BASE64.encode(&png_bytes));
    let (part, att) = parse_data_url_image(&tieba_prime_domain::AssistantImageInput {
        data_url,
        mime_type: Some("image/png".into()),
        name: Some("sample.png".into()),
    })
    .expect("valid PNG data URL must parse");
    assert_eq!(part.mime_type, "image/png");
    assert_eq!(att.name.as_deref(), Some("sample.png"));

    // 拒绝非图片 MIME
    let bad = parse_data_url_image(&tieba_prime_domain::AssistantImageInput {
        data_url: "data:text/html;base64,PHNjcmlwdD48L3NjcmlwdD4=".into(),
        mime_type: None,
        name: None,
    });
    assert!(bad.is_err());
}

#[test]
fn r4_p0_5_anthropic_merges_parallel_tool_results_into_single_user_message() {
    let p = sample_provider(ModelProtocol::Anthropic, "https://api.anthropic.com");
    let msgs = vec![
        LlmMessage::user("并行查一下"),
        LlmMessage::assistant_with_tools(
            "",
            vec![
                LlmToolCall {
                    id: "tc_1".into(),
                    name: "get_thread_posts".into(),
                    arguments: json!({ "tid": 1 }),
                },
                LlmToolCall {
                    id: "tc_2".into(),
                    name: "get_user_profile".into(),
                    arguments: json!({ "portrait": "p1" }),
                },
                LlmToolCall {
                    id: "tc_3".into(),
                    name: "get_bawu_info".into(),
                    arguments: json!({ "fid": 1 }),
                },
            ],
        ),
        LlmMessage::tool_result("tc_1", "get_thread_posts", r#"{"ok":true,"n":1}"#),
        LlmMessage::tool_result("tc_2", "get_user_profile", r#"{"ok":true,"n":2}"#),
        LlmMessage::tool_result("tc_3", "get_bawu_info", r#"{"ok":true,"n":3}"#),
        LlmMessage::user("附带图片").with_images(vec![LlmImagePart {
            mime_type: "image/png".into(),
            data_base64: "AAAA".into(),
        }]),
    ];

    let (_, _, body) = build_anthropic_request(&p, &msgs, &[], false);
    let arr = body["messages"].as_array().unwrap();
    assert_eq!(arr.len(), 3, "必须严格交替: user / assistant / user");
    assert_eq!(arr[0]["role"], "user");
    assert_eq!(arr[1]["role"], "assistant");
    assert_eq!(arr[2]["role"], "user");

    let blocks = arr[2]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 5, "3 条 tool_result + 1 text + 1 image");
    assert_eq!(blocks[0]["type"], "tool_result");
    assert_eq!(blocks[0]["tool_use_id"], "tc_1");
    assert_eq!(blocks[1]["type"], "tool_result");
    assert_eq!(blocks[1]["tool_use_id"], "tc_2");
    assert_eq!(blocks[2]["type"], "tool_result");
    assert_eq!(blocks[2]["tool_use_id"], "tc_3");
    assert_eq!(blocks[3]["type"], "text");
    assert_eq!(blocks[3]["text"], "附带图片");
    assert_eq!(blocks[4]["type"], "image");

    // 单工具调用同样保持单条 user 消息
    let single = vec![
        LlmMessage::user("查一下"),
        LlmMessage::assistant_with_tools(
            "",
            vec![LlmToolCall {
                id: "tc_single".into(),
                name: "get_bawu_info".into(),
                arguments: json!({ "fid": 1 }),
            }],
        ),
        LlmMessage::tool_result("tc_single", "get_bawu_info", r#"{"ok":true}"#),
    ];
    let (_, _, single_body) = build_anthropic_request(&p, &single, &[], false);
    let s_arr = single_body["messages"].as_array().unwrap();
    assert_eq!(s_arr.len(), 3);
    assert_eq!(s_arr[2]["content"].as_array().unwrap().len(), 1);
}

#[test]
fn r4_p0_5_gemini_merges_parallel_function_responses_into_single_user_message() {
    let p = sample_provider(
        ModelProtocol::Gemini,
        "https://generativelanguage.googleapis.com",
    );
    let msgs = vec![
        LlmMessage::user("并行查一下"),
        LlmMessage::assistant_with_tools(
            "",
            vec![
                LlmToolCall {
                    id: "g_1".into(),
                    name: "get_thread_posts".into(),
                    arguments: json!({ "tid": 1 }),
                },
                LlmToolCall {
                    id: "g_2".into(),
                    name: "get_user_profile".into(),
                    arguments: json!({ "portrait": "p1" }),
                },
                LlmToolCall {
                    id: "g_3".into(),
                    name: "get_bawu_info".into(),
                    arguments: json!({ "fid": 1 }),
                },
            ],
        ),
        LlmMessage::tool_result("g_1", "get_thread_posts", r#"{"ok":true,"n":1}"#),
        LlmMessage::tool_result("g_2", "get_user_profile", r#"{"ok":true,"n":2}"#),
        LlmMessage::tool_result("g_3", "get_bawu_info", r#"{"ok":true,"n":3}"#),
        LlmMessage::user("补充说明"),
    ];

    let (_, _, body) = build_gemini_request(&p, &msgs, &[], false);
    let contents = body["contents"].as_array().unwrap();
    assert_eq!(contents.len(), 3, "必须严格交替: user / model / user");
    assert_eq!(contents[0]["role"], "user");
    assert_eq!(contents[1]["role"], "model");
    assert_eq!(contents[2]["role"], "user");

    let parts = contents[2]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 4, "3 条 functionResponse + 1 text");
    assert_eq!(parts[0]["functionResponse"]["name"], "get_thread_posts");
    assert_eq!(parts[1]["functionResponse"]["name"], "get_user_profile");
    assert_eq!(parts[2]["functionResponse"]["name"], "get_bawu_info");
    assert_eq!(parts[3]["text"], "补充说明");

    // 单工具调用同样正常
    let single = vec![
        LlmMessage::user("查一下"),
        LlmMessage::assistant_with_tools(
            "",
            vec![LlmToolCall {
                id: "g_single".into(),
                name: "get_bawu_info".into(),
                arguments: json!({ "fid": 1 }),
            }],
        ),
        LlmMessage::tool_result("g_single", "get_bawu_info", r#"{"ok":true}"#),
    ];
    let (_, _, single_body) = build_gemini_request(&p, &single, &[], false);
    let s_contents = single_body["contents"].as_array().unwrap();
    assert_eq!(s_contents.len(), 3);
    assert_eq!(s_contents[2]["parts"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn ssrf_provider_url_validation_and_dns_rebinding_guard() {
    assert!(is_explicit_loopback_host("localhost"));
    assert!(is_explicit_loopback_host("LOCALHOST."));
    assert!(is_explicit_loopback_host("127.0.0.1"));
    assert!(is_explicit_loopback_host("[::1]"));
    assert!(!is_explicit_loopback_host("localhost.evil.com"));
    assert!(!is_explicit_loopback_host("192.168.1.10"));

    // 显式回环本地模型（如 Ollama）保持放行且不走域名覆盖
    let (loopback_url, loopback_pin) =
        resolve_and_validate_provider_url("http://127.0.0.1:11434/api/chat")
            .await
            .expect("explicit loopback Ollama URL should remain allowed");
    assert_eq!(loopback_url.host_str(), Some("127.0.0.1"));
    assert!(loopback_pin.is_none());

    // 云元数据、链路本地、未指定与 CGNAT 字面量必须拦截
    for blocked in [
        "http://169.254.169.254/latest/meta-data",
        "http://[fe80::1]/v1",
        "http://[::ffff:169.254.169.254]/v1",
        "http://0.0.0.0:8080/v1",
        "http://[::]/v1",
        "http://100.64.0.1/v1",
    ] {
        assert!(
            resolve_and_validate_provider_url(blocked).await.is_err(),
            "expected blocked provider URL: {blocked}"
        );
        assert!(
            normalize_provider_base_url(ModelProtocol::OpenAiCompat, blocked).is_err(),
            "expected normalize rejection for: {blocked}"
        );
    }

    // DNS 重绑定防御：非显式回环域名解析到任意内网/回环/元数据/链路本地地址均拒绝
    for bad_ip in [
        "169.254.169.254",
        "127.0.0.1",
        "::1",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "fe80::1",
        "100.64.0.1",
        "::ffff:169.254.169.254",
    ] {
        let addr: SocketAddr = format!("{bad_ip}:443")
            .parse()
            .unwrap_or_else(|_| format!("[{bad_ip}]:443").parse().unwrap());
        assert!(
            validate_resolved_provider_addrs("rebind.attacker.example", vec![addr]).is_err(),
            "expected DNS rebinding rejection for {bad_ip}"
        );
    }
    // 混合公网 + 内网记录同样拒绝
    let mixed = vec![
        "93.184.216.34:443".parse::<SocketAddr>().unwrap(),
        "169.254.169.254:443".parse::<SocketAddr>().unwrap(),
    ];
    assert!(validate_resolved_provider_addrs("dual.attacker.example", mixed).is_err());
    assert!(validate_resolved_provider_addrs("empty.example", vec![]).is_err());

    // 合法公网 IP 放行
    let pub_addr = "93.184.216.34:443".parse::<SocketAddr>().unwrap();
    assert_eq!(
        validate_resolved_provider_addrs("api.example.com", vec![pub_addr]).unwrap(),
        vec![pub_addr]
    );

    // localhost 仅允许回环解析结果
    let lo_v4 = "127.0.0.1:11434".parse::<SocketAddr>().unwrap();
    let lo_v6 = "[::1]:11434".parse::<SocketAddr>().unwrap();
    assert_eq!(
        validate_resolved_provider_addrs("localhost", vec![lo_v4, lo_v6]).unwrap(),
        vec![lo_v4, lo_v6]
    );
    assert!(validate_resolved_provider_addrs("localhost", vec![pub_addr]).is_err());
}

#[test]
fn streaming_tool_call_rejects_truncated_or_non_object_json() {
    // OpenAI SSE：截断 JSON 不得静默回退为 {}
    let mut oai_state = OpenAiSseState::default();
    parse_openai_sse_data_with_state(
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"ban_user","arguments":"{\"fid\":1"}}]},"finish_reason":null}]}"#,
        &mut oai_state,
    )
    .unwrap();
    let err = parse_openai_sse_data_with_state("[DONE]", &mut oai_state)
        .expect_err("truncated JSON must fail instead of falling back to {}");
    assert!(err.to_string().contains("ban_user"));

    // OpenAI SSE：非对象 JSON 数组必须报错
    let mut oai_arr = OpenAiSseState::default();
    parse_openai_sse_data_with_state(
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_2","function":{"name":"ban_user","arguments":"[1,2,3]"}}]},"finish_reason":null}]}"#,
        &mut oai_arr,
    )
    .unwrap();
    assert!(parse_openai_sse_data_with_state("[DONE]", &mut oai_arr).is_err());

    // 非流式 OpenAI 响应：截断 JSON 同样报错
    let body = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "tool_calls": [{
                    "id": "call_3",
                    "function": { "name": "delete_thread", "arguments": "{\"tid\":" }
                }]
            }
        }]
    });
    assert!(parse_openai_response(&body).is_err());

    // Anthropic SSE：截断 JSON 同样报错
    let mut ant_state = AnthropicSseUsageState::default();
    parse_anthropic_sse_data_with_state(
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":"ban_user","input":{}}}"#,
        &mut ant_state,
    )
    .unwrap();
    parse_anthropic_sse_data_with_state(
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"fid\":12"}}"#,
        &mut ant_state,
    )
    .unwrap();
    assert!(
        parse_anthropic_sse_data_with_state(
            r#"{"type":"content_block_stop","index":0}"#,
            &mut ant_state
        )
        .is_err()
    );
}

#[test]
fn anthropic_sse_handles_interleaved_multiple_tool_use_blocks() {
    let mut state = AnthropicSseUsageState::default();
    let events = [
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_a","name":"get_thread","input":{}}}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_b","name":"list_bans","input":{}}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"tid\":10"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"fid\":20"}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"01}"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"02}"}}"#,
        r#"{"type":"content_block_stop","index":1}"#,
        r#"{"type":"content_block_stop","index":0}"#,
    ];

    let mut collected = Vec::new();
    for ev in events {
        if let Some(chunk) = parse_anthropic_sse_data_with_state(ev, &mut state).unwrap() {
            collected.extend(chunk.tool_calls);
        }
    }
    assert_eq!(collected.len(), 2);
    assert_eq!(collected[0].id, "toolu_b");
    assert_eq!(collected[0].name, "list_bans");
    assert_eq!(collected[0].arguments, json!({ "fid": 2002 }));
    assert_eq!(collected[1].id, "toolu_a");
    assert_eq!(collected[1].name, "get_thread");
    assert_eq!(collected[1].arguments, json!({ "tid": 1001 }));
}

#[test]
fn ollama_ndjson_preserves_split_utf8_across_tcp_chunks() {
    let line = "{\"message\":{\"content\":\"你好世界，测试跨分片UTF8！\"},\"done\":false}\n";
    let raw = line.as_bytes();
    // 故意在多字节中文字符内部切分（'你' 占 3 字节）
    let zh_pos = raw.windows(3).position(|w| w == "你".as_bytes()).unwrap();
    let part1 = &raw[..zh_pos + 1];
    let part2 = &raw[zh_pos + 1..zh_pos + 4];
    let part3 = &raw[zh_pos + 4..];

    let mut buf = Vec::new();
    buf.extend_from_slice(part1);
    assert!(drain_ollama_ndjson_lines(&mut buf, false).unwrap().is_empty());

    buf.extend_from_slice(part2);
    assert!(drain_ollama_ndjson_lines(&mut buf, false).unwrap().is_empty());

    buf.extend_from_slice(part3);
    let chunks = drain_ollama_ndjson_lines(&mut buf, true).unwrap();
    assert_eq!(chunks.len(), 1);
    assert_eq!(
        chunks[0].delta_content.as_deref(),
        Some("你好世界，测试跨分片UTF8！")
    );
    assert!(!chunks[0].delta_content.as_deref().unwrap().contains('\u{FFFD}'));
}

#[test]
fn token_budget_rolls_over_at_beijing_midnight_utc_plus_8() {
    let tracker = TokenBudgetTracker::new();
    let before_bj_midnight = DateTime::parse_from_rfc3339("2026-06-15T15:59:59Z")
        .unwrap()
        .with_timezone(&Utc);
    let after_bj_midnight = DateTime::parse_from_rfc3339("2026-06-15T16:00:01Z")
        .unwrap()
        .with_timezone(&Utc);
    let across_utc_midnight = DateTime::parse_from_rfc3339("2026-06-16T00:05:00Z")
        .unwrap()
        .with_timezone(&Utc);

    tracker.record_usage(123, before_bj_midnight);
    assert_eq!(
        tracker.export_daily_snapshot_at(before_bj_midnight).date,
        "2026-06-15"
    );
    assert_eq!(tracker.used_today(before_bj_midnight), 123);

    // 北京时间 00:00:01（UTC 16:00:01）切日清零
    assert_eq!(tracker.used_today(after_bj_midnight), 0);
    assert_eq!(
        tracker.export_daily_snapshot_at(after_bj_midnight).date,
        "2026-06-16"
    );

    // UTC 零点（北京时间 08:05）仍处于同一北京时间自然日，不得重置
    tracker.record_usage(456, after_bj_midnight);
    assert_eq!(tracker.used_today(across_utc_midnight), 456);
}

#[test]
fn gemini_sse_tolerates_missing_candidates_and_assigns_unique_call_ids() {
    let mut state = GeminiSseState::default();

    // 仅含 usageMetadata 的收尾帧不应报错
    let usage_only = json!({
        "usageMetadata": {
            "promptTokenCount": 100,
            "candidatesTokenCount": 25,
            "totalTokenCount": 125
        }
    })
    .to_string();
    let u_chunk = parse_gemini_sse_data_with_state(&usage_only, &mut state)
        .expect("usageMetadata-only chunk must succeed")
        .expect("should emit usage chunk");
    assert_eq!(u_chunk.usage.unwrap().total_tokens, 125);
    assert!(u_chunk.delta_content.is_none());

    // 仅含 promptFeedback 的帧不应报错
    let feedback_only = json!({
        "promptFeedback": { "blockReason": "SAFETY" }
    })
    .to_string();
    assert!(
        parse_gemini_sse_data_with_state(&feedback_only, &mut state)
            .expect("promptFeedback-only chunk must succeed")
            .is_none()
    );

    // 空 candidates 数组不应报错
    let empty_cands = json!({ "candidates": [] }).to_string();
    assert!(
        parse_gemini_sse_data_with_state(&empty_cands, &mut state)
            .expect("empty candidates chunk must succeed")
            .is_none()
    );

    // 并行 functionCall + 跨帧 functionCall 均获得唯一递增 gemini_call_{n}
    let first_frame = json!({
        "candidates": [{
            "content": {
                "parts": [
                    { "text": "先查询" },
                    { "functionCall": { "name": "search_posts", "args": { "q": "a" } } },
                    { "functionCall": { "name": "get_user", "args": { "name": "b" } } }
                ]
            }
        }]
    })
    .to_string();
    let c1 = parse_gemini_sse_data_with_state(&first_frame, &mut state)
        .unwrap()
        .unwrap();
    assert_eq!(c1.tool_calls.len(), 2);
    assert_eq!(c1.tool_calls[0].id, "gemini_call_0");
    assert_eq!(c1.tool_calls[1].id, "gemini_call_1");

    let second_frame = json!({
        "candidates": [{
            "content": {
                "parts": [
                    { "functionCall": { "name": "list_rules", "args": {} } }
                ]
            },
            "finishReason": "STOP"
        }]
    })
    .to_string();
    let c2 = parse_gemini_sse_data_with_state(&second_frame, &mut state)
        .unwrap()
        .unwrap();
    assert_eq!(c2.tool_calls.len(), 1);
    assert_eq!(c2.tool_calls[0].id, "gemini_call_2");
    assert!(c2.done);
}

#[test]
fn strip_code_fences_and_extract_json_are_non_greedy_and_string_aware() {
    let multi = "说明如下：\n```text\n普通示例\n```\n结果：\n```json\n{\"suggested_action\":\"review\",\"confidence\":0.7,\"reason\":\"包含 {花括号} 与 \\\"引号\\\"\"}\n```\n补充：```inline```";
    let unfenced = strip_code_fences(multi);
    assert_eq!(
        unfenced,
        "{\"suggested_action\":\"review\",\"confidence\":0.7,\"reason\":\"包含 {花括号} 与 \\\"引号\\\"\"}"
    );

    let with_noise_braces =
        "参考模板 {说明占位符}，最终输出：{\"a\": \"x } { y\", \"b\": 2} 尾部 {忽略}";
    assert_eq!(
        extract_first_json_object(with_noise_braces),
        Some("{\"a\": \"x } { y\", \"b\": 2}")
    );

    let outside_json = "参考：\n```rust\nfn demo() {}\n```\n最终判定：{\"violated\":false,\"category\":\"normal\",\"suggested_action\":\"none\",\"confidence\":0.9,\"reason\":\"正常\"}";
    let verdict = parse_verdict_json(outside_json).expect("应能解析围栏外 JSON");
    assert!(!verdict.violated);
    assert_eq!(verdict.suggested_action, "none");
    assert_eq!(verdict.reason, "正常");
}

#[tokio::test]
async fn read_response_text_bounded_enforces_byte_limit() {
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        // 请求 1：正常小响应
        let (mut s1, _) = listener.accept().await.unwrap();
        let body = r#"{"ok":true}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        s1.write_all(resp.as_bytes()).await.unwrap();

        // 请求 2：Content-Length 超限
        let (mut s2, _) = listener.accept().await.unwrap();
        let big = "x".repeat(256);
        let resp2 = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{big}",
            big.len()
        );
        let _ = s2.write_all(resp2.as_bytes()).await;

        // 请求 3：分块响应（无 Content-Length）流式超限
        let (mut s3, _) = listener.accept().await.unwrap();
        let _ = s3
            .write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            )
            .await;
        let _ = s3
            .write_all(b"40\r\naaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n40\r\nbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\r\n0\r\n\r\n")
            .await;
    });

    let client = reqwest::Client::new();
    let url = format!("http://{addr}/");

    let r1 = client.get(&url).send().await.unwrap();
    let ok_text = read_response_text_bounded(r1, 64, "测试读取")
        .await
        .unwrap();
    assert_eq!(ok_text, r#"{"ok":true}"#);

    let r2 = client.get(&url).send().await.unwrap();
    assert!(read_response_text_bounded(r2, 64, "测试读取").await.is_err());

    let r3 = client.get(&url).send().await.unwrap();
    assert!(read_response_text_bounded(r3, 64, "测试读取").await.is_err());

    server.abort();
}
