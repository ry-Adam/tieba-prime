//! Round 6 集成测试：桌面端单向凭据桥接、CORS 白名单、官方待办提醒聚合、WS 鉴权收敛与冷却持久化

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::http::StatusCode;
use common::ScriptedGateway;
use reqwest::Client;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tieba_prime::ServerConfig;
use tieba_prime::routes::build_router;
use tieba_prime::state::AppState;
use tieba_prime_domain::{Account, AccountHealth, AccountRole, BawuRole, Forum, ModCheckStatus};

const BRIDGE_SECRET: &str = "r6-test-desktop-bridge-secret-0123456789abcdef";

fn sha256_arr(s: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    let out = h.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

async fn spawn_tcp_server(state: AppState) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    (addr, handle)
}

async fn make_state(mode: &str, fixture_mode: bool) -> AppState {
    let cfg = ServerConfig {
        host: "127.0.0.1".into(),
        port: 0,
        database_url: "sqlite::memory:".into(),
        mode: mode.into(),
        local_token: Some("r6-local-token-for-tests".into()),
        master_key: "r6-master-key-for-tests-0123456789".into(),
        admin_password: None,
        fixture_mode,
    };
    AppState::init(cfg).await.unwrap()
}

fn assert_no_store_headers(headers: &reqwest::header::HeaderMap) {
    assert_eq!(
        headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(
        headers.get("pragma").and_then(|v| v.to_str().ok()),
        Some("no-cache")
    );
    assert_eq!(
        headers
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        headers.get("referrer-policy").and_then(|v| v.to_str().ok()),
        Some("no-referrer")
    );
}

#[tokio::test]
async fn desktop_bridge_enforces_all_security_gates_and_cors_allowlist() {
    let client = Client::new();

    // 1. 未配置桥接密钥 -> 404
    let mut state_no_secret = make_state("desktop_local", false).await;
    state_no_secret.desktop_bridge_secret_hash = None;
    let (addr, h1) = spawn_tcp_server(state_no_secret).await;
    let resp = client
        .post(format!("http://{addr}/api/internal/desktop/account-cookies"))
        .header("x-tieba-desktop-bridge-secret", BRIDGE_SECRET)
        .json(&json!({ "account_id": "acc-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_no_store_headers(resp.headers());
    h1.abort();

    // 2. cloud_server 模式即使带合法密钥 -> 404
    let mut state_cloud = make_state("cloud_server", false).await;
    state_cloud.desktop_bridge_secret_hash = Some(sha256_arr(BRIDGE_SECRET));
    let (addr, h2) = spawn_tcp_server(state_cloud).await;
    let resp = client
        .post(format!("http://{addr}/api/internal/desktop/account-cookies"))
        .header("x-tieba-desktop-bridge-secret", BRIDGE_SECRET)
        .json(&json!({ "account_id": "acc-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    h2.abort();

    // 3. desktop_local + 真实模式：逐门禁校验
    let mut state = make_state("desktop_local", false).await;
    state.desktop_bridge_secret_hash = Some(sha256_arr(BRIDGE_SECRET));
    let acc = Account {
        id: "acc-r6-1".into(),
        label: "测试号甲".into(),
        role: AccountRole::Moderator,
        user_id: 9001,
        tieba_uid: 9001,
        user_name: "r6_alpha".into(),
        nick_name: "测试号甲".into(),
        portrait: "tb.1.r6_alpha".into(),
        avatar_url: String::new(),
        is_svip: false,
        max_block_days: 30,
        is_default: true,
        has_stoken: true,
        health: AccountHealth::Active,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    state
        .store
        .upsert_account(&acc, "secret-bduss-value", Some("secret-stoken-value"))
        .await
        .unwrap();
    let (addr, h3) = spawn_tcp_server(state).await;
    let url = format!("http://{addr}/api/internal/desktop/account-cookies");

    // 3a. 恶意 Origin -> 403 且无 CORS 允许头
    let resp = client
        .post(&url)
        .header("origin", "https://evil.example")
        .header("x-tieba-desktop-bridge-secret", BRIDGE_SECRET)
        .json(&json!({ "account_id": "acc-r6-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert!(resp.headers().get("access-control-allow-origin").is_none());

    // 3b. 携带 Referer -> 403
    let resp = client
        .post(&url)
        .header("referer", "http://127.0.0.1:5173/")
        .header("x-tieba-desktop-bridge-secret", BRIDGE_SECRET)
        .json(&json!({ "account_id": "acc-r6-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 3c. 携带 Sec-Fetch-Site -> 403
    let resp = client
        .post(&url)
        .header("sec-fetch-site", "same-site")
        .header("x-tieba-desktop-bridge-secret", BRIDGE_SECRET)
        .json(&json!({ "account_id": "acc-r6-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 3d. 错误密钥 -> 403
    let resp = client
        .post(&url)
        .header("x-tieba-desktop-bridge-secret", "wrong-secret-01234567890123456789")
        .json(&json!({ "account_id": "acc-r6-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 3e. 缺少密钥 -> 403
    let resp = client
        .post(&url)
        .json(&json!({ "account_id": "acc-r6-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 3f. 合法密钥 + 未知账号 -> 404
    let resp = client
        .post(&url)
        .header("x-tieba-desktop-bridge-secret", BRIDGE_SECRET)
        .json(&json!({ "account_id": "does-not-exist" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_no_store_headers(resp.headers());

    // 3g. 合法密钥 + 真实账号（通过 portrait 查找）-> 200 + 凭据 + no-store
    let resp = client
        .post(&url)
        .header("x-tieba-desktop-bridge-secret", BRIDGE_SECRET)
        .json(&json!({ "account_id": "tb.1.r6_alpha" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_no_store_headers(resp.headers());
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["ok"], true);
    assert_eq!(body["data"]["skipped"], false);
    assert_eq!(body["data"]["account_id"], "acc-r6-1");
    assert_eq!(body["data"]["bduss"], "secret-bduss-value");
    assert_eq!(body["data"]["stoken"], "secret-stoken-value");

    // 3h. R6F-01：恶意网页无法跨域读取 /api/health，本机 loopback 可以
    let evil_health = client
        .get(format!("http://{addr}/api/health"))
        .header("origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert!(evil_health.headers().get("access-control-allow-origin").is_none());

    let local_health = client
        .get(format!("http://{addr}/api/health"))
        .header("origin", "http://127.0.0.1:5173")
        .send()
        .await
        .unwrap();
    assert_eq!(
        local_health
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("http://127.0.0.1:5173")
    );
    h3.abort();

    // 4. fixture_mode -> 200 { skipped: true, reason: "fixture_mode" }
    let mut state_fix = make_state("desktop_local", true).await;
    state_fix.desktop_bridge_secret_hash = Some(sha256_arr(BRIDGE_SECRET));
    let (addr, h4) = spawn_tcp_server(state_fix).await;
    let resp = client
        .post(format!("http://{addr}/api/internal/desktop/account-cookies"))
        .header("x-tieba-desktop-bridge-secret", BRIDGE_SECRET)
        .json(&json!({ "account_id": "any" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_no_store_headers(resp.headers());
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["data"]["skipped"], true);
    assert_eq!(body["data"]["reason"], "fixture_mode");
    h4.abort();
}

#[tokio::test]
async fn moderation_reminders_aggregate_cache_and_invalidate() {
    let state = make_state("desktop_local", true).await;
    let token = state.config.local_token.clone().unwrap();
    let (addr, handle) = spawn_tcp_server(state).await;
    let client = Client::new();

    // 首次拉取：1001(1) + 1002(1)，1003 非管辖吧被排除
    let resp = client
        .get(format!("http://{addr}/api/moderation/reminders"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["data"]["total_pending_appeals"], 2);
    assert_eq!(body["data"]["any_degraded"], false);
    assert_eq!(body["data"]["cached"], false);
    let fids: Vec<i64> = body["data"]["forums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["fid"].as_i64().unwrap())
        .collect();
    assert_eq!(fids, vec![1001, 1002]);

    // 二次拉取命中缓存
    let cached: Value = client
        .get(format!("http://{addr}/api/moderation/reminders"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cached["data"]["cached"], true);
    assert_eq!(cached["data"]["total_pending_appeals"], 2);

    // 处理 1001 的申诉 6004 后缓存必须立即失效
    let handle_resp = client
        .post(format!("http://{addr}/api/forums/1001/appeals/handle"))
        .bearer_auth(&token)
        .json(&json!({ "appeal_ids": [6004], "refuse": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(handle_resp.status(), StatusCode::OK);

    let after: Value = client
        .get(format!("http://{addr}/api/moderation/reminders"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after["data"]["cached"], false);
    assert_eq!(after["data"]["total_pending_appeals"], 1);
    handle.abort();
}

#[tokio::test]
async fn moderation_reminders_zero_managed_forums_makes_zero_upstream_calls() {
    let gw = Arc::new(ScriptedGateway::default());
    let mut state = make_state("desktop_local", false).await;
    state.tieba = gw.clone();
    // 添加一个普通关注吧（非吧务）
    let forum = Forum {
        fid: 5555,
        fname: "普通关注吧".into(),
        avatar_url: String::new(),
        slogan: String::new(),
        member_num: 100,
        post_num: 50,
        thread_num: 0,
        nav_tabs: Vec::new(),
        is_pinned: false,
        patrol_enabled: false,
        active_preset_id: None,
        bawu_role: BawuRole::None,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: None,
        updated_at: chrono::Utc::now(),
    };
    state.store.upsert_forum(&forum).await.unwrap();

    let summary = state.get_moderation_reminders(false).await.unwrap();
    assert_eq!(summary.total_pending_appeals, 0);
    assert!(!summary.any_degraded);
    assert!(summary.forums.is_empty());
    assert!(!summary.cached);
    assert_eq!(gw.appeal_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ws_rejects_legacy_query_token_and_breaker_persists_hashed_keys() {
    let state = make_state("desktop_local", true).await;
    let token = state.config.local_token.clone().unwrap();

    // 验证 R6F-03：旧版 ?token= 必须被拒绝
    let (addr, handle) = spawn_tcp_server(state.clone()).await;
    let client = Client::new();
    let legacy_resp = client
        .get(format!("http://{addr}/api/ws?token={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(legacy_resp.status(), StatusCode::UNAUTHORIZED);

    // 验证 R6A-P0-01：POST /api/auth/ws-ticket 签发短期单次票据
    let ticket_resp = client
        .post(format!("http://{addr}/api/auth/ws-ticket"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(ticket_resp.status(), StatusCode::OK);
    let ticket_json: serde_json::Value = ticket_resp.json().await.unwrap();
    let ticket = ticket_json["data"]["ticket"]
        .as_str()
        .expect("ws-ticket 必须返回 ticket 字段")
        .to_string();
    assert!(!ticket.is_empty());

    // 首次凭单次票据访问 /api/ws 必须通过鉴权（非 401；普通 GET 未带 Upgrade 头由 Axum 返回 400/426）
    let first_ws = client
        .get(format!("http://{addr}/api/ws?ticket={ticket}"))
        .send()
        .await
        .unwrap();
    assert_ne!(
        first_ws.status(),
        StatusCode::UNAUTHORIZED,
        "首次使用单次 ws-ticket 必须通过鉴权"
    );

    // 重复使用同一票据必须返回 401
    let replay_ws = client
        .get(format!("http://{addr}/api/ws?ticket={ticket}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        replay_ws.status(),
        StatusCode::UNAUTHORIZED,
        "单次 ws-ticket 重放必须被拒绝"
    );
    handle.abort();

    // 验证冷却状态持久化只保存 SHA-256 摘要，且不含原始账号 ID
    let acc_id = "acc-breaker-test";
    let _ = state.risk_breaker.record_risk(acc_id);
    let _ = state.risk_breaker.record_risk(acc_id);
    let _ = state.risk_breaker.record_risk(acc_id);
    assert!(state.risk_breaker.remaining_cooldown(acc_id).is_some());
    state.persist_breakers().await;

    let raw = state
        .store
        .get_system_setting("runtime_breaker_cooldowns")
        .await
        .unwrap()
        .unwrap();
    let raw_str = serde_json::to_string(&raw).unwrap();
    assert!(!raw_str.contains(acc_id), "持久化冷却键不得包含原始账号 ID");
    assert!(raw_str.contains("sha256:"));

    // 验证 LocatePidCache 命中与未命中 TTL 行为
    assert_eq!(state.locate_pid_cache.get(1, false, 2).await, None);
    state.locate_pid_cache.put(1, false, 2, Some(3)).await;
    assert_eq!(state.locate_pid_cache.get(1, false, 2).await, Some(Some(3)));
    state.locate_pid_cache.put(1, false, 99, None).await;
    assert_eq!(state.locate_pid_cache.get(1, false, 99).await, Some(None));
}
