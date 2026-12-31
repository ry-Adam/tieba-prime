use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde_json::{Value, json};
use tieba_prime_domain::*;
use tieba_prime_engine::{
    AssistantOrchestrator, ConfirmStore, EngineError, LlmClient, LlmMessage, LlmResponse,
    LlmStreamChunk, LlmToolCall, LlmToolDef, LlmUsage, ResolvedProvider,
};
use tieba_prime::{AppState, ServerConfig, build_router, start_embedded_server};

struct MockAssistantLlm {
    step: AtomicUsize,
}

#[async_trait]
impl LlmClient for MockAssistantLlm {
    async fn complete(
        &self,
        _provider: &ResolvedProvider,
        _messages: &[LlmMessage],
        _tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        let current = self.step.fetch_add(1, Ordering::SeqCst);
        if current == 0 {
            Ok(LlmResponse {
                thinking_signature: None,
                content: String::new(),
                thinking: None,
                tool_calls: vec![LlmToolCall {
                    id: "call_read_1".to_string(),
                    name: "get_managed_forums".to_string(),
                    arguments: json!({}),
                }],
                usage: LlmUsage {
                    prompt_tokens: 10,
                    completion_tokens: 10,
                    total_tokens: 20,
                    cached_input_tokens: 0,
                    cache_creation_tokens: 0,
                },
                finish_reason: Some("tool_calls".to_string()),
            })
        } else if current == 1 {
            Ok(LlmResponse {
                thinking_signature: None,
                content: String::new(),
                thinking: None,
                tool_calls: vec![LlmToolCall {
                    id: "call_write_1".to_string(),
                    name: "block_user".to_string(),
                    arguments: json!({
                        "fids": [1001],
                        "target": "tb.1.dusk",
                        "day": 10,
                        "reason": "测试确认卡封禁"
                    }),
                }],
                usage: LlmUsage {
                    prompt_tokens: 10,
                    completion_tokens: 10,
                    total_tokens: 20,
                    cached_input_tokens: 0,
                    cache_creation_tokens: 0,
                },
                finish_reason: Some("tool_calls".to_string()),
            })
        } else {
            Ok(LlmResponse {
                thinking_signature: None,
                content: "已完成查询并生成封禁操作确认卡。".to_string(),
                thinking: None,
                tool_calls: Vec::new(),
                usage: LlmUsage {
                    prompt_tokens: 10,
                    completion_tokens: 10,
                    total_tokens: 20,
                    cached_input_tokens: 0,
                    cache_creation_tokens: 0,
                },
                finish_reason: Some("stop".to_string()),
            })
        }
    }

    async fn stream_complete(
        &self,
        _provider: &ResolvedProvider,
        _messages: &[LlmMessage],
        _tools: &[LlmToolDef],
    ) -> Result<
        futures_util::stream::BoxStream<'static, Result<LlmStreamChunk, EngineError>>,
        EngineError,
    > {
        let chunk = LlmStreamChunk {
            delta_content: Some("流式响应已就绪".to_string()),
            delta_thinking: Some("正在检查吧规".to_string()),
            thinking_signature: None,
            tool_calls: Vec::new(),
            done: true,
            usage: Some(LlmUsage {
                prompt_tokens: 12,
                completion_tokens: 8,
                total_tokens: 20,
                cached_input_tokens: 6,
                cache_creation_tokens: 0,
            }),
        };
        Ok(Box::pin(futures_util::stream::once(async move {
            Ok(chunk)
        })))
    }
}

async fn start_fixture_server() -> (String, tokio::sync::watch::Sender<bool>, Client) {
    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: None,
        master_key: "test-master-key-for-integration-suite".to_string(),
        fixture_mode: true,
    };
    let bound = start_embedded_server(cfg).await.expect("启动测试服务失败");
    let base = format!("http://{}", bound.addr);
    let tx = bound.shutdown_tx.expect("missing shutdown_tx");
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    (base, tx, client)
}

#[tokio::test]
async fn full_api_end_to_end_fixture_flow() {
    let (base, shutdown, client) = start_fixture_server().await;

    // 1. Health & fallback HTML
    let health: Value = client
        .get(format!("{base}/api/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["ok"], true);
    assert_eq!(health["data"]["fixture_mode"], true);
    assert_eq!(health["data"]["db_kind"], "sqlite");

    let index_html = client.get(format!("{base}/")).send().await.unwrap().text().await.unwrap();
    assert!(index_html.contains("贴吧 Prime"));

    // 2. Accounts CRUD & check
    let accounts: Value = client
        .get(format!("{base}/api/accounts"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(accounts["ok"], true);
    let demo_id = accounts["data"][0]["id"].as_str().unwrap().to_string();

    let checked: Value = client
        .post(format!("{base}/api/accounts/{demo_id}/check"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(checked["ok"], true);
    assert_eq!(checked["data"]["health"], "active");

    let created_acc: Value = client
        .post(format!("{base}/api/accounts"))
        .json(&json!({
            "label": "副号测试",
            "bduss": "fixture-alt-bduss",
            "stoken": "fixture-alt-stoken"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created_acc["ok"], true);
    let alt_id = created_acc["data"]["id"].as_str().unwrap().to_string();

    let patched_acc: Value = client
        .patch(format!("{base}/api/accounts/{alt_id}"))
        .json(&json!({ "label": "巡检副号" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(patched_acc["data"]["label"], "巡检副号");

    let del_acc: Value = client
        .delete(format!("{base}/api/accounts/{alt_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_acc["data"]["deleted"], true);

    // 3. Forums & Lite browsing (passive archiving)
    let forums: Value = client
        .get(format!("{base}/api/forums"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(forums["ok"], true);
    let forum_arr = forums["data"].as_array().unwrap();
    assert!(forum_arr.len() >= 2);
    let managed_fids: Vec<i64> = forum_arr
        .iter()
        .filter(|f| f["bawu_role"] != "none")
        .map(|f| f["fid"].as_i64().unwrap())
        .collect();
    let fid1 = managed_fids[0];
    let fid2 = managed_fids.get(1).copied().unwrap_or(fid1);

    let threads: Value = client
        .get(format!("{base}/api/forums/{fid1}/threads?page=1"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(threads["ok"], true);
    let thread_items = threads["data"]["items"].as_array().unwrap();
    assert!(!thread_items.is_empty());
    let first_tid = thread_items[0]["tid"].as_i64().unwrap();
    let target_portrait = "tb.1.dusk".to_string();

    let posts: Value = client
        .get(format!("{base}/api/threads/{first_tid}?page=1&lz_only=false"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(posts["ok"], true);
    assert!(!posts["data"]["posts"].as_array().unwrap().is_empty());

    // 4. User search, dossier, probe-forums, note
    let search: Value = client
        .get(format!("{base}/api/users/search?query=月光"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(search["ok"], true);
    assert!(
        !search["data"]["items"].as_array().unwrap().is_empty(),
        "expected search hits for 月光"
    );

    let dossier: Value = client
        .get(format!("{base}/api/users/{target_portrait}/dossier"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(dossier["ok"], true);
    assert_eq!(dossier["data"]["daily_activity"].as_array().unwrap().len(), 84);
    assert_eq!(dossier["data"]["hourly_activity"].as_array().unwrap().len(), 24);

    let probed: Value = client
        .post(format!("{base}/api/users/{target_portrait}/probe-forums"))
        .json(&json!({ "fids": [fid1, fid2], "forum_names": [] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(probed["ok"], true);

    let note: Value = client
        .put(format!("{base}/api/users/{target_portrait}/note"))
        .json(&json!({
            "alias": "重点观察",
            "tags": ["测试标签"],
            "memo": "集成测试备注"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(note["data"]["alias"], "重点观察");

    // 5. Multi-forum 90-day block & unblock
    let block_res: Value = client
        .post(format!("{base}/api/moderation/block"))
        .json(&json!({
            "fids": [fid1, fid2],
            "target": target_portrait,
            "day": 90,
            "reason": "跨吧测试封禁"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(block_res["ok"], true, "block failed: {block_res}");
    assert_eq!(block_res["data"].as_array().unwrap().len(), 2);

    let blocks: Value = client
        .get(format!("{base}/api/forums/{fid1}/blocks?page=1"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(blocks["ok"], true, "blocks failed: {blocks}");

    let unblock_res: Value = client
        .post(format!("{base}/api/moderation/unblock"))
        .json(&json!({
            "fid": fid1,
            "target": target_portrait
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(unblock_res["data"]["unblocked"], true, "unblock failed: {unblock_res}");

    // 6. Batch ban parse & execute
    let parsed: Value = client
        .post(format!("{base}/api/batch-jobs/parse"))
        .json(&json!({
            "raw_text": format!("{target_portrait}\n{target_portrait}\nhttps://tieba.baidu.com/home/main?id={target_portrait}"),
            "fid": fid1
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(parsed["ok"], true, "parse failed: {parsed}");
    // portrait and home URL resolving to the same user must deduplicate to 1 target
    assert_eq!(parsed["data"].as_array().unwrap().len(), 1);

    let batch: Value = client
        .post(format!("{base}/api/batch-jobs"))
        .json(&json!({
            "fid": fid1,
            "day": 3,
            "reason": "批量测试",
            "targets": [target_portrait]
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(batch["ok"], true);
    let batch_id = batch["data"]["id"].as_str().unwrap().to_string();

    tokio::time::sleep(Duration::from_millis(200)).await;
    let jobs: Value = client
        .get(format!("{base}/api/batch-jobs"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let job = jobs["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == batch_id)
        .expect("未找到批量任务");
    assert_eq!(job["completed"], 1);

    // 7. Loop ban lifecycle
    let loop_task: Value = client
        .post(format!("{base}/api/loop-bans"))
        .json(&json!({
            "fid": fid1,
            "fname": "",
            "target": target_portrait,
            "day": 10,
            "interval_hours": 24,
            "reason": "循环测试",
            "total_rounds": 3
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(loop_task["ok"], true);
    let loop_id = loop_task["data"]["id"].as_str().unwrap().to_string();

    let paused: Value = client
        .patch(format!("{base}/api/loop-bans/{loop_id}"))
        .json(&json!({ "status": "paused" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(paused["data"]["status"], "paused");

    let resumed: Value = client
        .patch(format!("{base}/api/loop-bans/{loop_id}"))
        .json(&json!({ "status": "active" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resumed["data"]["status"], "active");

    let ran: Value = client
        .post(format!("{base}/api/loop-bans/{loop_id}/run-now"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ran["data"]["executed_rounds"], 1);

    let del_loop: Value = client
        .delete(format!("{base}/api/loop-bans/{loop_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_loop["data"]["deleted"], true);

    // 8. Rules CRUD + live test preview + patrol + review queue
    let presets: Value = client
        .get(format!("{base}/api/rules/presets"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!presets["data"].as_array().unwrap().is_empty());

    let lore: Value = client
        .post(format!("{base}/api/rules/lore"))
        .json(&json!({
            "id": "",
            "title": "测试违禁词条",
            "category": "ban_rule",
            "enabled": true,
            "primary_keywords": ["代练加V"],
            "secondary_keywords": [],
            "secondary_logic": "and_any",
            "always_active": false,
            "is_regex": false,
            "priority": 90,
            "content": "禁止发布代练广告。",
            "shared_with_assistant": true,
            "updated_at": chrono::Utc::now().to_rfc3339()
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(lore["ok"], true);
    let lore_id = lore["data"]["id"].as_str().unwrap().to_string();

    let test_rule_res: Value = client
        .post(format!("{base}/api/rules/test"))
        .json(&json!({
            "forum_name": "测试",
            "thread_title": "代练加V低价",
            "content": "私信领取折扣，代练加V",
            "author_name": "路人",
            "author_level": 1,
            "author_ip": "北京",
            "run_model": false
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(test_rule_res["ok"], true);

    let patrol_res: Value = client
        .post(format!("{base}/api/patrol/run/{fid1}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(patrol_res["ok"], true);

    let del_lore: Value = client
        .delete(format!("{base}/api/rules/lore/{lore_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_lore["data"]["deleted"], true);

    // 9. Notifications channel/route CRUD + secret redaction
    let ch: Value = client
        .post(format!("{base}/api/notifications/channels"))
        .json(&json!({
            "id": "",
            "name": "测试飞书",
            "channel_type": "feishu",
            "enabled": true,
            "config": {
                "webhook_url": "https://open.feishu.cn/open-apis/bot/v2/hook/secret-token",
                "secret": "my-signing-secret"
            },
            "updated_at": chrono::Utc::now().to_rfc3339()
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ch["ok"], true);
    let ch_id = ch["data"]["id"].as_str().unwrap().to_string();
    assert!(ch["data"]["config"].get("webhook_url").is_none());
    assert_eq!(ch["data"]["config"]["has_webhook_url"], true);

    let route: Value = client
        .post(format!("{base}/api/notifications/routes"))
        .json(&json!({
            "id": "",
            "name": "测试路由",
            "enabled": true,
            "event_types": ["review_pending"],
            "forum_fids": [fid1],
            "channel_ids": [ch_id],
            "aggregate_window_secs": 0,
            "sound_enabled": true
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(route["ok"], true);
    let route_id = route["data"]["id"].as_str().unwrap().to_string();

    let del_route: Value = client
        .delete(format!("{base}/api/notifications/routes/{route_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_route["data"]["deleted"], true);

    let del_ch: Value = client
        .delete(format!("{base}/api/notifications/channels/{ch_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_ch["data"]["deleted"], true);

    let _ = shutdown.send(true);
}

#[tokio::test]
async fn assistant_chat_confirm_card_and_readonly_lock() {
    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: None,
        master_key: "test-assistant-key".to_string(),
        fixture_mode: true,
    };
    let mut state = AppState::init(cfg).await.unwrap();
    let mock_llm: Arc<dyn LlmClient> = Arc::new(MockAssistantLlm {
        step: AtomicUsize::new(0),
    });
    let confirm_store = Arc::new(ConfirmStore::new());
    state.llm = mock_llm;
    state.confirm_store = confirm_store.clone();
    state.orchestrator = Arc::new(AssistantOrchestrator::new(confirm_store));

    // 添加可用模型服务商
    let provider = ModelProvider {
        id: "mock-llm".to_string(),
        name: "测试模型".to_string(),
        protocol: ModelProtocol::OpenAiCompat,
        base_url: "http://127.0.0.1:9999/v1".to_string(),
        model_name: "mock-1".to_string(),
        has_api_key: true,
        extra_headers: Vec::new(),
        supports_vision: false,
        supports_tools: true,
        thinking_effort: Default::default(),
        max_tokens: 2048,
        temperature: 0.2,
        timeout_secs: 30,
        enabled: true,
        updated_at: chrono::Utc::now(),
    };
    state
        .store
        .upsert_model_provider(&provider, Some("sk-mock-secret"))
        .await
        .unwrap();

    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");
    let client = Client::new();

    // Verify default permissions & routing
    let cfg_resp: Value = client
        .get(format!("{base}/api/assistant/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cfg_resp["ok"], true);
    assert_eq!(cfg_resp["data"]["permissions"]["read_only_lock"], false);

    // Chat triggers read tool directly + write tool confirm card
    let chat_resp: Value = client
        .post(format!("{base}/api/assistant/chat"))
        .json(&json!({
            "session_id": "s1",
            "message": "查看我的贴吧并封禁违规用户"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(chat_resp["ok"], true);
    let confirms = chat_resp["data"]["confirm_cards"]
        .as_array()
        .unwrap();
    assert_eq!(confirms.len(), 1);
    let token = confirms[0]["token"].as_str().unwrap().to_string();

    // Confirm card executes once
    let confirm_res: Value = client
        .post(format!("{base}/api/assistant/confirm/{token}"))
        .json(&json!({ "approved": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(confirm_res["ok"], true, "confirm failed: {confirm_res}");
    assert_eq!(confirm_res["data"]["executed"], true);

    // Reusing the same confirm token fails
    let reuse_res: Value = client
        .post(format!("{base}/api/assistant/confirm/{token}"))
        .json(&json!({ "approved": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reuse_res["ok"], false);

    // Verify audit logs recorded
    let audits: Value = client
        .get(format!("{base}/api/audit-logs?limit=20"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(audits["ok"], true);
    assert!(!audits["data"].as_array().unwrap().is_empty());

    // Toggle read-only lock on and confirm persisted
    let mut updated_cfg = cfg_resp["data"].clone();
    updated_cfg["permissions"]["read_only_lock"] = json!(true);
    let put_cfg: Value = client
        .put(format!("{base}/api/assistant/config"))
        .json(&updated_cfg)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(put_cfg["data"]["permissions"]["read_only_lock"], true);
}

#[tokio::test]
async fn cr30_parse_patrol_action_closed_set() {
    use tieba_prime::state::parse_patrol_action;
    assert_eq!(parse_patrol_action("none"), (false, false));
    assert_eq!(parse_patrol_action("delete"), (true, false));
    assert_eq!(parse_patrol_action("auto_delete"), (true, false));
    assert_eq!(parse_patrol_action("delete_and_review"), (true, false));
    assert_eq!(parse_patrol_action("block"), (false, true));
    assert_eq!(parse_patrol_action("auto_block"), (false, true));
    assert_eq!(parse_patrol_action("delete_and_block"), (true, true));
    assert_eq!(parse_patrol_action("auto_delete_and_block"), (true, true));
    assert_eq!(
        parse_patrol_action("please_delete_everything_and_block"),
        (false, false)
    );
    assert_eq!(parse_patrol_action("unknown_action"), (false, false));
}

#[tokio::test]
async fn cr29_cr31_patrol_honors_active_preset_and_global_pause() {
    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: None,
        master_key: "test-master-key-32-bytes-0123456".to_string(),
        fixture_mode: true,
    };
    let state = AppState::init(cfg).await.unwrap();
    let forums = state.store.list_forums().await.unwrap();
    let mut forum = forums[0].clone();

    let mut global_preset = state.store.list_rule_presets().await.unwrap()[0].clone();
    global_preset.id = "preset-global-real".to_string();
    global_preset.name = "全局实删".to_string();
    global_preset.enabled = true;
    global_preset.forum_fids = Vec::new();
    global_preset.dry_run = false;
    global_preset.action.moderation_action = "auto_delete_and_block".to_string();
    global_preset.action.block_days = Some(1);
    global_preset.action.reason_template = "测试".to_string();
    global_preset.updated_at = chrono::Utc::now();
    state.store.upsert_rule_preset(&global_preset).await.unwrap();

    // 停用的专属绑定方案：CR-29 要求安全跳过且绝不回退执行无关全局实删方案
    global_preset.id = "preset-forum-disabled".to_string();
    global_preset.name = "停用专属".to_string();
    global_preset.enabled = false;
    state.store.upsert_rule_preset(&global_preset).await.unwrap();

    forum.patrol_enabled = true;
    forum.active_preset_id = Some("preset-forum-disabled".to_string());
    state.store.upsert_forum(&forum).await.unwrap();

    let summary = state.run_patrol_for_forum(forum.fid).await.unwrap();
    assert_eq!(summary.auto_executed, 0);

    // CR-31 / GAP-10: 全局暂停立即生效且跳过扫描
    state.set_patrol_paused(true).await.unwrap();
    assert!(state.is_patrol_paused());
    let paused_summary = state.run_patrol_for_forum(forum.fid).await.unwrap();
    assert_eq!(paused_summary.scanned, 0);
    state.set_patrol_paused(false).await.unwrap();
}

#[tokio::test]
async fn cr08_cr09_cr37_cr38_auth_health_and_provider_dto() {
    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: Some("pw-123456".to_string()),
        master_key: "test-master-key-32-bytes-0123456".to_string(),
        fixture_mode: true,
    };
    let state = AppState::init(cfg).await.unwrap();
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = Client::new();
    let health: Value = client
        .get(format!("{base}/api/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["data"]["status"], "ok");
    assert!(health["data"]["patrol_paused"].is_boolean());
    assert!(health["data"]["uptime_secs"].is_u64());
    assert!(health["data"]["active_loop_bans"].is_u64());
    assert!(health["data"]["pending_reviews"].is_u64());

    let login: Value = client
        .post(format!("{base}/api/auth/login"))
        .json(&json!({ "password": "pw-123456" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = login["data"]["token"].as_str().unwrap().to_string();

    let ticket_res: Value = client
        .post(format!("{base}/api/auth/ws-ticket"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        ticket_res["data"]["ticket"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );

    // CR-38: 省略可选字段也能正常保存模型服务商
    let prov: Value = client
        .post(format!("{base}/api/models/providers"))
        .bearer_auth(&token)
        .json(&json!({
            "name": "测试模型",
            "protocol": "open_ai_compat",
            "base_url": "https://example.invalid/v1",
            "model_name": "gpt-test",
            "api_key": "sk-test-123"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(prov["ok"], true);
    assert_eq!(prov["data"]["has_api_key"], true);

    let logout: Value = client
        .post(format!("{base}/api/auth/logout"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(logout["data"]["revoked"], true);

    let after = client
        .get(format!("{base}/api/forums"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(after.status().as_u16(), 401);
}

#[tokio::test]
async fn gap02_gap04_ux06_fixture_recovery_and_protections() {
    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: None,
        master_key: "test-master-key-32-bytes-0123456".to_string(),
        fixture_mode: true,
    };
    let state = AppState::init(cfg).await.unwrap();

    // UX-06: 演示模式预置吧头像、待复核项、活跃循封任务
    let forums = state.store.list_forums().await.unwrap();
    assert!(!forums.is_empty());
    assert!(forums.iter().any(|f| !f.avatar_url.is_empty()));
    let reviews = state.store.list_reviews(Some("pending"), None).await.unwrap();
    assert!(!reviews.is_empty());
    // R2-06: 演示待审队列不得再将置顶吧规帖标为广告
    assert!(
        reviews.iter().all(|r| !r.thread_title.contains("发帖前请先读吧规")),
        "fixture review queue must not misclassify pinned forum rules as spam"
    );
    let spam = reviews.iter().find(|r| r.category == "spam_ad").expect("should seed spam_ad review");
    assert!((spam.confidence - 0.88).abs() < f32::EPSILON);
    assert!(spam.content.contains("薇伩"));
    let loops = state.store.list_loop_bans(None).await.unwrap();
    assert!(loops.iter().any(|t| t.status == LoopBanStatus::Active));

    // GAP-04: 启动回收中断的批量任务
    let job = BatchBanJob {
        id: "batch-stuck-1".to_string(),
        account_id: String::new(),
        fid: forums[0].fid,
        fname: forums[0].fname.clone(),
        day: 1,
        reason: "test".to_string(),
        status: BatchJobStatus::Running,
        total: 1,
        completed: 0,
        failed: 0,
        items: vec![BatchBanItem {
            id: "item-1".to_string(),
            raw_input: "tb.1.someone".to_string(),
            portrait: "tb.1.someone".to_string(),
            nick_name: "某人".to_string(),
            status: "pending".to_string(),
            error: None,
        }],
        created_at: chrono::Utc::now() - chrono::Duration::minutes(5),
        updated_at: chrono::Utc::now() - chrono::Duration::minutes(5),
    };
    state.store.upsert_batch_job(&job).await.unwrap();
    state.recover_interrupted_batch_jobs().await.unwrap();
    let recovered = state
        .store
        .get_batch_job("batch-stuck-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(recovered.status, BatchJobStatus::PartialFailed);
    assert_eq!(recovered.failed, 1);

    // GAP-02: 白名单对象单次封禁必须拦截（使用演示数据中的真实用户 portrait）
    let threads = state
        .tieba
        .get_threads(forums[0].fid, &forums[0].fname, 1, 10, "fixture-bduss")
        .await
        .unwrap();
    let protected_portrait = threads.items[0].author.portrait.clone();
    state
        .store
        .upsert_user_note(&UserLocalNote {
            portrait: protected_portrait.clone(),
            alias: "白名单".to_string(),
            memo: "测试保护".to_string(),
            tags: vec!["保护".to_string()],
            color: "green".to_string(),
            is_whitelisted: true,
            violation_count: 0,
            updated_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
    let block_err = state
        .execute_block_request(
            &BlockRequest {
                fids: vec![forums[0].fid],
                target: protected_portrait,
                day: 1,
                reason: "test".to_string(),
                account_id: None,
                flag_mode: None,
                also_add_loop_ban: Some(false),
                loop_interval_hours: None,
            },
            "test",
        )
        .await
        .expect_err("白名单对象必须被拦截拒绝");
    assert!(block_err.to_string().contains("白名单"));
}

#[tokio::test]
async fn wave2_cache_patrol_rules_notifications_and_stream_endpoints() {
    let (base, tx, client) = start_fixture_server().await;

    // 1. Multi-layer cache stats endpoint shape
    let cache_resp: Value = client
        .get(format!("{base}/api/system/cache-stats"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cache_resp["ok"], true);
    let stats = &cache_resp["data"];
    for field in [
        "prompt_tokens",
        "cached_input_tokens",
        "cache_creation_tokens",
        "completion_tokens",
        "prompt_cache_hit_rate",
        "decision_cache_hits",
        "decision_cache_misses",
        "decision_cache_hit_rate",
        "read_cache_hits",
        "read_cache_misses",
        "read_cache_hit_rate",
        "daily_used_tokens",
        "daily_limit_tokens",
    ] {
        assert!(stats.get(field).is_some(), "missing cache-stats field: {field}");
    }

    // 2. Forum query filters & per-forum patrol interval
    let forums_resp: Value = client
        .get(format!("{base}/api/forums"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let fid = forums_resp["data"][0]["fid"].as_i64().unwrap();
    let patch_resp: Value = client
        .patch(format!("{base}/api/forums/{fid}"))
        .json(&json!({ "patrol_interval_secs": 420 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(patch_resp["ok"], true);
    assert_eq!(patch_resp["data"]["patrol_interval_secs"], 420);

    let threads_resp: Value = client
        .get(format!(
            "{base}/api/forums/{fid}/threads?good_only=true&gallery_only=true"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(threads_resp["ok"], true);

    let all_threads: Value = client
        .get(format!("{base}/api/forums/{fid}/threads"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    if let Some(tid) = all_threads["data"]["items"][0]["tid"].as_i64() {
        let rev_resp: Value = client
            .get(format!("{base}/api/threads/{tid}?reverse=true"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rev_resp["ok"], true);
        let posts = rev_resp["data"]["posts"].as_array().unwrap();
        for w in posts.windows(2) {
            let f0 = w[0]["floor"].as_i64().unwrap_or(0);
            let f1 = w[1]["floor"].as_i64().unwrap_or(0);
            assert!(f0 >= f1, "reverse=true posts should be descending: {f0} < {f1}");
        }
    }

    // 3. Patrol status & circuit breaker reset (fixture seeds 1 patrol_run)
    let patrol_resp: Value = client
        .get(format!("{base}/api/patrol/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(patrol_resp["ok"], true);
    assert!(!patrol_resp["data"]["recent_runs"].as_array().unwrap().is_empty());

    let reset_resp: Value = client
        .post(format!("{base}/api/patrol/circuit-breaker/{fid}/reset"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reset_resp["ok"], true);
    assert_eq!(reset_resp["data"]["fid"], fid);

    // 4. Rules export & import round-trip
    let export_resp: Value = client
        .get(format!("{base}/api/rules/export"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(export_resp["ok"], true);
    assert_eq!(export_resp["data"]["version"], 1);
    let import_resp: Value = client
        .post(format!("{base}/api/rules/import"))
        .json(&export_resp["data"])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(import_resp["ok"], true);
    assert!(import_resp["data"]["imported_presets"].as_u64().unwrap() >= 1);

    // 5. Notification deliveries list (fixture seeds 1 delivery)
    let deliv_resp: Value = client
        .get(format!("{base}/api/notifications/deliveries?limit=30"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(deliv_resp["ok"], true);
    let items = deliv_resp["data"]["items"].as_array().unwrap();
    assert!(!items.is_empty(), "fixture should seed 1 notification delivery");

    let _ = tx.send(true);

    // 6. Assistant SSE streaming with MockAssistantLlm + retention maintenance + China TZ clock
    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: None,
        master_key: "test-master-key-wave2-stream".to_string(),
        fixture_mode: true,
    };
    let mut state = AppState::init(cfg).await.unwrap();
    state.llm = Arc::new(MockAssistantLlm {
        step: AtomicUsize::new(0),
    });
    let hhmm = tieba_prime::state::china_now_hhmm();
    assert_eq!(hhmm.len(), 5);
    assert_eq!(&hhmm[2..3], ":");
    let _report = state
        .store
        .run_retention_maintenance(chrono::Utc::now())
        .await
        .expect("retention maintenance should succeed");

    let provider = ModelProvider {
        id: "mock-sse".to_string(),
        name: "Mock SSE".to_string(),
        protocol: ModelProtocol::OpenAiCompat,
        base_url: "https://example.invalid/v1".to_string(),
        model_name: "mock-model".to_string(),
        extra_headers: Vec::new(),
        enabled: true,
        supports_vision: false,
        supports_tools: false,
        thinking_effort: Default::default(),
        max_tokens: 1024,
        temperature: 0.2,
        timeout_secs: 30,
        has_api_key: true,
        updated_at: chrono::Utc::now(),
    };
    state
        .store
        .upsert_model_provider(&provider, Some("sk-test-fake"))
        .await
        .unwrap();
    let mut acfg = state.store.get_assistant_config().await.unwrap();
    acfg.routing.assistant_provider_id = Some(provider.id.clone());
    state.store.save_assistant_config(&acfg).await.unwrap();

    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let resp = client
        .post(format!("http://{addr}/api/assistant/chat/stream"))
        .json(&json!({ "message": "测试流式问答" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("text/event-stream"), "expected SSE content-type, got {ct}");
    let body = resp.text().await.unwrap();
    assert!(body.contains("流式响应已就绪"), "SSE body missing content delta: {body}");
    assert!(body.contains("session_id"), "SSE done event missing session_id: {body}");
    server.abort();
}

#[tokio::test]
async fn r2_p0_1_p0_2_r2_01_p0_4_regression_tests() {
    use tieba_prime::state::parse_patrol_action;

    // add_loop_ban 必须被 parse_patrol_action 识别
    assert_eq!(parse_patrol_action("add_loop_ban"), (false, true));

    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: None,
        master_key: "r2-test-master-key-32-bytes-0123456".to_string(),
        fixture_mode: true,
    };
    let state = AppState::init(cfg).await.unwrap();
    let forums = state.store.list_forums().await.unwrap();
    let fid = forums[0].fid;

    // R2-P0-2: 触发熔断并验证 circuit_breakers 为以 fid 为键的 JSON Object
    for _ in 0..10 {
        state
            .breaker
            .check_and_record(&format!("preset-a:{fid}"), 10, chrono::Utc::now());
    }

    // R2-01: 创建已保存供应商
    let provider = ModelProvider {
        id: "r2-saved-prov".to_string(),
        name: "R2 Saved".to_string(),
        protocol: ModelProtocol::OpenAiCompat,
        base_url: "https://trusted.example.com/v1".to_string(),
        model_name: "gpt-4o-mini".to_string(),
        supports_vision: false,
        supports_tools: true,
        thinking_effort: Default::default(),
        max_tokens: 1024,
        temperature: 0.1,
        extra_headers: vec![("X-Custom".to_string(), "ok".to_string())],
        enabled: true,
        timeout_secs: 30,
        has_api_key: true,
        updated_at: chrono::Utc::now(),
    };
    state
        .store
        .upsert_model_provider(&provider, Some("sk-secret-do-not-leak"))
        .await
        .unwrap();

    // R2-P0-4: 预置极小预算并模拟超额用量
    let mut acfg = state.store.get_assistant_config().await.unwrap();
    acfg.routing.assistant_provider_id = Some(provider.id.clone());
    acfg.routing.daily_token_budget = Some(10);
    state.store.save_assistant_config(&acfg).await.unwrap();
    state.budget.record_usage(50, chrono::Utc::now());

    let app = build_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();

    // R2-P0-1: /api/patrol/pause 遵循 { paused: false } / { paused: true } / 空体
    let p_true: Value = client
        .post(format!("{base}/api/patrol/pause"))
        .json(&json!({ "paused": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p_true["data"]["paused"], true);
    assert!(state.is_patrol_paused());

    let p_false: Value = client
        .post(format!("{base}/api/patrol/pause"))
        .json(&json!({ "paused": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p_false["data"]["paused"], false);
    assert!(!state.is_patrol_paused());

    let p_empty: Value = client
        .post(format!("{base}/api/patrol/pause"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p_empty["data"]["paused"], true);
    assert!(state.is_patrol_paused());

    // R2-P0-2: /api/patrol/status 返回 circuit_breakers 对象字典
    let status: Value = client
        .get(format!("{base}/api/patrol/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let cb = status["data"]["circuit_breakers"]
        .as_object()
        .expect("circuit_breakers must be a JSON object");
    let fid_entry = cb
        .get(&fid.to_string())
        .expect("circuit_breakers must be keyed by fid string");
    assert_eq!(fid_entry["tripped"], true);
    assert_eq!(fid_entry["count"], 10);
    assert_eq!(fid_entry["window_secs"], 600);
    assert!(fid_entry["threshold"].is_number());

    // R2-01: 复用已保存 provider_id 却更换 base_url host 且未填新 api_key 时必须返回 400
    let discover_resp = client
        .post(format!("{base}/api/providers/discover-models"))
        .json(&json!({
            "id": provider.id,
            "protocol": "open_ai_compat",
            "base_url": "https://attacker.example.com/v1"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        discover_resp.status(),
        reqwest::StatusCode::BAD_REQUEST,
        "cross-host discover_models with saved provider_id must be rejected"
    );

    // R2-P0-4: 超出 daily_token_budget 时 /api/assistant/chat/stream 必须拒绝并返回 400
    let stream_resp = client
        .post(format!("{base}/api/assistant/chat/stream"))
        .json(&json!({ "message": "超预算测试" }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        stream_resp.status(),
        reqwest::StatusCode::BAD_REQUEST,
        "chat_stream must enforce daily_token_budget"
    );

    server.abort();
}

#[tokio::test]
async fn gap05_deduplicate_also_add_loop_ban_and_action_labels() {
    use tieba_prime::state::format_action_label;

    assert_eq!(format_action_label("dry_run_match"), "仅试跑命中，未实际处置");
    assert_eq!(format_action_label("delete_and_block"), "删帖并封禁");
    assert_eq!(format_action_label("block_user"), "封禁用户");

    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: None,
        master_key: "gap05-test-master-key-32-bytes-012".to_string(),
        fixture_mode: true,
    };
    let state = AppState::init(cfg).await.unwrap();
    let forums = state.store.list_forums().await.unwrap();
    let fid = forums[0].fid;
    let target_portrait = "tb.1.test_alt".to_string();

    let req = BlockRequest {
        fids: vec![fid],
        target: target_portrait.clone(),
        day: 3,
        reason: "重复引流广告".to_string(),
        account_id: None,
        flag_mode: None,
        also_add_loop_ban: Some(true),
        loop_interval_hours: Some(66),
    };

    let first = state.execute_block_request(&req, "test").await.unwrap();
    assert_eq!(first.len(), 1);
    assert!(first[0].ok, "first block should succeed: {:?}", first[0]);
    assert!(first[0].message.contains("已加入每 66h 循封队列"));

    let after_first: Vec<_> = state
        .store
        .list_loop_bans(Some(fid))
        .await
        .unwrap()
        .into_iter()
        .filter(|t| t.status == LoopBanStatus::Active && t.portrait == target_portrait)
        .collect();
    assert_eq!(after_first.len(), 1, "expected exactly 1 active loop ban after first block");
    let first_task_id = after_first[0].id.clone();

    // 第二次带 also_add_loop_ban=true 封禁同一目标，必须复用原活跃循封任务而不产生重复记录
    let second = state.execute_block_request(&req, "test").await.unwrap();
    assert_eq!(second.len(), 1);
    assert!(second[0].ok, "second block should succeed: {:?}", second[0]);
    assert!(
        second[0].message.contains("未重复创建"),
        "expected dedup notice in message, got: {}",
        second[0].message
    );

    let after_second: Vec<_> = state
        .store
        .list_loop_bans(Some(fid))
        .await
        .unwrap()
        .into_iter()
        .filter(|t| t.status == LoopBanStatus::Active && t.portrait == target_portrait)
        .collect();
    assert_eq!(
        after_second.len(),
        1,
        "calling block with also_add_loop_ban twice must NOT create duplicate loop bans"
    );
    assert_eq!(after_second[0].id, first_task_id);

    // 共享 helper 应能准确检索到同一任务
    let found = state
        .find_active_loop_ban(&after_second[0].account_id, fid, &target_portrait)
        .await
        .unwrap();
    assert_eq!(found.map(|t| t.id), Some(first_task_id));
}

#[tokio::test]
async fn model_catalog_routes_and_thinking_effort_persistence() {
    let cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: "sqlite::memory:".to_string(),
        mode: "desktop".to_string(),
        local_token: None,
        admin_password: None,
        master_key: "test-master-key-catalog-routes-0".to_string(),
        fixture_mode: true,
    };
    let state = AppState::init(cfg).await.unwrap();
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();

    // 1. GET /api/models/catalog 返回内置基线目录（断网离线兜底）
    let cat_env: Value = client
        .get(format!("{base}/api/models/catalog"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let cat = &cat_env["data"];
    assert!(cat["version"].as_str().is_some_and(|v| !v.is_empty()));
    let vendors = cat["vendors"].as_array().expect("vendors array");
    assert!(vendors.len() >= 15);
    assert!(vendors.iter().any(|v| v["id"] == "deepseek"));
    assert!(vendors.iter().any(|v| v["id"] == "openrouter"));

    // 2. POST /api/models/catalog/refresh 拒绝非 https 或内网地址（fail-closed 不覆盖目录）
    let bad_resp = client
        .post(format!("{base}/api/models/catalog/refresh"))
        .json(&json!({ "source_url": "http://127.0.0.1:9999/catalog.json" }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_resp.status(), reqwest::StatusCode::BAD_REQUEST);

    // 3. ModelProvider 创建/读取持久化 thinking_effort 字段（并向后兼容旧默认值）
    let created_env: Value = client
        .post(format!("{base}/api/models/providers"))
        .json(&json!({
            "name": "思考档位测试",
            "protocol": "open_ai_compat",
            "base_url": "https://api.openai.com/v1",
            "model_name": "gpt-5.1",
            "api_key": "sk-test-123",
            "thinking_effort": "high"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let created = &created_env["data"];
    assert_eq!(created["thinking_effort"], "high");
    let pid = created["id"].as_str().unwrap();

    let list_env: Value = client
        .get(format!("{base}/api/models/providers"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let list = list_env["data"].as_array().expect("providers array");
    let found = list.iter().find(|p| p["id"] == pid).unwrap();
    assert_eq!(found["thinking_effort"], "high");

    // 省略 thinking_effort 的旧格式请求默认回落到 "auto"
    let legacy_env: Value = client
        .post(format!("{base}/api/models/providers"))
        .json(&json!({
            "name": "旧格式兼容测试",
            "protocol": "open_ai_compat",
            "base_url": "https://api.openai.com/v1",
            "model_name": "gpt-4.1",
            "api_key": "sk-test-456"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(legacy_env["data"]["thinking_effort"], "auto");

    server.abort();
}
