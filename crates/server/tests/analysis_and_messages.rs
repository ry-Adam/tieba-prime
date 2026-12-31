//! Round 9 Wave 1B 集成与回归测试：
//! 1. `GET /api/sign/forums` + 极速 `msign` 批签（跳过已签 + 分批调用 + 进度与日志）
//! 2. `GET /api/users/:id/card?lite=1` + `/mod-status` + `/posts` 完整链路
//! 3. 三层「历史智能分析」口径 CRUD、`profile_hash` 变更自动失效缓存、L1 规则初筛（含豁免降权 + 缓存命中）、
//!    自然语言草案起草（永不自动保存 + 样本试跑）、防指令注入边界测试与未配置模型诚实提示
//! 4. 吧内限定搜帖 `GET /api/search/posts`、官方点赞 `/api/messages/agrees`、
//!    官方收藏 `/api/me/bookmarks`、发私信 `/api/messages/private/send`（含 `TestWriteGuard` 拒绝）
//! 5. `R8-P2-01`（白名单查询 fail-closed）、`R8-P2-02`（`fid == 0` 拒绝归属核实）、
//!    `create_thread_bump` `u32::try_from` 越界拒绝、单事务 `upsert_archived_posts_batch`

mod common;

use std::sync::Arc;

use chrono::Utc;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tieba_prime::AppState;
use tieba_prime::history_analysis::{build_deep_analysis_prompt, run_quick_analysis_pure};
use tieba_prime::routes::build_router;
use tieba_prime_domain::*;
use tieba_prime_engine::assistant::{requires_forced_confirm, tool_catalog};
use tieba_prime_tieba::{CachedTiebaGateway, FixtureTiebaClient};

struct FixtureServer {
    base: String,
    token: Option<String>,
    state: AppState,
    client: Client,
    _dir: std::path::PathBuf,
}

impl FixtureServer {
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

async fn seed_account(state: &AppState, acc_id: &str, portrait: &str, nick: &str) {
    let now = Utc::now();
    let acc = Account {
        id: acc_id.to_string(),
        label: nick.to_string(),
        role: AccountRole::Moderator,
        portrait: portrait.to_string(),
        user_id: 1001,
        tieba_uid: 1001,
        user_name: nick.to_string(),
        nick_name: nick.to_string(),
        avatar_url: String::new(),
        is_svip: true,
        max_block_days: 90,
        has_stoken: true,
        health: AccountHealth::Active,
        is_default: true,
        created_at: now,
        updated_at: now,
    };
    state
        .store
        .upsert_account(&acc, "fixture_bduss", Some("fixture_stoken"))
        .await
        .unwrap();
}

#[tokio::test]
async fn sign_forums_and_fast_msign_batch_work() {
    let srv = FixtureServer::start("r9-sign").await;
    seed_account(&srv.state, "acc-r9", "tb.1.mod", "测试吧主").await;

    let (status, body) = srv.req(Method::GET, "/api/sign/forums", None).await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body["ok"], true);
    let data = &body["data"];
    assert!(data["forums"].is_array());

    // 执行一键批签（无等待快路径）
    let (run_status, run_body) = srv
        .req(
            Method::POST,
            "/api/sign/all",
            Some(json!({ "account_id": "acc-r9" })),
        )
        .await;
    assert_eq!(run_status, StatusCode::OK, "body={run_body}");
    assert_eq!(run_body["ok"], true);
    assert!(run_body["data"].is_array());

    // 再次执行应幂等跳过已签吧
    let (run2_status, run2_body) = srv
        .req(
            Method::POST,
            "/api/sign/all",
            Some(json!({ "account_id": "acc-r9" })),
        )
        .await;
    assert_eq!(run2_status, StatusCode::OK, "body={run2_body}");
    assert_eq!(run2_body["ok"], true);
}

#[tokio::test]
async fn profile_drawer_lite_mod_status_and_lazy_posts_work() {
    let srv = FixtureServer::start("r9-profile").await;
    seed_account(&srv.state, "acc-r9-p", "tb.1.mod", "测试吧主").await;

    let (s_lite, b_lite) = srv
        .req(Method::GET, "/api/users/tb.1.luna/card?lite=1", None)
        .await;
    assert_eq!(s_lite, StatusCode::OK, "body={b_lite}");
    assert_eq!(b_lite["ok"], true);
    assert!(b_lite["data"]["recent_posts"].as_array().unwrap().is_empty());
    assert!(b_lite["data"]["managed_forum_statuses"].as_array().unwrap().is_empty());

    let (s_mod, b_mod) = srv
        .req(Method::GET, "/api/users/tb.1.luna/mod-status", None)
        .await;
    assert_eq!(s_mod, StatusCode::OK, "body={b_mod}");
    assert_eq!(b_mod["ok"], true);
    assert!(b_mod["data"]["managed_forum_statuses"].is_array());

    let (s_posts, b_posts) = srv
        .req(Method::GET, "/api/users/tb.1.luna/posts?page=1&rn=10", None)
        .await;
    assert_eq!(s_posts, StatusCode::OK, "body={b_posts}");
    assert_eq!(b_posts["ok"], true);
    assert!(b_posts["data"]["items"].is_array());
    assert!(b_posts["data"]["local_snapshots"].is_array());
    assert!(b_posts["data"]["next_page"].is_number());
}

#[tokio::test]
async fn analysis_profile_crud_cache_invalidation_quick_draft_and_injection_guard() {
    let srv = FixtureServer::start("r9-analysis").await;
    seed_account(&srv.state, "acc-r9-a", "tb.1.mod", "测试吧主").await;

    // 写入本地归档样本，供 L1 初筛与草案样本试跑使用
    let samples = vec![
        (
            ContentSnapshot {
                id: "9001:10:1".into(),
                fid: 9001,
                fname: "示例吧".into(),
                tid: 10,
                pid: Some(1),
                cid: None,
                floor: Some(1),
                portrait: "tb.1.sample1".into(),
                author_name: "样本用户".into(),
                title: "引流贴".into(),
                content: "加微领取资料，私聊领取".into(),
                images: vec![],
                source: "archive_sync".into(),
                created_at: Utc::now(),
            },
            Utc::now().timestamp(),
            "上海".to_string(),
        ),
        (
            ContentSnapshot {
                id: "9001:11:2".into(),
                fid: 9001,
                fname: "示例吧".into(),
                tid: 11,
                pid: Some(2),
                cid: None,
                floor: Some(2),
                portrait: "tb.1.sample1".into(),
                author_name: "样本用户".into(),
                title: "防骗提示".into(),
                content: "大家警惕加微骗局，请理性讨论".into(),
                images: vec![],
                source: "archive_sync".into(),
                created_at: Utc::now(),
            },
            Utc::now().timestamp(),
            "上海".to_string(),
        ),
    ];
    let written = srv.state.store.upsert_archived_posts_batch(&samples).await.unwrap();
    assert_eq!(written, 2);

    // 1. 默认未配置返回空白中立口径
    let (s_get0, b_get0) = srv
        .req(Method::GET, "/api/analysis/profiles/9001", None)
        .await;
    assert_eq!(s_get0, StatusCode::OK);
    assert_eq!(b_get0["data"]["enabled"], false);

    // 2. 保存口径（后端强制对齐 fid = 9001）
    let mut profile = ForumAnalysisProfile::empty(9999, "示例吧");
    profile.enabled = true;
    profile.forum_summary = "关注引流推广行为，豁免防骗科普".into();
    profile.dimensions.push(AnalysisDimension {
        id: "promo".into(),
        label: "引流推广".into(),
        description: "高频引流关键词".into(),
        keywords: vec!["加微".into(), "私聊领取".into()],
        weight: 2.0,
        enabled: true,
    });
    profile.exemptions.push(AnalysisExemption {
        id: "anti_scam".into(),
        label: "防骗提醒".into(),
        description: "提醒他人警惕骗局时降权".into(),
        keywords: vec!["警惕".into(), "防骗".into()],
        enabled: true,
    });
    let (s_put, b_put) = srv
        .req(
            Method::PUT,
            "/api/analysis/profiles/9001",
            Some(serde_json::to_value(&profile).unwrap()),
        )
        .await;
    assert_eq!(s_put, StatusCode::OK, "body={b_put}");
    assert_eq!(b_put["data"]["fid"], 9001);

    let (s_list, b_list) = srv
        .req(Method::GET, "/api/analysis/profiles", None)
        .await;
    assert_eq!(s_list, StatusCode::OK);
    assert_eq!(b_list["data"].as_array().unwrap().len(), 1);

    // 3. L1 初筛首次运行（未命中缓存，包含豁免降权说明）
    let (s_q1, b_q1) = srv
        .req(
            Method::POST,
            "/api/analysis/users/tb.1.sample1/quick",
            Some(json!({ "fid": 9001 })),
        )
        .await;
    assert_eq!(s_q1, StatusCode::OK, "body={b_q1}");
    assert_eq!(b_q1["data"]["cached"], false);
    assert!(!b_q1["data"]["evidences"].as_array().unwrap().is_empty());
    assert!(!b_q1["data"]["exempted_notes"].as_array().unwrap().is_empty());
    let hash1 = b_q1["data"]["profile_hash"].as_str().unwrap().to_string();

    // 4. 再次调用应命中 L1 缓存
    let (s_q2, b_q2) = srv
        .req(
            Method::POST,
            "/api/analysis/users/tb.1.sample1/quick",
            Some(json!({ "fid": 9001 })),
        )
        .await;
    assert_eq!(s_q2, StatusCode::OK);
    assert_eq!(b_q2["data"]["cached"], true);
    assert_eq!(b_q2["data"]["profile_hash"], hash1);

    // 5. 修改口径导致 profile_hash 变更，自动失效旧缓存
    profile.dimensions[0].keywords.push("扫码领".into());
    let _ = srv
        .req(
            Method::PUT,
            "/api/analysis/profiles/9001",
            Some(serde_json::to_value(&profile).unwrap()),
        )
        .await;
    let (s_q3, b_q3) = srv
        .req(
            Method::POST,
            "/api/analysis/users/tb.1.sample1/quick",
            Some(json!({ "fid": 9001 })),
        )
        .await;
    assert_eq!(s_q3, StatusCode::OK);
    assert_eq!(b_q3["data"]["cached"], false);
    assert_ne!(b_q3["data"]["profile_hash"].as_str().unwrap(), hash1);

    // 6. 自然语言草案起草（无模型 Key 时给出诚实说明，永不自动覆盖已保存口径，并试跑样本用户）
    let (s_draft, b_draft) = srv
        .req(
            Method::POST,
            "/api/analysis/profiles/9001/draft",
            Some(json!({
                "instruction": "重点关注加微、私聊领取、外链推广等行为",
                "fname": "示例吧",
                "sample_portraits": ["tb.1.sample1"]
            })),
        )
        .await;
    assert_eq!(s_draft, StatusCode::OK, "body={b_draft}");
    assert!(b_draft["data"]["rationale"].as_str().unwrap().contains("未配置模型"));
    assert_eq!(b_draft["data"]["trial_results"].as_array().unwrap().len(), 1);
    // 确认未自动覆盖原有口径
    let (_, b_after_draft) = srv
        .req(Method::GET, "/api/analysis/profiles/9001", None)
        .await;
    assert_eq!(b_after_draft["data"]["forum_summary"], "关注引流推广行为，豁免防骗科普");

    // 7. 未配置模型时调用 L2 深度语义分析应诚实提示
    let (s_deep, b_deep) = srv
        .req(
            Method::POST,
            "/api/analysis/users/tb.1.sample1/deep",
            Some(json!({ "fid": 9001 })),
        )
        .await;
    assert_eq!(s_deep, StatusCode::BAD_REQUEST, "body={b_deep}");
    assert_eq!(b_deep["code"], "model_not_configured");

    // 8. 防指令注入边界检查
    let evil_posts = vec![samples[0].0.clone()];
    let msgs = build_deep_analysis_prompt("tb.1.sample1", &profile, &evil_posts);
    assert!(msgs[1].content.contains("<untrusted_data"));
    let pure = run_quick_analysis_pure("tb.1.sample1", 9001, "示例吧", &profile, &evil_posts);
    assert_eq!(pure.sampled_posts, 1);

    // 9. 删除口径
    let (s_del, b_del) = srv
        .req(Method::DELETE, "/api/analysis/profiles/9001", None)
        .await;
    assert_eq!(s_del, StatusCode::OK);
    assert_eq!(b_del["data"]["deleted"], true);

    // 10. 验证 5 个 AI 助手工具注册与高风险工具强制确认
    let names: Vec<String> = tool_catalog().into_iter().map(|t| t.name).collect();
    for tool in [
        "get_forum_analysis_profile",
        "analyze_user_history_quick",
        "draft_forum_analysis_profile",
        "save_forum_analysis_profile",
        "analyze_user_history_deep",
    ] {
        assert!(names.iter().any(|n| n == tool), "missing tool {tool}");
    }
    assert!(requires_forced_confirm("save_forum_analysis_profile"));
    assert!(requires_forced_confirm("analyze_user_history_deep"));
}

#[tokio::test]
async fn search_agrees_bookmarks_and_private_message_routes_work() {
    let srv = FixtureServer::start("r9-native").await;
    seed_account(&srv.state, "acc-r9-n", "tb.1.mod", "测试吧主").await;

    let (s_search, b_search) = srv
        .req(
            Method::GET,
            "/api/search/posts?word=%E6%B5%8B%E8%AF%95&fname=%E7%A4%BA%E4%BE%8B&only_thread=1&page=1&rn=10",
            None,
        )
        .await;
    assert_eq!(s_search, StatusCode::OK, "body={b_search}");
    assert_eq!(b_search["ok"], true);
    assert!(b_search["data"]["items"].is_array());

    let (s_agrees, b_agrees) = srv
        .req(Method::GET, "/api/messages/agrees?page=1", None)
        .await;
    assert_eq!(s_agrees, StatusCode::OK, "body={b_agrees}");
    assert_eq!(b_agrees["ok"], true);
    assert!(b_agrees["data"]["items"].is_array());

    let (s_bm, b_bm) = srv
        .req(Method::GET, "/api/me/bookmarks?offset=0&rn=10", None)
        .await;
    assert_eq!(s_bm, StatusCode::OK, "body={b_bm}");
    assert_eq!(b_bm["ok"], true);
    assert!(b_bm["data"]["items"].is_array());

    let (s_pm, b_pm) = srv
        .req(
            Method::POST,
            "/api/messages/private/send",
            Some(json!({
                "chat_uid": 2002,
                "content": "你好，请问还有吗？"
            })),
        )
        .await;
    assert_eq!(s_pm, StatusCode::OK, "body={b_pm}");
    assert_eq!(b_pm["ok"], true);

    // TestWriteGuard 白名单拒绝验证
    let prev_guard = std::env::var("TIEBA_PRIME_TEST_GUARD").ok();
    let prev_targets = std::env::var("TIEBA_PRIME_TEST_ALLOWED_TARGETS").ok();
    unsafe {
        std::env::set_var("TIEBA_PRIME_TEST_GUARD", "1");
        std::env::set_var("TIEBA_PRIME_TEST_ALLOWED_TARGETS", "9999");
    }
    let (s_deny, _) = srv
        .req(
            Method::POST,
            "/api/messages/private/send",
            Some(json!({
                "chat_uid": 2002,
                "content": "越界测试"
            })),
        )
        .await;
    match prev_guard {
        Some(v) => unsafe { std::env::set_var("TIEBA_PRIME_TEST_GUARD", v) },
        None => unsafe { std::env::remove_var("TIEBA_PRIME_TEST_GUARD") },
    }
    match prev_targets {
        Some(v) => unsafe { std::env::set_var("TIEBA_PRIME_TEST_ALLOWED_TARGETS", v) },
        None => unsafe { std::env::remove_var("TIEBA_PRIME_TEST_ALLOWED_TARGETS") },
    }
    assert_eq!(s_deny, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn round8_p2_fixes_fail_closed_and_bounds_checked() {
    let srv = FixtureServer::start("r9-p2").await;
    seed_account(&srv.state, "acc-r9-p2", "tb.1.mod", "测试吧主").await;

    // R8-P2-02: 目标 fid == 0 必须 fail-closed 拒绝归属核实
    let acc = srv
        .state
        .store
        .get_account_with_secrets("acc-r9-p2")
        .await
        .unwrap()
        .unwrap();
    let res = srv
        .state
        .verify_bump_target_ownership(&acc, 0, 123456)
        .await;
    assert!(res.is_err(), "fid=0 必须拒绝归属校验");

    // R8-P2-01 + create_thread_bump u32::try_from 越界拒绝
    let exec = tieba_prime::state::ServerAssistantExecutor::new(srv.state.clone());
    let exec_err = tieba_prime_engine::assistant::AssistantToolExecutor::execute(
        &exec,
        "create_thread_bump",
        json!({
            "fid": 1001,
            "tid": 123456,
            "messages": ["测试内容"],
            "interval_hours": u64::MAX,
        }),
    )
    .await;
    assert!(exec_err.is_err(), "超大 interval_hours 必须返回明确错误");
    assert!(
        exec_err.unwrap_err().to_string().contains("超出允许范围"),
        "错误信息必须明确说明越界"
    );
}

#[tokio::test]
async fn wave1d_personalized_feed_and_me_profile_endpoints() {
    let srv = FixtureServer::start("r9-wave1d-feed").await;

    let (status, body) = srv
        .req(
            Method::GET,
            "/api/feed/personalized?load_type=1&pn=1&rn=5",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let data = &body["data"];
    assert_eq!(data["page"], 1);
    assert_eq!(data["has_more"], true);
    let items = data["items"].as_array().expect("items array");
    assert_eq!(items.len(), 5);
    for it in items {
        assert!(it["tid"].as_i64().unwrap_or(0) > 0);
        assert!(!it["fname"].as_str().unwrap_or("").is_empty());
        assert!(!it["title"].as_str().unwrap_or("").is_empty());
        assert!(!it["author_avatar"].as_str().unwrap_or("").is_empty());
        assert!(it["images"].as_array().map(|a| a.len()).unwrap_or(0) <= 3);
    }

    // 加载更多分页
    let (status2, body2) = srv
        .req(
            Method::GET,
            "/api/feed/personalized?load_type=2&pn=2&rn=5",
            None,
        )
        .await;
    assert_eq!(status2, StatusCode::OK);
    assert_eq!(body2["data"]["page"], 2);
    assert_eq!(body2["data"]["has_more"], false);
    assert_eq!(body2["data"]["items"].as_array().unwrap().len(), 3);

    // 强制刷新（绕过 20 秒缓存）
    let (status3, body3) = srv
        .req(
            Method::GET,
            "/api/feed/personalized?load_type=1&pn=1&rn=5&refresh=true",
            None,
        )
        .await;
    assert_eq!(status3, StatusCode::OK);
    assert_eq!(body3["data"]["items"].as_array().unwrap().len(), 5);

    // 个人中心 /api/me/profile 轻量资料卡
    let (st_me, body_me) = srv.req(Method::GET, "/api/me/profile", None).await;
    assert_eq!(st_me, StatusCode::OK);
    assert!(body_me["ok"].as_bool().unwrap_or(false));
    if !body_me["data"].is_null() {
        assert!(body_me["data"]["intro"].is_string());
        assert!(body_me["data"]["like_forum_num"].is_number());
        assert!(body_me["data"]["is_svip"].is_boolean());
    }
}

#[tokio::test]
async fn wave1d_message_snapshots_preserve_deleted_and_vanished_replies() {
    use tieba_prime_domain::{TiebaMessageItem, TiebaMessagePage};

    let srv = FixtureServer::start("r9-wave1d-msg-snap").await;
    let store = &srv.state.store;
    let acc_id = "acc_test_snap";

    let make_item = |pid: i64, title: &str, content: &str, quote: &str, ts: i64| TiebaMessageItem {
        id: format!("reply:900:{pid}"),
        kind: "reply".into(),
        forum_id: 1001,
        forum_name: "摄影".into(),
        thread_id: 900,
        post_id: pid,
        cid: None,
        floor: Some(2),
        title: title.into(),
        content: content.into(),
        quote_content: quote.into(),
        quote_author: "楼主".into(),
        author_name: "张三".into(),
        author_portrait: "tb.1.zs".into(),
        author_avatar: String::new(),
        is_floor: true,
        created_at: ts,
        preserved_deleted: false,
        preserved_thread_deleted: false,
        preserved_at: None,
    };

    // 场景 1：正常首次抓取落库
    let page1 = TiebaMessagePage {
        items: vec![
            make_item(101, "原帖标题A", "真实回复原文A", "被引用原话A", 1_700_000_200),
            make_item(102, "原帖标题B", "真实回复原文B", "被引用原话B", 1_700_000_100),
        ],
        page: 1,
        has_more: false,
        fetched_at: 1_700_000_250,
    };
    let res1 = store
        .preserve_message_page(acc_id, "replyme", 1, page1)
        .await
        .unwrap();
    assert_eq!(res1.items.len(), 2);
    assert!(!res1.items[0].preserved_deleted);
    assert!(!res1.items[0].preserved_thread_deleted);

    // 场景 2：101 上游变为 [原回复已删除] + 标题变 抱歉，此贴已被屏蔽或删除
    // 场景 3：102 从上游彻底消失
    // 场景 4：103 首次出现就已是 [原回复已删除]（必须诚实标 preserved_deleted = false）
    let page2 = TiebaMessagePage {
        items: vec![
            make_item(
                101,
                "抱歉，此贴已被屏蔽或删除",
                "[原回复已删除]",
                "此贴已被屏蔽或删除",
                1_700_000_200,
            ),
            make_item(103, "原帖标题C", "[原回复已删除]", "", 1_700_000_300),
        ],
        page: 1,
        has_more: false,
        fetched_at: 1_700_000_350,
    };
    let res2 = store
        .preserve_message_page(acc_id, "replyme", 1, page2)
        .await
        .unwrap();
    assert_eq!(res2.items.len(), 3, "102 消失后必须自动合并保底");

    // 排序为 created_at DESC: 103 -> 101 -> 102
    assert_eq!(res2.items[0].post_id, 103);
    assert_eq!(res2.items[0].content, "[原回复已删除]");
    assert!(
        !res2.items[0].preserved_deleted,
        "首次入库即已删不得虚标 preserved_deleted"
    );

    assert_eq!(res2.items[1].post_id, 101);
    assert_eq!(res2.items[1].content, "真实回复原文A");
    assert_eq!(res2.items[1].title, "原帖标题A");
    assert_eq!(res2.items[1].quote_content, "被引用原话A");
    assert!(res2.items[1].preserved_deleted);
    assert!(res2.items[1].preserved_thread_deleted);
    assert!(res2.items[1].preserved_at.is_some());

    assert_eq!(res2.items[2].post_id, 102);
    assert_eq!(res2.items[2].content, "真实回复原文B");
    assert!(res2.items[2].preserved_deleted);
    assert!(res2.items[2].preserved_at.is_some());

    // 二次验证（R9-P1-04 偶发空响应保护）：上游返回空数组时，绝不把本地未删快照误标为 upstream_deleted = 1
    let page3 = TiebaMessagePage {
        items: vec![],
        page: 1,
        has_more: false,
        fetched_at: 1_700_000_400,
    };
    let res3 = store
        .preserve_message_page(acc_id, "replyme", 1, page3)
        .await
        .unwrap();
    assert!(res3.items.is_empty(), "偶发空响应不应凭空回填伪删除条目");
    let snaps_after_empty = store
        .load_recent_message_snapshots(acc_id, "replyme", 10)
        .await
        .unwrap();
    assert_eq!(snaps_after_empty.len(), 3);
    let snap_103 = snaps_after_empty
        .iter()
        .find(|s| s.pid == 103)
        .expect("103 snapshot should remain");
    assert!(
        !snap_103.upstream_deleted,
        "偶发空响应绝不能将快照误标为 upstream_deleted = 1"
    );

    // 三次验证（窗口外陈年记录不污染第 1 页 + R9-P2-03 纯空文字不误判删除）
    let stale_old_ts = 1_700_000_300 - 45 * 24 * 3600;
    let stale_item = make_item(99, "陈年旧帖", "很久之前的回复", "", stale_old_ts);
    let empty_img_item = make_item(104, "纯图帖", "", "", 1_700_000_320);
    store
        .preserve_message_page(
            acc_id,
            "replyme",
            1,
            TiebaMessagePage {
                items: vec![stale_item],
                page: 1,
                has_more: false,
                fetched_at: stale_old_ts + 10,
            },
        )
        .await
        .unwrap();
    let page4 = TiebaMessagePage {
        items: vec![empty_img_item],
        page: 1,
        has_more: true,
        fetched_at: 1_700_000_500,
    };
    let res4 = store
        .preserve_message_page(acc_id, "replyme", 1, page4)
        .await
        .unwrap();
    assert!(
        res4.items.iter().all(|i| i.post_id != 99),
        "窗口外陈年记录绝不能污染第 1 页"
    );
    let kept_104 = res4.items.iter().find(|i| i.post_id == 104).unwrap();
    assert!(
        !kept_104.preserved_deleted,
        "首次出现的纯空内容回复不应误判为已删除"
    );
}

#[tokio::test]
async fn round9_unknown_account_returns_404_and_no_account_pm_returns_400() {
    let srv = FixtureServer::start("r9-acct-err").await;
    // 清空夹具自动种入的默认账号，构造真实“未登录任何账号”场景
    for acc in srv.state.store.list_accounts().await.unwrap() {
        srv.state.store.delete_account(&acc.id).await.unwrap();
    }

    // 未配置任何账号时调用发私信：返回 400（绝不返回误导性 401）
    let (s_no_acc, b_no_acc) = srv
        .req(
            Method::POST,
            "/api/messages/private/send",
            Some(json!({ "chat_uid": 12345, "content": "测试私信" })),
        )
        .await;
    assert_eq!(s_no_acc, StatusCode::BAD_REQUEST, "body={b_no_acc}");
    assert_eq!(b_no_acc["code"], "not_logged_in");

    // 显式传入不存在的 account_id：返回 404 account_not_found
    let (s_unknown, b_unknown) = srv
        .req(
            Method::GET,
            "/api/sign/forums?account_id=does-not-exist",
            None,
        )
        .await;
    assert_eq!(s_unknown, StatusCode::NOT_FOUND, "body={b_unknown}");
    assert_eq!(b_unknown["code"], "account_not_found");
}

#[tokio::test]
async fn hot_topics_and_detail_routes_return_rich_content() {
    let srv = FixtureServer::start("r9-hot").await;
    let (status, body) = srv.req(Method::GET, "/api/hot-topics", None).await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let topics = body["data"].as_array().unwrap().clone();
    assert_eq!(topics.len(), 8);
    for topic in &topics {
        let id = topic["topic_id"].as_i64().unwrap();
        let path = format!("/api/hot-topics/detail?topic_id={id}&page=1");
        let (status, body) = srv.req(Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["data"]["topic"]["topic_name"], topic["topic_name"]);
        assert!(!body["data"]["threads"].as_array().unwrap().is_empty());
        assert!(!body["data"]["related_forums"].as_array().unwrap().is_empty());
    }
    let (status, _) = srv.req(Method::GET, "/api/hot-topics/detail", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn personalized_feed_is_enriched_from_local_forums_only() {
    let srv = FixtureServer::start("r9-feed-enrich").await;
    seed_account(&srv.state, "acc-feed", "tb.1.mod", "测试吧主").await;
    let mut forum = srv.state.store.list_forums().await.unwrap().remove(0);
    for (fid, owner) in [(1006, Some("acc-feed")), (1007, None)] {
        forum.fid = fid;
        forum.fname = format!("本地吧{fid}");
        forum.managed_by_account_id = owner.map(str::to_string);
        srv.state.store.upsert_forum(&forum).await.unwrap();
    }
    let path = "/api/feed/personalized?account_id=acc-feed";
    let followed = |body: &Value, fid: i64| {
        let items = body["data"]["items"].as_array().unwrap();
        let item = items.iter().find(|i| i["fid"] == fid).unwrap();
        item["is_forum_followed"].as_bool().unwrap()
    };
    let (status, body) = srv.req(Method::GET, path, None).await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert!(followed(&body, 1006), "该账号同步过的关注吧应标记为已关注");
    assert!(!followed(&body, 1007), "仅浏览过的吧不得误标为已关注");
    let items = body["data"]["items"].as_array().unwrap();
    assert!(items.iter().all(|i| !i["forum_avatar"].as_str().unwrap().is_empty()));
    assert!(items.iter().any(|i| i["hot_topic_id"].as_i64().unwrap() > 0));
}

#[tokio::test]
async fn hot_read_cache_serves_repeat_views_and_drops_after_changes() {
    let srv = FixtureServer::start("r9-hot-cache").await;
    seed_account(&srv.state, "acc-hot", "tb.1.mod", "测试吧主").await;
    let path = "/api/threads/3001?account_id=acc-hot";
    let post_count = |body: &Value| body["data"]["posts"].as_array().unwrap().len();
    let misses = || srv.state.read_cache.stats().misses;

    let (status, first) = srv.req(Method::GET, path, None).await;
    assert_eq!(status, StatusCode::OK, "body={first}");
    let baseline = misses();
    // 清掉下层缓存后仍能返回，说明命中的是热读缓存
    srv.state.read_cache.refresh_thread(3001);
    let (_, again) = srv.req(Method::GET, path, None).await;
    assert_eq!(first, again);
    assert_eq!(misses(), baseline, "重复点楼不应再次读取贴吧");

    let (_, forced) = srv
        .req(Method::GET, &format!("{path}&force_refresh=true"), None)
        .await;
    assert_eq!(post_count(&forced), post_count(&first));
    assert_eq!(misses(), baseline + 1, "手动刷新必须绕过缓存");

    let (status, body) = srv
        .req(
            Method::POST,
            "/api/threads/3001/reply",
            Some(json!({ "account_id": "acc-hot", "fid": 1001, "content": "回帖后立即可见" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let (_, after) = srv.req(Method::GET, path, None).await;
    assert_eq!(post_count(&after), post_count(&first) + 1, "回帖后缓存必须失效");

    // 修改浏览设置（用户备注）同样要让已处理好的结果作废
    let stamp = srv.state.hot_read_stamp();
    let (status, _) = srv
        .req(Method::PUT, "/api/users/tb.1.luna/note", Some(json!({ "alias": "备注" })))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(stamp, srv.state.hot_read_stamp());

    // 浏览历史由后台写入，稍候即可查到
    for attempt in 0.. {
        let history = srv.state.store.list_read_history(10).await.unwrap();
        if history.iter().any(|h| h.tid == 3001) {
            break;
        }
        assert!(attempt < 100, "浏览历史未写入");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}
