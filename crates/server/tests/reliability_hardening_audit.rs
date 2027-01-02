//! 生产健壮性、运行时 panic 消除与边界防护回归审计测试套件
//!
//! 覆盖：
//! 1. SSRF 目标黑名单矩阵（私有 IPv4/回环/元数据/IPv6 映射与过渡地址/非 HTTP 协议/凭据 URL/未授权域）
//! 2. 响应脱敏与加解密出错边界（通知渠道敏感字段不回显、畸形/过短/篡改密文返回 Err 且不 panic）
//! 3. `self_hosted` / `self-hosted` 严格鉴权与 CORS 策略（无凭据拒绝、未认证拒绝、常量时间校验与错误密码拒绝）
//! 4. 畸形 PNG/JSON 导入（截断头、长度溢出、超上限块数）、超界分页参数与恶性正则防滥用
//! 5. 巡检自动操作熔断护栏（滑窗上限、超时释放、陈旧空桶清理、`0` 表示不限制时不会误报已熔断）

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use base64::Engine as _;
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use tieba_prime::auth::AuthManager;
use tieba_prime::cli::validate_standalone_config;
use tieba_prime::crypto::SecretCipher;
use tieba_prime::routes::build_router;
use tieba_prime::routes::system::is_forbidden_outbound_ip;
use tieba_prime::state::AppState;
use tieba_prime::ServerConfig;
use tieba_prime_domain::{
    NotificationChannelType, QuickCondition, RuleActionConfig, RulePreset, RuleScope,
};
use tieba_prime_engine::{
    CircuitBreaker, MAX_REGEX_PATTERN_CHARS, is_private_or_reserved_ip,
    validate_notification_channel_config, validate_user_regex,
};
use tower::ServiceExt;

fn encode_query_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn temp_db_path(tag: &str) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "tieba-prime-hardening-{tag}-{}-{n}.sqlite",
        std::process::id()
    ))
}

async fn make_state(
    tag: &str,
    mode: &str,
    local_token: Option<&str>,
    admin_password: Option<&str>,
) -> (AppState, PathBuf) {
    let db_path = temp_db_path(tag);
    let cfg = ServerConfig {
        host: "127.0.0.1".into(),
        port: 0,
        database_url: format!("sqlite://{}", db_path.display()),
        mode: mode.into(),
        master_key: "audit-strong-master-key-2027".into(),
        local_token: local_token.map(str::to_string),
        admin_password: admin_password.map(str::to_string),
        fixture_mode: false,
    };
    let state = AppState::init(cfg).await.expect("init state");
    (state, db_path)
}

async fn cleanup_db(path: &PathBuf) {
    let _ = tokio::fs::remove_file(path).await;
    let _ = tokio::fs::remove_file(path.with_extension("sqlite-wal")).await;
    let _ = tokio::fs::remove_file(path.with_extension("sqlite-shm")).await;
}

async fn read_json(resp: axum::response::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .expect("read response body");
    let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        json!({ "raw": String::from_utf8_lossy(&bytes).to_string() })
    });
    (status, val)
}

#[tokio::test]
async fn ssrf_target_matrix_blocks_private_loopback_metadata_and_non_http_schemes() {
    let blocked_ips = [
        // IPv4 private / loopback / unspecified / metadata / CGNAT / benchmarking / Class E
        "10.0.0.1",
        "10.255.255.254",
        "172.16.0.1",
        "172.31.255.254",
        "192.168.1.1",
        "127.0.0.1",
        "127.255.255.254",
        "0.0.0.0",
        "169.254.169.254",
        "100.64.0.1",
        "198.18.0.1",
        "240.0.0.1",
        // IPv6 loopback / unspecified / ULA / link-local / site-local / docs / Teredo / NAT64 / mapped / compat / 6to4
        "::1",
        "::",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "fec0::1",
        "2001:db8::1",
        "2001::1",
        "64:ff9b::127.0.0.1",
        "64:ff9b:1::1",
        "::ffff:127.0.0.1",
        "::ffff:169.254.169.254",
        "::ffff:10.0.0.1",
        "::127.0.0.1",
        "::169.254.169.254",
        "2002:7f00:0001::",
        "2002:a9fe:a9fe::",
    ];
    for raw in blocked_ips {
        let ip: IpAddr = raw.parse().expect("valid ip literal");
        assert!(
            is_private_or_reserved_ip(ip),
            "engine SSRF filter must block {raw}"
        );
        assert!(
            is_forbidden_outbound_ip(ip),
            "server outbound filter must block {raw}"
        );
    }

    for public in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
        let ip: IpAddr = public.parse().expect("valid public ip literal");
        assert!(!is_private_or_reserved_ip(ip), "must allow public {public}");
        assert!(!is_forbidden_outbound_ip(ip), "must allow public {public}");
    }

    let blocked_urls = [
        "file:///etc/passwd",
        "ftp://example.com/a",
        "gopher://127.0.0.1:6379/",
        "http://127.0.0.1/hook",
        "http://169.254.169.254/latest/meta-data/",
        "http://[::1]/hook",
        "http://[::ffff:127.0.0.1]/hook",
        "http://10.0.0.5/hook",
        "http://192.168.1.1/hook",
        "http://user:pass@tb.bdimg.com/a.jpg",
    ];

    for bad_url in blocked_urls {
        let cfg = json!({ "webhook_url": bad_url });
        assert!(
            validate_notification_channel_config(&NotificationChannelType::CustomWebhook, &cfg)
                .is_err(),
            "webhook validator must reject {bad_url}"
        );
    }

    let (state, db_path) = make_state("ssrf", "local", None, None).await;
    let app = build_router(state);

    for bad_url in blocked_urls.iter().chain(&["https://evil.example.com/a.jpg"]) {
        let encoded = encode_query_value(bad_url);
        let req = Request::builder()
            .uri(format!("/api/media/stream?url={encoded}"))
            .header(header::HOST, "localhost")
            .body(Body::empty())
            .expect("request");
        let resp = app.clone().oneshot(req).await.expect("response");
        assert!(
            resp.status().is_client_error(),
            "media proxy must reject {bad_url} with 4xx, got {}",
            resp.status()
        );
    }

    for bad_url in blocked_urls {
        let body = json!({
            "id": "",
            "name": "bad-hook",
            "channel_type": "custom_webhook",
            "enabled": true,
            "config": { "webhook_url": bad_url },
            "updated_at": Utc::now(),
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/notifications/channels")
            .header(header::HOST, "localhost")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        let resp = app.clone().oneshot(req).await.expect("response");
        assert!(
            resp.status().is_client_error(),
            "notification channel API must reject {bad_url} with 4xx, got {}",
            resp.status()
        );
    }

    cleanup_db(&db_path).await;
}

#[tokio::test]
async fn secret_redaction_and_crypto_error_boundaries_never_leak_or_panic() {
    let cipher = SecretCipher::from_master_key("audit-strong-master-key-2027");
    let other = SecretCipher::from_master_key("different-strong-master-key-9999");

    let valid_enc = cipher.encrypt("top-secret-value").expect("encrypt");
    assert_eq!(cipher.decrypt(&valid_enc).expect("decrypt"), "top-secret-value");
    assert!(other.decrypt(&valid_enc).is_err(), "wrong key must fail");

    let mut flipped = base64::engine::general_purpose::STANDARD
        .decode(&valid_enc)
        .expect("decode valid base64");
    let last = flipped.len() - 1;
    flipped[last] ^= 0x01;
    let tampered = base64::engine::general_purpose::STANDARD.encode(flipped);

    // 12 字节仅 nonce、27 字节不足 nonce(12)+tag(16)
    let only_nonce = base64::engine::general_purpose::STANDARD.encode([0u8; 12]);
    let short_tag = base64::engine::general_purpose::STANDARD.encode([0u8; 27]);
    for bad in ["", "not-base64!!!", "AAAA", only_nonce.as_str(), short_tag.as_str(), tampered.as_str()] {
        assert!(cipher.decrypt(bad).is_err(), "must reject malformed ciphertext: {bad:?}");
    }

    // 通知渠道写入敏感字段后，响应与列表接口不得明文回显
    let (state, db_path) = make_state("redact", "local", None, None).await;
    let app = build_router(state);
    let secret = "super-secret-webhook-signing-token-987654";
    let bearer = "bearer-secret-header-value-123456";
    let payload = json!({
        "id": "",
        "name": "safe-hook",
        "channel_type": "custom_webhook",
        "enabled": true,
        "config": {
            "webhook_url": "https://hooks.example.com/notify",
            "secret": secret,
            "headers": {
                "Authorization": format!("Bearer {bearer}")
            }
        },
        "updated_at": Utc::now(),
    });
    let req = Request::builder()
        .method("POST")
        .uri("/api/notifications/channels")
        .header(header::HOST, "localhost")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .expect("request");
    let (status, created) = read_json(app.clone().oneshot(req).await.expect("resp")).await;
    assert_eq!(status, StatusCode::OK, "create valid channel: {created}");
    let created_str = created.to_string();
    assert!(!created_str.contains(secret), "POST response leaked secret: {created_str}");
    assert!(!created_str.contains(bearer), "POST response leaked bearer header: {created_str}");

    let req = Request::builder()
        .uri("/api/notifications/channels")
        .header(header::HOST, "localhost")
        .body(Body::empty())
        .expect("request");
    let (status, listed) = read_json(app.oneshot(req).await.expect("resp")).await;
    assert_eq!(status, StatusCode::OK, "list channels: {listed}");
    let listed_str = listed.to_string();
    assert!(!listed_str.contains(secret), "GET response leaked secret: {listed_str}");
    assert!(!listed_str.contains(bearer), "GET response leaked bearer header: {listed_str}");

    cleanup_db(&db_path).await;
}

#[tokio::test]
async fn self_hosted_mode_enforces_strict_auth_and_constant_time_checks() {
    for mode in ["self_hosted", "self-hosted"] {
        let no_auth_cfg = ServerConfig {
            host: "127.0.0.1".into(),
            port: 3000,
            database_url: "sqlite::memory:".into(),
            mode: mode.into(),
            master_key: "strong-master-key-2027".into(),
            local_token: None,
            admin_password: None,
            fixture_mode: false,
        };
        assert!(
            validate_standalone_config(&no_auth_cfg, false).is_err(),
            "{mode} without credentials must fail standalone validation"
        );

        let weak_key_cfg = ServerConfig {
            local_token: Some("valid-token-value-123456".into()),
            master_key: "short".into(),
            ..no_auth_cfg.clone()
        };
        assert!(
            validate_standalone_config(&weak_key_cfg, false).is_err(),
            "{mode} with weak master key must fail standalone validation"
        );
    }

    // 1) self_hosted 未配置任何凭据时，即使带 Host: localhost 也必须 401
    let (no_auth_state, db1) = make_state("self-no-auth", "self_hosted", None, None).await;
    let no_auth_app = build_router(no_auth_state);

    let health = no_auth_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .header(header::HOST, "localhost")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(health.status(), StatusCode::OK);

    for path in [
        "/api/accounts",
        "/api/notifications/channels",
        "/api/archives/threads",
        "/api/assistant/rp/overview",
        "/api/rules/presets",
        "/api/patrol/status",
    ] {
        let req = Request::builder()
            .uri(path)
            .header(header::HOST, "localhost")
            .body(Body::empty())
            .expect("req");
        let (status, body) = read_json(no_auth_app.clone().oneshot(req).await.expect("resp")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "must deny unconfigured self_hosted on {path}");
        assert_eq!(body["code"], "missing_auth_config");
    }

    // public_media 独立挂载于 require_auth 之外，但在未授权场景仍由其自身策略拒绝
    let media_resp = no_auth_app
        .oneshot(
            Request::builder()
                .uri("/api/media/stream?url=https://tb.bdimg.com/a.jpg")
                .header(header::HOST, "localhost")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert!(
        media_resp.status().is_client_error(),
        "public media stream must still deny unauthorized/blocked request with 4xx, got {}",
        media_resp.status()
    );

    // 2) self-hosted 配置管理员密码后，未认证拒绝、错误密码拒绝、正确登录签发有效 Bearer
    let (auth_state, db2) = make_state(
        "self-auth",
        "self-hosted",
        None,
        Some("Correct-Horse-Battery-Staple-2027"),
    )
    .await;
    let auth_app = build_router(auth_state);

    let unauth = auth_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/accounts")
                .header(header::HOST, "localhost")
                .header(header::ORIGIN, "https://evil.example.com")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    assert!(
        unauth.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none(),
        "self-hosted CORS must not reflect untrusted origin"
    );

    let bad_login = auth_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "password": "wrong-password" }).to_string()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(bad_login.status(), StatusCode::UNAUTHORIZED);

    let ok_login = auth_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "password": "Correct-Horse-Battery-Staple-2027" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let (status, login_body) = read_json(ok_login).await;
    assert_eq!(status, StatusCode::OK, "login failed: {login_body}");
    let token = login_body["data"]["token"]
        .as_str()
        .expect("bearer token in login response");

    let wrong_bearer = auth_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/accounts")
                .header(header::AUTHORIZATION, format!("Bearer {}", &token[..token.len() - 1]))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(wrong_bearer.status(), StatusCode::UNAUTHORIZED);

    let good_bearer = auth_app
        .oneshot(
            Request::builder()
                .uri("/api/accounts")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(good_bearer.status(), StatusCode::OK);

    // local_token 拒绝空串、前缀截断与超长串
    let auth_state = AuthManager::new(Some("exact-local-token-abcdef".into()), None);
    assert!(auth_state.verify_token("exact-local-token-abcdef"));
    assert!(!auth_state.verify_token(""));
    assert!(!auth_state.verify_token("exact-local-token-abcde"));
    assert!(!auth_state.verify_token("exact-local-token-abcdefg"));

    cleanup_db(&db1).await;
    cleanup_db(&db2).await;
}

#[tokio::test]
async fn malformed_imports_oversized_pagination_and_regex_abuse_return_4xx_without_panic() {
    let (state, db_path) = make_state("imports", "local", None, None).await;
    let app = build_router(state);

    let png_sig: &[u8] = b"\x89PNG\r\n\x1a\n";
    let mut overflow_len_png = png_sig.to_vec();
    overflow_len_png.extend_from_slice(&u32::MAX.to_be_bytes());
    overflow_len_png.extend_from_slice(b"tEXt");

    let mut too_many_chunks_png = png_sig.to_vec();
    for _ in 0..4100 {
        too_many_chunks_png.extend_from_slice(&0u32.to_be_bytes());
        too_many_chunks_png.extend_from_slice(b"tEXt");
        too_many_chunks_png.extend_from_slice(&0u32.to_be_bytes());
    }

    let bad_char_payloads = [
        json!({ "png_base64": "!!!not-base64!!!" }),
        json!({ "png_base64": base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\n\x00\x00") }),
        json!({ "png_base64": base64::engine::general_purpose::STANDARD.encode(&overflow_len_png) }),
        json!({ "png_base64": base64::engine::general_purpose::STANDARD.encode(&too_many_chunks_png) }),
        json!({ "json": "{not valid json" }),
        json!({}),
    ];

    for payload in bad_char_payloads {
        let req = Request::builder()
            .method("POST")
            .uri("/api/assistant/rp/characters/import")
            .header(header::HOST, "localhost")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .expect("req");
        let resp = app.clone().oneshot(req).await.expect("resp");
        assert!(
            resp.status().is_client_error(),
            "malformed character import must return 4xx, got {}",
            resp.status()
        );
    }

    for uri in [
        "/api/assistant/rp/lore-packs/import",
        "/api/assistant/rp/presets/import",
    ] {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::HOST, "localhost")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "json": "{broken-json" }).to_string()))
            .expect("req");
        let resp = app.clone().oneshot(req).await.expect("resp");
        assert!(
            resp.status().is_client_error(),
            "malformed import on {uri} must return 4xx, got {}",
            resp.status()
        );
    }

    // 超界/0/负数分页参数绝不触发 500 或 panic
    for uri in [
        "/api/archives/threads?limit=0",
        "/api/archives/threads?limit=-5",
        "/api/archives/threads?limit=999999999",
        "/api/archives/threads?page=0&limit=999999999",
        "/api/notifications/deliveries?limit=0",
        "/api/notifications/deliveries?limit=999999999",
        "/api/sign/logs?limit=0",
        "/api/sign/logs?limit=999999999",
    ] {
        let req = Request::builder()
            .uri(uri)
            .header(header::HOST, "localhost")
            .body(Body::empty())
            .expect("req");
        let resp = app.clone().oneshot(req).await.expect("resp");
        assert!(
            !resp.status().is_server_error(),
            "extreme pagination on {uri} must not 5xx, got {}",
            resp.status()
        );
    }

    // 恶意超长正则与非法语法必须安全返回 Err；合法嵌套量词在 Rust `regex` 中也不会灾难性回溯
    let oversized_regex = "a".repeat(MAX_REGEX_PATTERN_CHARS + 16);
    assert!(validate_user_regex(&oversized_regex).is_err());
    assert!(validate_user_regex("(unclosed").is_err());
    assert!(validate_user_regex("(a+)+$").is_ok());

    cleanup_db(&db_path).await;
}

#[tokio::test]
async fn circuit_breaker_enforces_limits_and_prunes_stale_buckets() {
    let breaker = CircuitBreaker::new();
    let t0 = Utc::now();

    assert!(breaker.check_and_record("p1:100", 3, t0));
    assert!(breaker.check_and_record("p1:100", 3, t0 + Duration::seconds(10)));
    assert!(breaker.check_and_record("p1:100", 3, t0 + Duration::seconds(20)));
    for extra in 30..40 {
        assert!(
            !breaker.check_and_record("p1:100", 3, t0 + Duration::seconds(extra)),
            "must block actions exceeding 10min limit"
        );
    }
    assert!(breaker.check_and_record("p1:100", 3, t0 + Duration::seconds(601)));

    // 插入 300 个陈旧键后触发清理，不得无限增长
    let old = t0 - Duration::minutes(20);
    for i in 0..300 {
        assert!(breaker.check_and_record(&format!("stale:{i}"), 5, old));
    }
    assert!(breaker.check_and_record("fresh:1", 5, t0));
    let snapshot = breaker.snapshot(t0);
    assert_eq!(snapshot.len(), 2, "stale buckets must be pruned: {snapshot:?}");

    // max_actions_per_10min == 0 在巡检状态接口中不应被误报为已熔断
    let (state, db_path) = make_state("breaker", "local", None, None).await;
    let app = build_router(state.clone());
    let unlimited = RulePreset {
        id: "unlimited".into(),
        name: "unlimited".into(),
        description: String::new(),
        scope: RuleScope::BrowseControl,
        enabled: true,
        dry_run: false,
        forum_fids: vec![1],
        quick_condition: QuickCondition::default(),
        use_ai_review: false,
        model_role: "fast".into(),
        auto_execute_confidence: 0.9,
        review_confidence: 0.6,
        max_actions_per_10min: 0,
        steps: Vec::new(),
        action: RuleActionConfig {
            display_mode: None,
            badge_label: None,
            badge_tone: None,
            moderation_action: "none".into(),
            block_days: None,
            cascade_thread_if_op: false,
            reason_template: String::new(),
            notify_event: None,
        },
        updated_at: Utc::now(),
    };
    state
        .store
        .upsert_rule_preset(&unlimited)
        .await
        .expect("save preset");
    state
        .breaker
        .check_and_record("unlimited:1", 0, Utc::now());
    let req = Request::builder()
        .uri("/api/patrol/status")
        .header(header::HOST, "localhost")
        .body(Body::empty())
        .expect("req");
    let (status, body) = read_json(app.oneshot(req).await.expect("resp")).await;
    assert_eq!(status, StatusCode::OK, "patrol status: {body}");
    assert_eq!(
        body["data"]["circuit_breakers"]["1"]["tripped"],
        json!(false),
        "max_actions_per_10min=0 must not be reported tripped: {body}"
    );

    cleanup_db(&db_path).await;
}
