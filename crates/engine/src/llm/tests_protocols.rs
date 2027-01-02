use super::*;
use super::streaming::scrub_provider_secret;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use chrono::{DateTime, Utc};
use serde_json::json;
use tieba_prime_domain::{ModelProtocol, ModelRoleRouting};

pub(super) fn sample_provider(protocol: ModelProtocol, base_url: &str) -> ResolvedProvider {
    ResolvedProvider::new(
        ModelProvider {
            id: "p1".into(),
            name: "测试模型".into(),
            protocol,
            base_url: base_url.into(),
            model_name: "demo-model".into(),
            has_api_key: true,
            extra_headers: vec![("X-Custom".into(), "1".into())],
            supports_vision: false,
            supports_tools: true,
            thinking_effort: Default::default(),
            max_tokens: 512,
            temperature: 0.2,
            timeout_secs: 30,
            enabled: true,
            updated_at: Utc::now(),
        },
        Some("sk-test".into()),
    )
}

#[test]
fn split_thinking_and_parse_verdict_json() {
    let raw = r#"<think>分析是否存在隐蔽引流</think>
```json
{"violated": true, "category": "广告引流", "confidence": 1.25, "suggested_action": "delete", "reason": "含谐音微信引流"}
```"#;
    let (vis, think) = split_thinking(raw);
    assert!(vis.starts_with("```json"));
    assert_eq!(think.as_deref(), Some("分析是否存在隐蔽引流"));

    let verdict = parse_verdict_json(raw).unwrap();
    assert!(verdict.violated);
    assert_eq!(verdict.confidence, 1.0);
    assert_eq!(verdict.thinking.as_deref(), Some("分析是否存在隐蔽引流"));
    assert_eq!(verdict.suggested_action, "delete");
}

#[test]
fn openai_request_response_and_sse() {
    let p = sample_provider(ModelProtocol::OpenAiCompat, "https://api.example.com/v1");
    let msgs = vec![LlmMessage::system("sys"), LlmMessage::user("hi")];
    let tools = vec![LlmToolDef {
        name: "search_threads".into(),
        description: "搜索帖子".into(),
        parameters: json!({"type": "object"}),
    }];
    let (url, headers, body) = build_openai_request(&p, &msgs, &tools, true);
    assert_eq!(url, "https://api.example.com/v1/chat/completions");
    assert!(headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer sk-test"));
    assert_eq!(body["stream"], true);
    assert_eq!(body["tools"][0]["function"]["name"], "search_threads");

    let resp_json = json!({
        "choices": [{
            "finish_reason": "tool_calls",
            "message": {
                "content": "<think>查一下</think>正在查询",
                "tool_calls": [{
                    "id": "call_1",
                    "function": { "name": "search_threads", "arguments": "{\"q\":\"rust\"}" }
                }]
            }
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15 }
    });
    let resp = parse_openai_response(&resp_json).unwrap();
    assert_eq!(resp.content, "正在查询");
    assert_eq!(resp.thinking.as_deref(), Some("查一下"));
    assert_eq!(resp.tool_calls.len(), 1);
    assert_eq!(resp.tool_calls[0].arguments["q"], "rust");

    assert!(parse_openai_sse_data("[DONE]").unwrap().unwrap().done);
    let chunk = parse_openai_sse_data(
        r#"{"choices":[{"delta":{"content":"你好","reasoning_content":"想"}}]}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(chunk.delta_content.as_deref(), Some("你好"));
    assert_eq!(chunk.delta_thinking.as_deref(), Some("想"));
}

#[test]
fn anthropic_request_response_and_sse() {
    let p = sample_provider(ModelProtocol::Anthropic, "https://api.anthropic.com");
    let msgs = vec![
        LlmMessage::system("系统提示"),
        LlmMessage::user("你好"),
        LlmMessage::tool_result("t1", "search_threads", "{\"ok\":true}"),
    ];
    let (url, headers, body) = build_anthropic_request(&p, &msgs, &[], false);
    assert_eq!(url, "https://api.anthropic.com/v1/messages");
    assert!(headers.iter().any(|(k, v)| k == "x-api-key" && v == "sk-test"));
    assert!(headers.iter().any(|(k, v)| k == "anthropic-version" && v == "2023-06-01"));
    assert_eq!(body["system"][0]["type"], "text");
    assert_eq!(body["system"][0]["text"], "系统提示");
    assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][0]["content"][0]["type"], "text");
    assert_eq!(body["messages"][0]["content"][0]["text"], "你好");
    assert_eq!(body["messages"][0]["content"][1]["type"], "tool_result");

    let resp_json = json!({
        "content": [
            { "type": "thinking", "thinking": "先推理" },
            { "type": "text", "text": "完成" },
            { "type": "tool_use", "id": "tu_1", "name": "block_user", "input": {"day": 3} }
        ],
        "stop_reason": "tool_use",
        "usage": { "input_tokens": 20, "output_tokens": 8 }
    });
    let resp = parse_anthropic_response(&resp_json).unwrap();
    assert_eq!(resp.content, "完成");
    assert_eq!(resp.thinking.as_deref(), Some("先推理"));
    assert_eq!(resp.tool_calls[0].id, "tu_1");
    assert_eq!(resp.usage.total_tokens, 28);

    let delta = parse_anthropic_sse_data(
        r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"增量"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(delta.delta_content.as_deref(), Some("增量"));
    assert!(
        parse_anthropic_sse_data(r#"{"type":"message_stop"}"#)
            .unwrap()
            .unwrap()
            .done
    );
}

#[test]
fn gemini_request_response_and_sse() {
    let p = sample_provider(ModelProtocol::Gemini, "https://generativelanguage.googleapis.com");
    let msgs = vec![LlmMessage::system("sys"), LlmMessage::user("hi")];
    let tools = vec![LlmToolDef {
        name: "get_user_profile".into(),
        description: "查询用户".into(),
        parameters: json!({"type": "object"}),
    }];
    let (url, headers, body) = build_gemini_request(&p, &msgs, &tools, true);
    assert_eq!(
        url,
        "https://generativelanguage.googleapis.com/v1beta/models/demo-model:streamGenerateContent?alt=sse"
    );
    assert!(headers.iter().any(|(k, v)| k == "x-goog-api-key" && v == "sk-test"));
    assert_eq!(body["systemInstruction"]["parts"][0]["text"], "sys");
    assert_eq!(
        body["tools"][0]["functionDeclarations"][0]["name"],
        "get_user_profile"
    );

    let resp_json = json!({
        "candidates": [{
            "finishReason": "STOP",
            "content": {
                "parts": [
                    { "text": "结果" },
                    { "functionCall": { "name": "get_user_profile", "args": {"uid": 1} } }
                ]
            }
        }],
        "usageMetadata": { "promptTokenCount": 5, "candidatesTokenCount": 7, "totalTokenCount": 12 }
    });
    let resp = parse_gemini_response(&resp_json).unwrap();
    assert_eq!(resp.content, "结果");
    assert_eq!(resp.tool_calls[0].name, "get_user_profile");
    assert_eq!(resp.usage.total_tokens, 12);
}

#[test]
fn ollama_request_response_and_ndjson() {
    let p = sample_provider(ModelProtocol::Ollama, "http://127.0.0.1:11434");
    let (url, _, body) = build_ollama_request(&p, &[LlmMessage::user("ping")], &[], true);
    assert_eq!(url, "http://127.0.0.1:11434/api/chat");
    assert_eq!(body["stream"], true);

    let resp_json = json!({
        "message": { "content": "<think>本地思考</think>pong", "role": "assistant" },
        "prompt_eval_count": 3,
        "eval_count": 4,
        "done_reason": "stop"
    });
    let resp = parse_ollama_response(&resp_json).unwrap();
    assert_eq!(resp.content, "pong");
    assert_eq!(resp.thinking.as_deref(), Some("本地思考"));
    assert_eq!(resp.usage.total_tokens, 7);

    let chunk = parse_ollama_ndjson_line(
        r#"{"message":{"content":"片段"},"done":true,"prompt_eval_count":2,"eval_count":3}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(chunk.delta_content.as_deref(), Some("片段"));
    assert!(chunk.done);
    assert_eq!(chunk.usage.unwrap().total_tokens, 5);
}

#[tokio::test]
async fn routed_client_fallback_and_budget() {
    let mut p1 = sample_provider(ModelProtocol::OpenAiCompat, "https://a.example");
    p1.provider.id = "fast".into();
    let mut p2 = sample_provider(ModelProtocol::OpenAiCompat, "https://b.example");
    p2.provider.id = "fb".into();

    let mut providers = HashMap::new();
    providers.insert("fast".into(), p1);
    providers.insert("fb".into(), p2);

    let mock = Arc::new(MockLlmClient::new(vec![
        Err(EngineError::Llm("primary down".into())),
        Ok(LlmResponse {
            content: "fallback ok".into(),
            usage: LlmUsage {
                prompt_tokens: 4,
                completion_tokens: 6,
                total_tokens: 10,
                ..Default::default()
            },
            ..Default::default()
        }),
    ]));
    let budget = Arc::new(TokenBudgetTracker::new());
    let routed = RoutedLlmClient::new(
        mock,
        providers,
        ModelRoleRouting {
            assistant_provider_id: None,
            fast_filter_provider_id: Some("fast".into()),
            deep_review_provider_id: None,
            vision_provider_id: None,
            fallback_provider_id: Some("fb".into()),
            daily_token_budget: Some(10),
        },
        budget.clone(),
    );

    let res = routed
        .complete_for_role("fast", &[LlmMessage::user("test")], &[])
        .await
        .unwrap();
    assert_eq!(res.content, "fallback ok");
    assert!(matches!(
        routed
            .complete_for_role("fast", &[LlmMessage::user("again")], &[])
            .await,
        Err(EngineError::BudgetExceeded { used: 10, limit: 10 })
    ));
}

#[test]
fn cr30_parse_verdict_json_normalizes_unknown_actions_and_non_finite_confidence() {
    let v = parse_verdict_json(
        r#"{"violated":true,"confidence":0.99,"category":"spam","reason":"测试","suggested_action":"do_not_delete","block_days":0}"#,
    )
    .unwrap();
    assert_eq!(v.suggested_action, "review");

    let v2 = parse_verdict_json(
        r#"{"violated":true,"confidence":0.9,"category":"spam","reason":"测试","suggested_action":"ban_forever","block_days":99}"#,
    )
    .unwrap();
    assert_eq!(v2.suggested_action, "review");
}

#[test]
fn cr49_budget_tracker_atomic_reservation_prevents_concurrent_overrun() {
    let tracker = TokenBudgetTracker::new();
    let now = Utc::now();
    let r1 = tracker.try_reserve(60, Some(100), now).unwrap();
    assert_eq!(tracker.reserved_today(now), 60);
    // 并发第二个预占 60 将超过上限 100，应立即拒绝
    assert!(matches!(
        tracker.try_reserve(60, Some(100), now),
        Err(EngineError::BudgetExceeded { used: 60, limit: 100 })
    ));
    tracker.settle_reservation(r1, 55, now);
    assert_eq!(tracker.used_today(now), 55);
    assert_eq!(tracker.reserved_today(now), 0);

    let r2 = tracker.try_reserve(40, Some(100), now).unwrap();
    tracker.release_reservation(r2, now);
    assert_eq!(tracker.reserved_today(now), 0);
    assert_eq!(tracker.used_today(now), 55);
}

#[test]
fn cr52_resolved_provider_debug_and_scrub_hide_secret_key() {
    let prov = ResolvedProvider {
        provider: ModelProvider {
            id: "p1".into(),
            name: "test".into(),
            protocol: ModelProtocol::Gemini,
            base_url: "https://example.invalid".into(),
            model_name: "gemini-test".into(),
            supports_vision: false,
            supports_tools: false,
            thinking_effort: Default::default(),
            max_tokens: 1024,
            temperature: 0.0,
            has_api_key: true,
            extra_headers: vec![("X-Secret-Header".into(), "header-secret-12345".into())],
            timeout_secs: 5,
            enabled: true,
            updated_at: Utc::now(),
        },
        secret_key: Some("AIzaSy-super-secret-value".into()),
        sampling_overrides: None,
    };
    let dbg = format!("{prov:?}");
    assert!(!dbg.contains("AIzaSy-super-secret-value"));
    let scrubbed = scrub_provider_secret(
        "bad key AIzaSy-super-secret-value and header-secret-12345",
        &prov,
    );
    assert!(!scrubbed.contains("AIzaSy-super-secret-value"));
    assert!(!scrubbed.contains("header-secret-12345"));
}

#[test]
fn retry_after_parsing_and_caps() {
    let now = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    assert_eq!(parse_retry_after("5", now), Some(Duration::from_secs(5)));
    assert_eq!(parse_retry_after("120", now), Some(Duration::from_secs(30)));
    assert_eq!(
        parse_retry_after("Thu, 01 Jan 2026 00:00:08 GMT", now),
        Some(Duration::from_secs(8))
    );
    assert_eq!(
        parse_retry_after("Thu, 01 Jan 2026 00:05:00 GMT", now),
        Some(Duration::from_secs(30))
    );
    assert_eq!(parse_retry_after("   ", now), None);
    assert_eq!(parse_retry_after("not-a-date", now), None);
}

#[tokio::test]
async fn complete_retries_on_429_with_retry_after_and_json_mode_400_fallback() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let saw_no_response_format = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saw_flag = saw_no_response_format.clone();

    let srv = tokio::spawn(async move {
        for i in 0..4 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 8192];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let n_hit = hits_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let resp = if n_hit == 0 {
                // Transient 429 -> should retry cleanly
                "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: 12\r\n\r\nrate limited"
                    .to_string()
            } else if n_hit == 1 {
                let body = r#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            } else if i == 2 && req.contains("response_format") {
                // Simulate provider rejecting response_format with 400
                "HTTP/1.1 400 Bad Request\r\nContent-Length: 27\r\n\r\nresponse_format unsupported"
                    .to_string()
            } else {
                if !req.contains("response_format") {
                    saw_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                let body = r#"{"choices":[{"message":{"content":"{\"ok\":true}"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            };
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let client = UniversalLlmClient::new();
    let prov = sample_provider(ModelProtocol::OpenAiCompat, &format!("http://{addr}/v1"));
    let r1 = client
        .complete(&prov, &[LlmMessage::user("hi")], &[])
        .await
        .unwrap();
    assert_eq!(r1.content, "ok");

    let r2 = client
        .complete_json(&prov, &[LlmMessage::user("json")], &[])
        .await
        .unwrap();
    assert_eq!(r2.content, "{\"ok\":true}");
    assert!(saw_no_response_format.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 4);
    srv.abort();
}

#[tokio::test]
async fn routed_client_enters_cooldown_after_three_transient_failures() {
    struct CountingFailingLlm {
        calls: Arc<Mutex<Vec<String>>>,
    }
    #[async_trait]
    impl LlmClient for CountingFailingLlm {
        async fn complete(
            &self,
            provider: &ResolvedProvider,
            _messages: &[LlmMessage],
            _tools: &[LlmToolDef],
        ) -> Result<LlmResponse, EngineError> {
            self.calls
                .lock()
                .unwrap()
                .push(provider.provider.id.clone());
            if provider.provider.id == "primary" {
                Err(EngineError::Llm("模型服务返回错误状态 503".into()))
            } else {
                Ok(LlmResponse {
                    content: "from-fallback".into(),
                    usage: LlmUsage {
                        prompt_tokens: 1,
                        completion_tokens: 1,
                        total_tokens: 2,
                        ..Default::default()
                    },
                    ..Default::default()
                })
            }
        }
        async fn stream_complete(
            &self,
            _provider: &ResolvedProvider,
            _messages: &[LlmMessage],
            _tools: &[LlmToolDef],
        ) -> Result<
            Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>,
            EngineError,
        > {
            unimplemented!()
        }
    }

    let mut primary = sample_provider(ModelProtocol::OpenAiCompat, "https://a.invalid");
    primary.provider.id = "primary".into();
    let mut fallback = sample_provider(ModelProtocol::OpenAiCompat, "https://b.invalid");
    fallback.provider.id = "fallback".into();
    let mut map = HashMap::new();
    map.insert("primary".into(), primary);
    map.insert("fallback".into(), fallback);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let routed = RoutedLlmClient::new(
        Arc::new(CountingFailingLlm {
            calls: calls.clone(),
        }),
        map,
        ModelRoleRouting {
            assistant_provider_id: Some("primary".into()),
            fast_filter_provider_id: None,
            deep_review_provider_id: None,
            vision_provider_id: None,
            fallback_provider_id: Some("fallback".into()),
            daily_token_budget: None,
        },
        Arc::new(TokenBudgetTracker::default()),
    );

    for _ in 0..3 {
        let res = routed
            .complete_for_role("assistant", &[LlmMessage::user("hi")], &[])
            .await
            .unwrap();
        assert_eq!(res.content, "from-fallback");
    }
    assert!(routed.is_in_cooldown("primary", Utc::now()));

    // 4th call must skip primary completely and hit fallback directly
    calls.lock().unwrap().clear();
    let res = routed
        .complete_for_role("assistant", &[LlmMessage::user("hi")], &[])
        .await
        .unwrap();
    assert_eq!(res.content, "from-fallback");
    assert_eq!(*calls.lock().unwrap(), vec!["fallback".to_string()]);
}

#[test]
fn reasoning_signature_and_vision_builders_across_all_four_protocols() {
    let img = LlmImagePart {
        mime_type: "image/png".into(),
        data_base64: "iVBORw0KGgo=".into(),
    };
    let msgs = vec![
        LlmMessage::system("审帖规范"),
        LlmMessage::user("请检查这张图片").with_images(vec![img.clone()]),
        LlmMessage::assistant_with_tools(
            "",
            vec![LlmToolCall {
                id: "call_1".into(),
                name: "search_threads".into(),
                arguments: json!({ "q": "刷单" }),
            }],
        )
        .with_reasoning(Some("先查一下相似帖".into()))
        .with_thinking_signature(Some("sig_xyz_123".into())),
        LlmMessage::tool_result("call_1", "search_threads", r#"{"count":2}"#),
    ];

    // OpenAI
    let (_, _, oai) = build_openai_request_with_options(
        &sample_provider(ModelProtocol::OpenAiCompat, "https://oai.invalid/v1"),
        &msgs,
        &[],
        false,
        true,
    );
    assert_eq!(oai["response_format"]["type"], "json_object");
    assert_eq!(oai["messages"][1]["content"][1]["type"], "image_url");
    assert_eq!(
        oai["messages"][1]["content"][1]["image_url"]["detail"],
        "low"
    );
    assert_eq!(oai["messages"][2]["reasoning_content"], "先查一下相似帖");

    // Anthropic
    let (_, _, ant) = build_anthropic_request(
        &sample_provider(ModelProtocol::Anthropic, "https://ant.invalid"),
        &msgs,
        &[],
        false,
    );
    assert_eq!(ant["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(ant["messages"][0]["content"][1]["type"], "image");
    assert_eq!(ant["messages"][1]["content"][0]["type"], "thinking");
    assert_eq!(ant["messages"][1]["content"][0]["signature"], "sig_xyz_123");

    let ant_parsed = parse_anthropic_response(&json!({
        "content": [
            { "type": "thinking", "thinking": "思考", "signature": "sig_ret_999" },
            { "type": "text", "text": "完成" }
        ],
        "usage": { "input_tokens": 2, "output_tokens": 3 }
    }))
    .unwrap();
    assert_eq!(ant_parsed.thinking_signature.as_deref(), Some("sig_ret_999"));

    // Gemini
    let (_, _, gem) = build_gemini_request_with_options(
        &sample_provider(ModelProtocol::Gemini, "https://gem.invalid"),
        &msgs,
        &[],
        false,
        true,
    );
    assert_eq!(gem["generationConfig"]["responseMimeType"], "application/json");
    assert_eq!(gem["safetySettings"].as_array().unwrap().len(), 4);
    assert_eq!(gem["safetySettings"][0]["threshold"], "BLOCK_NONE");
    assert_eq!(gem["contents"][0]["parts"][1]["inlineData"]["mimeType"], "image/png");
    assert_eq!(
        gem["contents"][1]["parts"][0]["thoughtSignature"],
        "sig_xyz_123"
    );

    let gem_parsed = parse_gemini_response(&json!({
        "candidates": [{
            "content": {
                "parts": [{
                    "functionCall": { "name": "search_threads", "args": {} },
                    "thoughtSignature": "gem_sig_456"
                }]
            }
        }]
    }))
    .unwrap();
    assert_eq!(gem_parsed.thinking_signature.as_deref(), Some("gem_sig_456"));

    // Ollama
    let (_, _, oll) = build_ollama_request_with_options(
        &sample_provider(ModelProtocol::Ollama, "http://localhost:11434"),
        &msgs,
        &[],
        false,
        true,
    );
    assert_eq!(oll["format"], "json");
    assert_eq!(oll["messages"][1]["images"][0], "iVBORw0KGgo=");
}

#[test]
fn model_discovery_parsers_and_tieba_image_url_allowlist() {
    let oai = parse_openai_models_response(&json!({
        "data": [
            { "id": "gpt-4o-mini" },
            { "id": "gpt-4o-mini" },
            { "id": "deepseek-chat" }
        ]
    }))
    .unwrap();
    assert_eq!(oai.len(), 2);
    assert!(oai[0].supports_vision);

    let oll = parse_ollama_tags_response(&json!({
        "models": [{ "name": "qwen2.5-vl:7b" }]
    }))
    .unwrap();
    assert_eq!(oll[0].id, "qwen2.5-vl:7b");
    assert!(oll[0].supports_vision);

    let gem = parse_gemini_models_response(&json!({
        "models": [{ "name": "models/gemini-2.5-flash", "displayName": "Gemini 2.5 Flash" }]
    }))
    .unwrap();
    assert_eq!(gem[0].id, "gemini-2.5-flash");
    assert_eq!(gem[0].display_name.as_deref(), Some("Gemini 2.5 Flash"));

    assert!(!curated_anthropic_models().is_empty());

    // Strict SSRF allowlist
    assert!(is_allowed_tieba_image_url("https://imgsrc.baidu.com/forum/pic/item/abc.jpg"));
    assert!(is_allowed_tieba_image_url("https://tiebapic.baidu.com/forum/w%3D580/sign=1/a.jpg"));
    assert!(is_allowed_tieba_image_url("http://tb1.bdimg.com/avatar.png"));
    assert!(!is_allowed_tieba_image_url("https://bucket.bj.bcebos.com/1.webp"));
    assert!(!is_allowed_tieba_image_url("https://evil-baidu.com/a.jpg"));
    assert!(!is_allowed_tieba_image_url("https://baidu.com.evil.com/a.jpg"));
    assert!(!is_allowed_tieba_image_url("http://127.0.0.1:8080/secret"));
    assert!(!is_allowed_tieba_image_url("file:///etc/passwd"));
    assert!(!is_allowed_tieba_image_url("https://user:pass@imgsrc.baidu.com/a.jpg"));
}

#[tokio::test]
async fn list_models_ollama_and_anthropic_fallback() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let resp = if req.starts_with("GET /api/tags ") {
                let body = r#"{"models":[{"name":"llama3.2:latest"}]}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nnot found".to_string()
            };
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let client = UniversalLlmClient::new();
    let oll = client
        .list_models(ModelProtocol::Ollama, &format!("http://{addr}"), None, &[])
        .await
        .unwrap();
    assert_eq!(oll[0].id, "llama3.2:latest");

    let ant = client
        .list_models(
            ModelProtocol::Anthropic,
            &format!("http://{addr}"),
            Some("sk-ant-test"),
            &[],
        )
        .await
        .unwrap();
    assert!(!ant.is_empty());
    srv.abort();
}

#[test]
fn four_protocol_cache_token_telemetry_and_anthropic_sse_state() {
    // OpenAI prompt_tokens_details.cached_tokens (non-streaming & streaming)
    let oai = parse_openai_response(&json!({
        "choices": [{ "message": { "content": "ok" }, "finish_reason": "stop" }],
        "usage": {
            "prompt_tokens": 1000,
            "completion_tokens": 50,
            "total_tokens": 1050,
            "prompt_tokens_details": { "cached_tokens": 750 }
        }
    }))
    .unwrap();
    assert_eq!(oai.usage.prompt_tokens, 1000);
    assert_eq!(oai.usage.cached_input_tokens, 750);
    assert_eq!(oai.usage.cache_creation_tokens, 0);

    // DeepSeek fallback prompt_cache_hit_tokens (streaming)
    let ds_chunk = parse_openai_sse_data(
        r#"{"choices":[],"usage":{"prompt_tokens":800,"completion_tokens":20,"prompt_cache_hit_tokens":600}}"#,
    )
    .unwrap()
    .unwrap();
    let ds_usage = ds_chunk.usage.unwrap();
    assert_eq!(ds_usage.prompt_tokens, 800);
    assert_eq!(ds_usage.cached_input_tokens, 600);
    assert_eq!(ds_usage.total_tokens, 820);

    // Anthropic non-streaming cache_read_input_tokens & cache_creation_input_tokens
    let ant = parse_anthropic_response(&json!({
        "content": [{ "type": "text", "text": "ok" }],
        "usage": {
            "input_tokens": 100,
            "cache_read_input_tokens": 700,
            "cache_creation_input_tokens": 200,
            "output_tokens": 40
        }
    }))
    .unwrap();
    assert_eq!(ant.usage.prompt_tokens, 1000);
    assert_eq!(ant.usage.cached_input_tokens, 700);
    assert_eq!(ant.usage.cache_creation_tokens, 200);
    assert_eq!(ant.usage.completion_tokens, 40);
    assert_eq!(ant.usage.total_tokens, 1040);

    // Anthropic SSE message_start -> message_delta preserves prompt & cache tokens
    let mut sse_state = AnthropicSseUsageState::default();
    let start = parse_anthropic_sse_data_with_state(
        r#"{"type":"message_start","message":{"usage":{"input_tokens":120,"cache_read_input_tokens":800,"cache_creation_input_tokens":80,"output_tokens":0}}}"#,
        &mut sse_state,
    )
    .unwrap()
    .unwrap();
    assert_eq!(start.usage.as_ref().unwrap().prompt_tokens, 1000);
    assert_eq!(start.usage.as_ref().unwrap().cached_input_tokens, 800);
    assert_eq!(start.usage.as_ref().unwrap().cache_creation_tokens, 80);

    let delta = parse_anthropic_sse_data_with_state(
        r#"{"type":"message_delta","usage":{"output_tokens":65}}"#,
        &mut sse_state,
    )
    .unwrap()
    .unwrap();
    let final_u = delta.usage.unwrap();
    assert_eq!(final_u.prompt_tokens, 1000);
    assert_eq!(final_u.cached_input_tokens, 800);
    assert_eq!(final_u.cache_creation_tokens, 80);
    assert_eq!(final_u.completion_tokens, 65);
    assert_eq!(final_u.total_tokens, 1065);

    // Standalone parse_anthropic_sse_data also returns message_start usage
    let standalone = parse_anthropic_sse_data(
        r#"{"type":"message_start","message":{"usage":{"input_tokens":50,"cache_read_input_tokens":150,"output_tokens":0}}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(standalone.usage.as_ref().unwrap().prompt_tokens, 200);
    assert_eq!(standalone.usage.as_ref().unwrap().cached_input_tokens, 150);

    // Gemini usageMetadata.cachedContentTokenCount (non-streaming & streaming)
    let gem = parse_gemini_response(&json!({
        "candidates": [{ "content": { "parts": [{ "text": "ok" }] }, "finishReason": "STOP" }],
        "usageMetadata": {
            "promptTokenCount": 900,
            "candidatesTokenCount": 30,
            "cachedContentTokenCount": 600,
            "totalTokenCount": 930
        }
    }))
    .unwrap();
    assert_eq!(gem.usage.prompt_tokens, 900);
    assert_eq!(gem.usage.cached_input_tokens, 600);
    let gem_sse = parse_gemini_sse_data(
        r#"{"candidates":[{"content":{"parts":[{"text":"hi"}]}}],"usageMetadata":{"promptTokenCount":500,"candidatesTokenCount":10,"cachedContentTokenCount":400,"totalTokenCount":510}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(gem_sse.usage.as_ref().unwrap().cached_input_tokens, 400);
}

#[test]
fn rp_sampling_overrides_apply_across_four_protocols_and_preserve_thinking_guards() {
    use tieba_prime_domain::{ModelProtocol, ModelProvider, RpSamplingParams, ThinkingEffort};

    let make = |protocol: ModelProtocol, base_url: &str, model_name: &str| {
        ResolvedProvider::new(
            ModelProvider {
                id: "p-test".into(),
                name: "test".into(),
                protocol,
                base_url: base_url.into(),
                model_name: model_name.into(),
                has_api_key: true,
                extra_headers: vec![],
                supports_vision: false,
                supports_tools: true,
                thinking_effort: ThinkingEffort::Off,
                max_tokens: 1024,
                temperature: 0.2,
                timeout_secs: 30,
                enabled: true,
                updated_at: Utc::now(),
            },
            Some("sk-test".into()),
        )
    };
    let ov = RpSamplingParams {
        temperature: Some(0.92),
        top_p: Some(0.95),
        top_k: Some(40),
        min_p: Some(0.05),
        presence_penalty: Some(0.2),
        frequency_penalty: Some(0.3),
        repetition_penalty: Some(1.1),
        max_tokens: Some(1536),
        max_context: None,
        stop: vec!["\nUser:".to_string()],
    };
    let msgs = vec![LlmMessage::user("hi")];

    // OpenAI compat
    let oai = make(ModelProtocol::OpenAiCompat, "https://api.openai.com/v1", "gpt-4o")
        .with_sampling_overrides(Some(ov.clone()));
    let (_, _, oai_body) = build_openai_request_with_options(&oai, &msgs, &[], false, false);
    assert_eq!(oai_body["temperature"], json!(0.92f32));
    assert_eq!(oai_body["top_p"], json!(0.95f32));
    assert_eq!(oai_body["top_k"], 40);
    assert_eq!(oai_body["min_p"], json!(0.05f32));
    assert_eq!(oai_body["presence_penalty"], json!(0.2f32));
    assert_eq!(oai_body["frequency_penalty"], json!(0.3f32));
    assert_eq!(oai_body["repetition_penalty"], json!(1.1f32));
    assert_eq!(oai_body["max_tokens"], 1536);
    assert_eq!(oai_body["stop"], json!(["\nUser:"]));

    // OpenAI thinking-disallows-temperature guard still strips temperature
    let mut oai_think = make(ModelProtocol::OpenAiCompat, "https://api.openai.com/v1", "o3")
        .with_sampling_overrides(Some(ov.clone()));
    oai_think.provider.thinking_effort = ThinkingEffort::Medium;
    let (_, _, oai_think_body) =
        build_openai_request_with_options(&oai_think, &msgs, &[], false, false);
    assert!(oai_think_body.get("temperature").is_none());

    // Anthropic
    let ant = make(
        ModelProtocol::Anthropic,
        "https://api.anthropic.com",
        "claude-sonnet-4-20250514",
    )
    .with_sampling_overrides(Some(ov.clone()));
    let (_, _, ant_body) = build_anthropic_request(&ant, &msgs, &[], false);
    assert_eq!(ant_body["temperature"], json!(0.92f32));
    assert_eq!(ant_body["top_p"], json!(0.95f32));
    assert_eq!(ant_body["top_k"], 40);
    assert_eq!(ant_body["max_tokens"], 1536);
    assert_eq!(ant_body["stop_sequences"], json!(["\nUser:"]));

    // Gemini
    let gem = make(
        ModelProtocol::Gemini,
        "https://generativelanguage.googleapis.com",
        "gemini-2.5-flash",
    )
    .with_sampling_overrides(Some(ov.clone()));
    let (_, _, gem_body) = build_gemini_request_with_options(&gem, &msgs, &[], false, false);
    let gc = &gem_body["generationConfig"];
    assert_eq!(gc["temperature"], json!(0.92f32));
    assert_eq!(gc["topP"], json!(0.95f32));
    assert_eq!(gc["topK"], 40);
    assert_eq!(gc["presencePenalty"], json!(0.2f32));
    assert_eq!(gc["frequencyPenalty"], json!(0.3f32));
    assert_eq!(gc["maxOutputTokens"], 1536);
    assert_eq!(gc["stopSequences"], json!(["\nUser:"]));

    // Ollama
    let oll = make(ModelProtocol::Ollama, "http://127.0.0.1:11434", "qwen3:8b")
        .with_sampling_overrides(Some(ov));
    let (_, _, oll_body) = build_ollama_request_with_options(&oll, &msgs, &[], false, false);
    let opts = &oll_body["options"];
    assert_eq!(opts["temperature"], json!(0.92f32));
    assert_eq!(opts["top_p"], json!(0.95f32));
    assert_eq!(opts["top_k"], 40);
    assert_eq!(opts["min_p"], json!(0.05f32));
    assert_eq!(opts["presence_penalty"], json!(0.2f32));
    assert_eq!(opts["frequency_penalty"], json!(0.3f32));
    assert_eq!(opts["repeat_penalty"], json!(1.1f32));
    assert_eq!(opts["num_predict"], 1536);
    assert_eq!(opts["stop"], json!(["\nUser:"]));
}
