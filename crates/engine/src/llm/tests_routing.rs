use super::*;
use super::routing::TrackedLlmStream;
use super::tests_protocols::sample_provider;
use std::collections::HashMap;
use std::sync::Arc;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use serde_json::json;
use tieba_prime_domain::{ModelProtocol, ModelRoleRouting, ThinkingEffort};

#[test]
fn anthropic_caches_static_system_only_and_last_tool_definition() {
    let msgs = vec![
        LlmMessage::system("静态审帖规则前缀"),
        LlmMessage::system("参考吧规词库：\n<forum_rules>动态命中词条</forum_rules>"),
        LlmMessage::user("待检内容"),
    ];
    let tools = vec![
        LlmToolDef {
            name: "tool_a".into(),
            description: "A".into(),
            parameters: json!({ "type": "object" }),
        },
        LlmToolDef {
            name: "tool_b".into(),
            description: "B".into(),
            parameters: json!({ "type": "object" }),
        },
    ];
    let (_, _, body) = build_anthropic_request(
        &sample_provider(ModelProtocol::Anthropic, "https://ant.invalid"),
        &msgs,
        &tools,
        false,
    );
    // system 首块加 cache_control，第二段动态吧规不加
    assert_eq!(body["system"].as_array().unwrap().len(), 2);
    assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
    assert!(body["system"][1].get("cache_control").is_none());
    // tools 仅最后一项加 cache_control
    assert!(body["tools"][0].get("cache_control").is_none());
    assert_eq!(body["tools"][1]["cache_control"]["type"], "ephemeral");
}

#[test]
fn token_budget_tracker_records_cache_metrics_and_rolls_over() {
    let tracker = TokenBudgetTracker::new();
    let day1 = Utc::now();
    tracker.record_usage_with_cache(
        &LlmUsage {
            prompt_tokens: 1000,
            completion_tokens: 100,
            total_tokens: 1100,
            cached_input_tokens: 750,
            cache_creation_tokens: 50,
        },
        day1,
    );
    tracker.record_usage_with_cache(
        &LlmUsage {
            prompt_tokens: 1000,
            completion_tokens: 50,
            total_tokens: 1050,
            cached_input_tokens: 250,
            cache_creation_tokens: 0,
        },
        day1,
    );
    assert_eq!(tracker.used_today(day1), 2150);
    let snap = tracker.cache_snapshot(day1);
    assert_eq!(snap.prompt_tokens, 2000);
    assert_eq!(snap.cached_input_tokens, 1000);
    assert_eq!(snap.cache_creation_tokens, 50);
    assert_eq!(snap.completion_tokens, 150);
    assert!((snap.prompt_cache_hit_rate - 0.5).abs() < 1e-6);

    let day2 = day1 + chrono::Duration::days(1);
    let rolled = tracker.cache_snapshot(day2);
    assert_eq!(rolled.prompt_tokens, 0);
    assert_eq!(rolled.cached_input_tokens, 0);
    assert_eq!(rolled.prompt_cache_hit_rate, 0.0);
}

#[tokio::test]
async fn r2_p0_3_stream_options_persistent_cooldown_and_streaming_fallback() {
    // 1) OpenAI 流式请求必须携带 stream_options.include_usage = true
    let (_, _, oai_stream) = build_openai_request_with_options(
        &sample_provider(ModelProtocol::OpenAiCompat, "https://api.example.com/v1"),
        &[LlmMessage::user("hi")],
        &[],
        true,
        false,
    );
    assert_eq!(
        oai_stream["stream_options"]["include_usage"],
        serde_json::json!(true)
    );

    // 2) Anthropic 流式请求不得携带 OpenAI 专属 stream_options
    let (_, _, anth_stream) = build_anthropic_request(
        &sample_provider(ModelProtocol::Anthropic, "https://api.anthropic.com"),
        &[LlmMessage::user("hi")],
        &[],
        true,
    );
    assert!(anth_stream.get("stream_options").is_none());

    // 3) 跨实例共享 ProviderHealthRegistry：连续 3 次瞬态失败进入冷却
    let health = Arc::new(ProviderHealthRegistry::new());
    let mut p1 = sample_provider(ModelProtocol::OpenAiCompat, "https://primary.test/v1");
    p1.provider.id = "primary".into();
    let mut p2 = sample_provider(ModelProtocol::OpenAiCompat, "https://fallback.test/v1");
    p2.provider.id = "fallback".into();
    let mut providers = HashMap::new();
    providers.insert("primary".into(), p1);
    providers.insert("fallback".into(), p2);
    let routing = ModelRoleRouting {
        assistant_provider_id: Some("primary".into()),
        fast_filter_provider_id: None,
        deep_review_provider_id: None,
        vision_provider_id: None,
        fallback_provider_id: Some("fallback".into()),
        daily_token_budget: None,
    };
    let budget = Arc::new(TokenBudgetTracker::new());

    for _ in 0..3 {
        let routed = RoutedLlmClient::with_health(
            Arc::new(MockLlmClient::new(vec![Err(EngineError::Llm(
                "HTTP 503 service unavailable".into(),
            ))])),
            providers.clone(),
            routing.clone(),
            budget.clone(),
            health.clone(),
        );
        let _ = routed
            .complete_for_role("assistant", &[LlmMessage::user("ping")], &[])
            .await;
    }
    assert!(health.is_in_cooldown("primary", Utc::now()));

    // 4) 流式握手失败时自动故障转移到 fallback 并记录 usage
    struct HandshakeFailPrimaryClient {
        calls: Mutex<Vec<String>>,
    }
    #[async_trait]
    impl LlmClient for HandshakeFailPrimaryClient {
        async fn complete(
            &self,
            _p: &ResolvedProvider,
            _m: &[LlmMessage],
            _t: &[LlmToolDef],
        ) -> Result<LlmResponse, EngineError> {
            unreachable!()
        }

        async fn stream_complete(
            &self,
            p: &ResolvedProvider,
            _m: &[LlmMessage],
            _t: &[LlmToolDef],
        ) -> Result<
            Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>,
            EngineError,
        > {
            lock_unpoisoned(&self.calls).push(p.provider.id.clone());
            if p.provider.id == "primary" {
                Err(EngineError::Llm("HTTP 502 bad gateway".into()))
            } else {
                Ok(Box::pin(futures_util::stream::iter(vec![
                    Ok(LlmStreamChunk {
                        delta_content: Some("fallback-ok".into()),
                        delta_thinking: None,
                        thinking_signature: None,
                        tool_calls: Vec::new(),
                        done: true,
                        usage: Some(LlmUsage {
                            prompt_tokens: 20,
                            completion_tokens: 10,
                            total_tokens: 30,
                            cached_input_tokens: 5,
                            cache_creation_tokens: 0,
                        }),
                    }),
                ])))
            }
        }
    }

    let fresh_health = Arc::new(ProviderHealthRegistry::new());
    let fresh_budget = Arc::new(TokenBudgetTracker::new());
    let mock_stream = Arc::new(HandshakeFailPrimaryClient {
        calls: Mutex::new(Vec::new()),
    });
    let routed_stream = RoutedLlmClient::with_health(
        mock_stream.clone(),
        providers,
        routing,
        fresh_budget.clone(),
        fresh_health,
    );
    let mut s = routed_stream
        .stream_complete_for_role("assistant", &[LlmMessage::user("hi")], &[])
        .await
        .unwrap();
    let mut text = String::new();
    while let Some(item) = s.next().await {
        if let Some(c) = item.unwrap().delta_content {
            text.push_str(&c);
        }
    }
    drop(s);
    assert_eq!(text, "fallback-ok");
    assert_eq!(
        *lock_unpoisoned(&mock_stream.calls),
        vec!["primary".to_string(), "fallback".to_string()]
    );
    assert_eq!(fresh_budget.used_today(Utc::now()), 30);
}

#[test]
fn token_budget_daily_snapshot_round_trip_and_stale_guard() {
    let now = DateTime::parse_from_rfc3339("2026-06-15T10:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let tracker = TokenBudgetTracker::new();
    tracker.record_usage_with_cache(
        &LlmUsage {
            prompt_tokens: 120,
            completion_tokens: 45,
            total_tokens: 165,
            cached_input_tokens: 80,
            cache_creation_tokens: 20,
        },
        now,
    );
    let snap = tracker.export_daily_snapshot_at(now);
    assert_eq!(snap.date, "2026-06-15");
    assert_eq!(snap.used_tokens, 165);
    assert_eq!(snap.prompt_tokens, 120);
    assert_eq!(snap.cached_input_tokens, 80);
    assert_eq!(snap.cache_creation_tokens, 20);
    assert_eq!(snap.completion_tokens, 45);

    // 重启后同日恢复（且不破坏在途预占）
    let reloaded = TokenBudgetTracker::new();
    let res = reloaded.try_reserve(10, Some(500), now).unwrap();
    assert!(reloaded.hydrate_daily_snapshot_at(snap.clone(), now));
    assert_eq!(reloaded.used_today(now), 165);
    assert_eq!(reloaded.reserved_today(now), 10);
    let cache = reloaded.cache_snapshot(now);
    assert_eq!(cache.prompt_tokens, 120);
    assert_eq!(cache.cached_input_tokens, 80);
    assert_eq!(cache.cache_creation_tokens, 20);
    assert_eq!(cache.completion_tokens, 45);
    reloaded.release_reservation(res, now);
    assert_eq!(reloaded.reserved_today(now), 0);

    // 次日启动不得导入昨日快照
    let next_day = DateTime::parse_from_rfc3339("2026-06-16T00:05:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let next_tracker = TokenBudgetTracker::new();
    assert!(!next_tracker.hydrate_daily_snapshot_at(snap, next_day));
    assert_eq!(next_tracker.used_today(next_day), 0);

    // 非法日期字符串安全忽略
    assert!(!next_tracker.hydrate_daily_snapshot_at(
        tieba_prime_domain::DailyUsageSnapshot {
            date: "invalid-date".into(),
            used_tokens: 999,
            ..Default::default()
        },
        next_day,
    ));
    assert_eq!(next_tracker.used_today(next_day), 0);
}

#[test]
fn budget_date_never_moves_backwards_and_hydrate_never_reduces() {
    // 北京时间 2026-06-15 23:59:30 vs 2026-06-16 00:01:00（跨 UTC+8 零点）
    let yesterday = DateTime::parse_from_rfc3339("2026-06-15T15:59:30Z")
        .unwrap()
        .with_timezone(&Utc);
    let today = DateTime::parse_from_rfc3339("2026-06-15T16:01:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let tracker = TokenBudgetTracker::new();
    let old = tracker.try_reserve(50, None, yesterday).unwrap();
    tracker.record_usage(900, today);
    // 昨天开始的请求今天才结算：计入当前账期，绝不清空
    tracker.settle_reservation(old, 40, yesterday);
    assert_eq!(tracker.used_today(today), 940);
    assert_eq!(tracker.export_daily_snapshot_at(yesterday).date, "2026-06-16");

    let snap = tieba_prime_domain::DailyUsageSnapshot {
        date: "2026-06-16".into(),
        used_tokens: 100,
        ..Default::default()
    };
    assert!(tracker.hydrate_daily_snapshot_at(snap.clone(), today));
    assert_eq!(tracker.used_today(today), 940);
    assert!(tracker.add_external_usage(&snap));
    assert_eq!(tracker.used_today(today), 1040);
}

#[tokio::test]
async fn tracked_stream_settles_conservatively_on_abort_or_empty_usage() {
    let now = Utc::now();
    let health = Arc::new(ProviderHealthRegistry::new());

    // 1. 中途产出 chunk 但未收到 usage 就被 Drop/断开：按预占额保守计入
    let budget = Arc::new(TokenBudgetTracker::new());
    let res = budget.try_reserve(120, Some(1000), now).unwrap();
    let chunk_only = futures_util::stream::iter(vec![Ok(LlmStreamChunk {
        delta_content: Some("partial".into()),
        done: false,
        usage: None,
        ..Default::default()
    })]);
    let mut s = TrackedLlmStream {
        inner: Box::pin(chunk_only),
        budget: budget.clone(),
        health: health.clone(),
        provider_id: "p1".into(),
        reservation: Some(res),
        usage: None,
        saw_error: false,
        saw_chunk: false,
    };
    assert!(s.next().await.is_some());
    drop(s);
    assert_eq!(budget.reserved_today(now), 0);
    assert_eq!(budget.used_today(now), 120);

    // 2. 收到全零 usage 的实际响应：按预占额保守计入，不退回 0
    let budget2 = Arc::new(TokenBudgetTracker::new());
    let res2 = budget2.try_reserve(85, Some(1000), now).unwrap();
    let empty_usage = futures_util::stream::iter(vec![Ok(LlmStreamChunk {
        delta_content: Some("ok".into()),
        done: true,
        usage: Some(LlmUsage::default()),
        ..Default::default()
    })]);
    let mut s2 = TrackedLlmStream {
        inner: Box::pin(empty_usage),
        budget: budget2.clone(),
        health: health.clone(),
        provider_id: "p1".into(),
        reservation: Some(res2),
        usage: None,
        saw_error: false,
        saw_chunk: false,
    };
    while s2.next().await.is_some() {}
    assert_eq!(budget2.reserved_today(now), 0);
    assert_eq!(budget2.used_today(now), 85);

    // 3. 收到真实 usage：按真实消耗结算
    let budget3 = Arc::new(TokenBudgetTracker::new());
    let res3 = budget3.try_reserve(200, Some(1000), now).unwrap();
    let real_usage = futures_util::stream::iter(vec![Ok(LlmStreamChunk {
        delta_content: Some("done".into()),
        done: true,
        usage: Some(LlmUsage {
            prompt_tokens: 40,
            completion_tokens: 20,
            total_tokens: 60,
            ..Default::default()
        }),
        ..Default::default()
    })]);
    let mut s3 = TrackedLlmStream {
        inner: Box::pin(real_usage),
        budget: budget3.clone(),
        health,
        provider_id: "p1".into(),
        reservation: Some(res3),
        usage: None,
        saw_error: false,
        saw_chunk: false,
    };
    while s3.next().await.is_some() {}
    assert_eq!(budget3.reserved_today(now), 0);
    assert_eq!(budget3.used_today(now), 60);
}

async fn spawn_mock_http<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: Fn(String, String, String) -> (u16, String, String) + Send + Sync + 'static,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = std::sync::Arc::new(handler);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 65536];
                let mut total = 0usize;
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = match sock.read(&mut buf[total..]).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    total += n;
                    if header_end.is_none()
                        && let Some(pos) = buf[..total]
                            .windows(4)
                            .position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let hdr = String::from_utf8_lossy(&buf[..pos]);
                        for line in hdr.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(he) = header_end
                        && total >= he + content_len
                    {
                        break;
                    }
                    if total == buf.len() {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&buf[..total]).to_string();
                let (head, body) = req.split_once("\r\n\r\n").unwrap_or((&req, ""));
                let first = head.lines().next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("GET").to_string();
                let path = parts.next().unwrap_or("/").to_string();
                let (status, ct, resp_body) = h(method, path, body.to_string());
                let reason = match status {
                    200 => "OK",
                    400 => "Bad Request",
                    401 => "Unauthorized",
                    403 => "Forbidden",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    _ => "Error",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn normalize_provider_base_url_cleans_and_validates() {
    assert_eq!(
        normalize_provider_base_url(
            ModelProtocol::OpenAiCompat,
            "  https://api.openai.com/v1/chat/completions/?foo=1#bar  "
        )
        .unwrap(),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        normalize_provider_base_url(
            ModelProtocol::Anthropic,
            "https://api.anthropic.com/v1/messages"
        )
        .unwrap(),
        "https://api.anthropic.com/v1"
    );
    assert_eq!(
        normalize_provider_base_url(
            ModelProtocol::OpenAiCompat,
            "open.bigmodel.cn/api/paas/v4/chat/completions"
        )
        .unwrap(),
        "https://open.bigmodel.cn/api/paas/v4"
    );
    assert_eq!(
        normalize_provider_base_url(
            ModelProtocol::OpenAiCompat,
            "dashscope.aliyuncs.com/compatible-mode/v1/models"
        )
        .unwrap(),
        "https://dashscope.aliyuncs.com/compatible-mode/v1"
    );
    assert_eq!(
        normalize_provider_base_url(ModelProtocol::Ollama, "127.0.0.1:11434/api/chat").unwrap(),
        "http://127.0.0.1:11434"
    );
    assert_eq!(
        normalize_provider_base_url(ModelProtocol::Ollama, "localhost:11434/api/tags").unwrap(),
        "http://localhost:11434"
    );
    assert_eq!(
        normalize_provider_base_url(
            ModelProtocol::Gemini,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:generateContent"
        )
        .unwrap(),
        "https://generativelanguage.googleapis.com/v1beta"
    );
    assert!(normalize_provider_base_url(ModelProtocol::OpenAiCompat, "file:///etc/passwd").is_err());
    assert!(normalize_provider_base_url(ModelProtocol::OpenAiCompat, "ftp://example.com").is_err());
    assert!(normalize_provider_base_url(ModelProtocol::OpenAiCompat, "   ").is_err());
    // R8-P2-06: 拒绝链路本地 / 云元数据地址及 IPv4-mapped IPv6
    assert!(
        normalize_provider_base_url(
            ModelProtocol::OpenAiCompat,
            "http://169.254.169.254/latest/meta-data"
        )
        .is_err()
    );
    assert!(
        normalize_provider_base_url(ModelProtocol::OpenAiCompat, "169.254.169.254/v1").is_err()
    );
    assert!(
        normalize_provider_base_url(ModelProtocol::OpenAiCompat, "http://[fe80::1]:8080/v1")
            .is_err()
    );
    assert!(
        normalize_provider_base_url(
            ModelProtocol::OpenAiCompat,
            "http://[::ffff:169.254.169.254]/v1"
        )
        .is_err()
    );
}

#[tokio::test]
async fn probe_models_downward_upward_and_early_stop_on_401() {
    let client = UniversalLlmClient::new();

    // 1. 根域名自动下探 /v1 成功，并推断分组与能力标签
    let (base1, h1) = spawn_mock_http(|_m, path, _b| {
        if path == "/v1/models" {
            (
                200,
                "application/json".into(),
                serde_json::json!({
                    "data": [
                        { "id": "gpt-4o" },
                        { "id": "deepseek-r1" },
                        { "id": "qwen3-32b" }
                    ]
                })
                .to_string(),
            )
        } else {
            (404, "text/html".into(), "<html>not found</html>".into())
        }
    })
    .await;
    let res1 = client
        .probe_models_and_url(ModelProtocol::OpenAiCompat, &base1, Some("sk-ok"), &[])
        .await
        .unwrap();
    assert!(res1.url_corrected);
    assert_eq!(res1.resolved_base_url, format!("{base1}/v1"));
    assert!(res1.tried_urls.len() >= 2);
    let gpt4o = res1.models.iter().find(|m| m.id == "gpt-4o").unwrap();
    assert_eq!(gpt4o.group, "OpenAI");
    assert!(gpt4o.supports_vision);
    let r1 = res1.models.iter().find(|m| m.id == "deepseek-r1").unwrap();
    assert_eq!(r1.group, "DeepSeek");
    assert!(r1.supports_reasoning);
    h1.abort();

    // 2. 多粘一层子路径自动上探 origin/v1 成功
    let (base2, h2) = spawn_mock_http(|_m, path, _b| {
        if path == "/v1/models" {
            (
                200,
                "application/json".into(),
                r#"{"data":[{"id":"claude-sonnet-4-20250514"}]}"#.into(),
            )
        } else {
            (404, "application/json".into(), "{}".into())
        }
    })
    .await;
    let wrong_url = format!("{base2}/extra/prefix");
    let res2 = client
        .probe_models_and_url(ModelProtocol::OpenAiCompat, &wrong_url, Some("sk-ok"), &[])
        .await
        .unwrap();
    assert!(res2.url_corrected);
    assert_eq!(res2.resolved_base_url, format!("{base2}/v1"));
    assert_eq!(res2.models[0].group, "Claude");
    h2.abort();

    // 3. 401 立即早停（仅发 1 次请求），返回人话密钥错误
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits_c = hits.clone();
    let (base3, h3) = spawn_mock_http(move |_m, _path, _b| {
        hits_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        (401, "application/json".into(), r#"{"error":"bad key"}"#.into())
    })
    .await;
    let err = client
        .probe_models_and_url(ModelProtocol::OpenAiCompat, &base3, Some("sk-bad"), &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("密钥无效或没有权限"), "unexpected err: {err}");
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    h3.abort();
}

pub(super) fn sample_provider_with_model(
    protocol: ModelProtocol,
    base_url: &str,
    model_name: &str,
) -> ResolvedProvider {
    let mut p = sample_provider(protocol, base_url);
    p.provider.model_name = model_name.to_string();
    p
}

#[test]
fn thinking_effort_translates_across_vendors_and_protocols() {
    let msgs = vec![LlmMessage::user("hi")];

    // OpenRouter High
    let mut p_or = sample_provider_with_model(
        ModelProtocol::OpenAiCompat,
        "https://openrouter.ai/api/v1",
        "openai/gpt-4.1",
    );
    p_or.provider.thinking_effort = ThinkingEffort::High;
    let (_, _, b_or) = build_openai_request_with_options(&p_or, &msgs, &[], false, false);
    assert_eq!(b_or["reasoning"], json!({ "effort": "high" }));

    // OpenRouter Off
    p_or.provider.thinking_effort = ThinkingEffort::Off;
    let (_, _, b_or_off) = build_openai_request_with_options(&p_or, &msgs, &[], false, false);
    assert_eq!(b_or_off["reasoning"], json!({ "enabled": false }));

    // Qwen DashScope Medium
    let mut p_qwen = sample_provider_with_model(
        ModelProtocol::OpenAiCompat,
        "https://dashscope.aliyuncs.com/compatible-mode/v1",
        "qwen3-32b",
    );
    p_qwen.provider.thinking_effort = ThinkingEffort::Medium;
    let (_, _, b_qwen) = build_openai_request_with_options(&p_qwen, &msgs, &[], false, false);
    assert_eq!(b_qwen["enable_thinking"], json!(true));
    assert_eq!(b_qwen["thinking_budget"], json!(8192));

    // Zhipu GLM Off
    let mut p_glm = sample_provider_with_model(
        ModelProtocol::OpenAiCompat,
        "https://open.bigmodel.cn/api/paas/v4",
        "glm-4.5",
    );
    p_glm.provider.thinking_effort = ThinkingEffort::Off;
    let (_, _, b_glm) = build_openai_request_with_options(&p_glm, &msgs, &[], false, false);
    assert_eq!(b_glm["thinking"], json!({ "type": "disabled" }));

    // OpenAI o3 / gpt-5 自动 max_completion_tokens + 去 temperature（即使在 Auto 档）
    let p_o3 = sample_provider_with_model(
        ModelProtocol::OpenAiCompat,
        "https://api.openai.com/v1",
        "o3-mini",
    );
    let (_, _, b_o3) = build_openai_request_with_options(&p_o3, &msgs, &[], false, false);
    assert!(b_o3.get("max_tokens").is_none());
    assert_eq!(b_o3["max_completion_tokens"], json!(p_o3.provider.max_tokens));
    assert!(b_o3.get("temperature").is_none());

    // Anthropic Low -> budget 2048, max_tokens >= 4096, 去 temperature
    let mut p_ant = sample_provider_with_model(
        ModelProtocol::Anthropic,
        "https://api.anthropic.com",
        "claude-sonnet-4-20250514",
    );
    p_ant.provider.max_tokens = 1024;
    p_ant.provider.thinking_effort = ThinkingEffort::Low;
    let (u_ant, _, b_ant) = build_anthropic_request(&p_ant, &msgs, &[], false);
    assert_eq!(u_ant, "https://api.anthropic.com/v1/messages");
    assert_eq!(
        b_ant["thinking"],
        json!({ "type": "enabled", "budget_tokens": 2048 })
    );
    assert!(b_ant["max_tokens"].as_u64().unwrap() >= 4096);
    assert!(b_ant.get("temperature").is_none());

    // Gemini 2.5 vs 3.0（且不重复拼 /v1beta/v1beta）
    let mut p_g25 = sample_provider_with_model(
        ModelProtocol::Gemini,
        "https://generativelanguage.googleapis.com/v1beta",
        "gemini-2.5-flash",
    );
    p_g25.provider.thinking_effort = ThinkingEffort::High;
    let (u_g25, _, b_g25) = build_gemini_request_with_options(&p_g25, &msgs, &[], false, false);
    assert!(u_g25.contains("/v1beta/models/gemini-2.5-flash:generateContent"));
    assert!(!u_g25.contains("/v1beta/v1beta"));
    assert_eq!(
        b_g25["generationConfig"]["thinkingConfig"],
        json!({ "thinkingBudget": 24576 })
    );

    let mut p_g3 = sample_provider_with_model(
        ModelProtocol::Gemini,
        "https://generativelanguage.googleapis.com/v1beta",
        "gemini-3-flash-preview",
    );
    p_g3.provider.thinking_effort = ThinkingEffort::Off;
    let (_, _, b_g3) = build_gemini_request_with_options(&p_g3, &msgs, &[], false, false);
    assert_eq!(
        b_g3["generationConfig"]["thinkingConfig"],
        json!({ "thinkingLevel": "MINIMAL" })
    );

    // Ollama Off
    let mut p_ol = sample_provider_with_model(
        ModelProtocol::Ollama,
        "http://127.0.0.1:11434/v1",
        "qwen3:8b",
    );
    p_ol.provider.thinking_effort = ThinkingEffort::Off;
    let (u_ol, _, b_ol) = build_ollama_request_with_options(&p_ol, &msgs, &[], false, false);
    assert_eq!(u_ol, "http://127.0.0.1:11434/api/chat");
    assert_eq!(b_ol["think"], json!(false));
}

#[tokio::test]
async fn complete_retries_once_when_relay_rejects_reasoning_effort_with_400() {
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls_c = calls.clone();
    let (base, h) = spawn_mock_http(move |_m, path, body| {
        assert_eq!(path, "/v1/chat/completions");
        let n = calls_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n == 0 {
            assert!(
                body.contains("reasoning_effort"),
                "first call must carry reasoning_effort: {body}"
            );
            (
                400,
                "application/json".into(),
                r#"{"error":{"message":"unknown field: reasoning_effort"}}"#.into(),
            )
        } else {
            assert!(
                !body.contains("reasoning_effort"),
                "retry must strip reasoning_effort: {body}"
            );
            (
                200,
                "application/json".into(),
                r#"{"choices":[{"message":{"role":"assistant","content":"OK"}}]}"#.into(),
            )
        }
    })
    .await;

    let client = UniversalLlmClient::new();
    let mut provider = sample_provider_with_model(
        ModelProtocol::OpenAiCompat,
        &format!("{base}/v1"),
        "gpt-4.1",
    );
    provider.provider.thinking_effort = ThinkingEffort::High;
    let resp = client
        .complete(&provider, &[LlmMessage::user("ping")], &[])
        .await
        .unwrap();
    assert_eq!(resp.content, "OK");
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    h.abort();
}

#[tokio::test]
async fn routed_client_forwards_caller_sampling_and_max_tokens() {
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use futures_util::Stream;
    use tieba_prime_domain::{ModelProtocol, ModelProvider, ModelRoleRouting, RpSamplingParams};

    use crate::EngineError;
    use crate::llm::{
        LlmClient, LlmMessage, LlmResponse, LlmStreamChunk, LlmToolDef, ResolvedProvider,
        RoutedLlmClient, TokenBudgetTracker,
    };

    #[derive(Default)]
    struct Capture(Mutex<Vec<ResolvedProvider>>);

    #[async_trait]
    impl LlmClient for Capture {
        async fn complete(
            &self,
            provider: &ResolvedProvider,
            _: &[LlmMessage],
            _: &[LlmToolDef],
        ) -> Result<LlmResponse, EngineError> {
            self.0.lock().unwrap().push(provider.clone());
            Ok(LlmResponse::default())
        }

        async fn stream_complete(
            &self,
            provider: &ResolvedProvider,
            _: &[LlmMessage],
            _: &[LlmToolDef],
        ) -> Result<
            Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>,
            EngineError,
        > {
            self.0.lock().unwrap().push(provider.clone());
            Ok(Box::pin(futures_util::stream::iter(Vec::new())))
        }
    }

    let stored = ResolvedProvider::new(
        ModelProvider {
            id: "a".into(),
            name: "a".into(),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: "https://example.com/v1".into(),
            model_name: "m".into(),
            has_api_key: true,
            extra_headers: vec![],
            supports_vision: false,
            supports_tools: true,
            thinking_effort: Default::default(),
            max_tokens: 2048,
            temperature: 0.7,
            timeout_secs: 30,
            enabled: true,
            updated_at: chrono::Utc::now(),
        },
        Some("sk".into()),
    );
    let capture = Arc::new(Capture::default());
    let routed = RoutedLlmClient::new(
        capture.clone(),
        std::collections::HashMap::from([("a".to_string(), stored.clone())]),
        ModelRoleRouting {
            assistant_provider_id: Some("a".into()),
            fast_filter_provider_id: None,
            deep_review_provider_id: None,
            vision_provider_id: None,
            fallback_provider_id: None,
            daily_token_budget: None,
        },
        Arc::new(TokenBudgetTracker::default()),
    );
    let mut caller = stored.clone().with_sampling_overrides(Some(RpSamplingParams {
        temperature: Some(1.2),
        max_tokens: Some(600),
        ..Default::default()
    }));
    caller.provider.max_tokens = 600;
    caller.provider.model_name = "ignored".into();
    routed
        .complete_for_role_as("assistant", &caller, &[], &[])
        .await
        .unwrap();
    let stream = routed
        .stream_complete_for_role_as("assistant", &caller, &[], &[])
        .await
        .unwrap();
    drop(stream);
    routed.complete_for_role("assistant", &[], &[]).await.unwrap();

    let seen = capture.0.lock().unwrap();
    for sent in &seen[..2] {
        assert_eq!(sent.provider.model_name, "m");
        assert_eq!(sent.provider.max_tokens, 600);
        assert_eq!(
            sent.sampling_overrides.as_ref().unwrap().temperature,
            Some(1.2)
        );
    }
    assert_eq!(seen[2].provider.max_tokens, 2048);
    assert!(seen[2].sampling_overrides.is_none());
}
