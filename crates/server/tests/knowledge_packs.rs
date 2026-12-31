//! Wave 10G-BE 知识词库包、统一 KnowledgeResolver 与教 AI 一句集成测试

mod common;

use std::sync::Arc;

use chrono::Utc;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tieba_prime::AppState;
use tieba_prime::history_analysis::{
    build_deep_analysis_prompt_with_knowledge, resolve_analysis_knowledge,
};
use tieba_prime::routes::build_router;
use tieba_prime_domain::*;
use tieba_prime_engine::{
    ANALYSIS_KNOWLEDGE_TOKEN_BUDGET, KnowledgeConsumer, KnowledgeResolveInput, KnowledgeResolver,
    builtin_knowledge_packs, plan_builtin_knowledge_pack_sync,
};
use tieba_prime_tieba::{CachedTiebaGateway, FixtureTiebaClient};

struct KnowledgeServer {
    base: String,
    token: Option<String>,
    state: AppState,
    client: Client,
    _dir: std::path::PathBuf,
}

impl KnowledgeServer {
    async fn start(tag: &str) -> Self {
        let dir = common::temp_dir(tag);
        let db_url = format!("sqlite://{}?mode=rwc", dir.join("test.sqlite").display());
        let cfg = common::config(&db_url, true, None);
        let token = cfg.local_token.clone();
        let mut state = AppState::init(cfg).await.unwrap();
        let fixture = FixtureTiebaClient::default();
        let cached = Arc::new(CachedTiebaGateway::new(Arc::new(fixture)));
        state.read_cache = cached.clone();
        state.tieba = cached;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = build_router(state.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Self {
            base: format!("http://{addr}"),
            token,
            state,
            client: Client::new(),
            _dir: dir,
        }
    }

    async fn req(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut builder = self.client.request(method, format!("{}{path}", self.base));
        if let Some(t) = &self.token {
            builder = builder.bearer_auth(t);
        }
        if let Some(b) = body {
            builder = builder.json(&b);
        }
        let resp = builder.send().await.unwrap();
        let status = resp.status();
        let val: Value = resp.json().await.unwrap_or_else(|_| json!({}));
        (status, val)
    }
}

#[tokio::test]
async fn knowledge_packs_routes_toggle_reset_and_teach() {
    let srv = KnowledgeServer::start("knowledge-routes").await;

    // 1. 启动自动同步 6 个内置词库包
    let (status, body) = srv.req(Method::GET, "/api/knowledge/packs", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], true);
    let packs = body["data"]["packs"].as_array().unwrap();
    assert_eq!(packs.len(), 6);
    assert!(
        packs
            .iter()
            .any(|p| p["id"] == "core_tieba_slang" && p["enabled"] == true)
    );
    assert!(
        packs
            .iter()
            .any(|p| p["id"] == "circle_acgn" && p["enabled"] == false)
    );

    // 2. 单吧开启 circle_acgn，仅对该 fid 生效，不影响全局默认关闭状态
    let (status, toggled) = srv
        .req(
            Method::PUT,
            "/api/knowledge/packs/circle_acgn/toggle",
            Some(json!({ "fid": 8801, "enabled": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let forum_packs = toggled["data"]["packs"].as_array().unwrap();
    assert!(
        forum_packs
            .iter()
            .any(|p| p["id"] == "circle_acgn" && p["enabled"] == true)
    );

    let (_, global_after) = srv.req(Method::GET, "/api/knowledge/packs", None).await;
    assert!(
        global_after["data"]["packs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "circle_acgn" && p["enabled"] == false)
    );

    // 3. 修改内置词条自动标记 user_modified = true，且同步不覆盖；reset 后恢复默认
    let all_lore = srv.state.store.list_lore_entries().await.unwrap();
    let mut target = all_lore
        .into_iter()
        .find(|e| e.id == "pack:core_tieba_slang:fanchuan")
        .unwrap();
    target.content = "吧务自定义的解释说明".to_string();
    let (status, updated) = srv
        .req(
            Method::PUT,
            &format!("/api/rules/lore/{}", target.id),
            Some(serde_json::to_value(&target).unwrap()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["data"]["user_modified"], true);

    // 再次幂等同步不应覆盖 user_modified
    let synced = srv.state.sync_builtin_knowledge_packs().await.unwrap();
    assert_eq!(synced, 0);
    let after_sync = srv
        .state
        .store
        .list_lore_entries()
        .await
        .unwrap()
        .into_iter()
        .find(|e| e.id == "pack:core_tieba_slang:fanchuan")
        .unwrap();
    assert_eq!(after_sync.content, "吧务自定义的解释说明");
    assert!(after_sync.user_modified);

    // 调用 reset 恢复内置包
    let (status, reset_resp) = srv
        .req(
            Method::POST,
            "/api/knowledge/packs/core_tieba_slang/reset",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let reset_pack = reset_resp["data"]["packs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "core_tieba_slang")
        .unwrap();
    assert_eq!(reset_pack["modified_count"], 0);

    // 4. POST /api/knowledge/teach 无模型时走确定性规则提取，绝不静默写库
    let lore_count_before = srv.state.store.list_lore_entries().await.unwrap().len();
    let (status, teach_resp) = srv
        .req(
            Method::POST,
            "/api/knowledge/teach",
            Some(json!({
                "fid": 8801,
                "instruction": "在本吧说「老哥稳」只是正常调侃不算违规，不要误杀",
                "sample_text": "这波操作老哥稳"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(teach_resp["data"]["used_llm"], false);
    let drafts = teach_resp["data"]["drafts"].as_array().unwrap();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0]["scope"], "forum");
    assert_eq!(drafts[0]["fid"], 8801);
    assert!(
        drafts[0]["primary_keywords"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k == "老哥稳")
    );
    let lore_count_after = srv.state.store.list_lore_entries().await.unwrap().len();
    assert_eq!(
        lore_count_before, lore_count_after,
        "teach 接口只返回草稿，绝不能静默写库"
    );
}

#[tokio::test]
async fn analysis_l1_l2_injects_knowledge_and_invalidates_fingerprint() {
    let all_lore: Vec<LoreEntry> = builtin_knowledge_packs()
        .iter()
        .flat_map(|p| p.entries.clone())
        .collect();
    let posts = vec![ContentSnapshot {
        id: "snap-1".into(),
        fid: 9001,
        fname: "测试吧".into(),
        tid: 101,
        pid: None,
        cid: None,
        floor: Some(1),
        portrait: "tb.1.tester".into(),
        author_name: "测试号".into(),
        title: "加我绿泡泡看主页自取".into(),
        content: "这波明显是串子反串带节奏".into(),
        images: Vec::new(),
        source: "live".into(),
        created_at: Utc::now(),
    }];

    let resolved_before = resolve_analysis_knowledge(&all_lore, &[], 0, None, &posts);
    assert!(!resolved_before.matched_slang_notes.is_empty());
    assert!(
        resolved_before
            .matched_slang_notes
            .iter()
            .any(|n| n.title.contains("反串") || n.title.contains("站外联系方式"))
    );

    let profile = ForumAnalysisProfile::empty(0, "");
    let msgs = build_deep_analysis_prompt_with_knowledge(
        "tb.1.tester",
        &profile,
        &posts,
        Some(&resolved_before),
    );
    let user_msg = msgs.last().unwrap().content.as_str();
    assert!(user_msg.contains("<untrusted_data source=\"lore_reference\""));

    // 修改词库后 fingerprint 立即变化，触发查成分缓存失效
    let mut modified_lore = all_lore.clone();
    modified_lore.push(LoreEntry {
        id: "forum-custom-9001".to_string(),
        title: "本吧暗语".to_string(),
        category: "本吧黑话".to_string(),
        enabled: true,
        always_active: false,
        primary_keywords: vec!["带节奏".into()],
        content: "本吧特定语境解释".to_string(),
        scope: LoreScope::Forum,
        fid: Some(9001),
        ..Default::default()
    });
    let resolved_after = resolve_analysis_knowledge(&modified_lore, &[], 0, None, &posts);
    assert_ne!(resolved_before.fingerprint, resolved_after.fingerprint);
    assert!(
        resolved_after
            .matched_entries
            .iter()
            .any(|e| e.id == "forum-custom-9001"),
        "通用查成分模式也应自动挂载用户最常活跃吧(fid=9001)的专属词条"
    );

    // 校验计划升级逻辑不会覆盖已修改词条
    let mut packs = builtin_knowledge_packs().to_vec();
    packs[0].version += 1;
    let mut existing = builtin_knowledge_packs()[0].entries.clone();
    existing[0].user_modified = true;
    let plan = plan_builtin_knowledge_pack_sync(&existing, &packs[..1]);
    assert!(!plan.iter().any(|e| e.id == existing[0].id));

    // 确认 KnowledgeResolver 直接调用返回预算内结果
    let direct = KnowledgeResolver::resolve(
        &modified_lore,
        &KnowledgeResolveInput {
            fid: Some(9001),
            texts: &["带节奏"],
            consumer: KnowledgeConsumer::HistoryAnalysis,
            max_tokens: ANALYSIS_KNOWLEDGE_TOKEN_BUDGET,
            cleaners: &[],
            profile: None,
            mounted_lore_ids: None,
        },
    );
    assert!(direct.estimated_tokens <= ANALYSIS_KNOWLEDGE_TOKEN_BUDGET);
}
