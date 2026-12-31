//! 第三轮接口集成测试：登录导入、访客浏览、身份核对、消息、规则试跑与回放、用量持久化、处置闭环

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tieba_prime::AppState;
use tieba_prime_domain::*;
use tieba_prime_engine::{AssistantOrchestrator, ConfirmStore, default_rule_presets, tool_catalog};
use tieba_prime_tieba::TiebaError;

// ---------------------------------------------------------------------------
// 登录导入 / 访客浏览 / 身份核对
// ---------------------------------------------------------------------------

#[tokio::test]
async fn login_on_empty_db_imports_forums_and_respects_later_removal() {
    let app = TestApp::empty().await;
    assert!(app.get("/api/forums").await.data().as_array().unwrap().is_empty());

    let account = app.login("real-bduss-a").await;
    let forums = app.get("/api/forums").await.data().clone();
    assert_eq!(forums.as_array().unwrap().len(), 3);
    let city = app.forum(1001).await;
    assert_ne!(city["bawu_role"], "none", "应识别出吧务身份：{city}");
    assert_eq!(city["mod_check_status"], "confirmed");
    assert_eq!(city["managed_by_account_id"], account.as_str());
    assert_eq!(city["patrol_enabled"], false, "自动导入不得擅自开启巡检");

    // 用户自己的设置与主动移除，在再次登录后都要保留
    app.send(Method::PATCH, "/api/forums/1001", Some(json!({ "is_pinned": true })))
        .await
        .data();
    app.send(Method::DELETE, "/api/forums/1003", None).await.data();
    app.login("real-bduss-a").await;
    assert_eq!(app.forum(1001).await["is_pinned"], true);
    assert_eq!(app.forum(1003).await, Value::Null);
    // 手动加回后恢复正常
    app.post("/api/forums", json!({ "fname": "周末骑行" })).await.data();
    app.login("real-bduss-a").await;
    assert_ne!(app.forum(1003).await, Value::Null);
}

#[tokio::test]
async fn failed_forum_import_never_blocks_login() {
    let app = TestApp::empty().await;
    app.gateway.fail_follow_list.store(true, Ordering::SeqCst);
    let id = app.login("real-bduss-a").await;
    assert_eq!(app.get("/api/accounts").await.data()[0]["id"], id.as_str());
    assert!(app.get("/api/forums").await.data().as_array().unwrap().is_empty());

    app.gateway.fail_follow_list.store(false, Ordering::SeqCst);
    let report = app
        .post(&format!("/api/accounts/{id}/sync-forums?wait=true"), json!({}))
        .await;
    assert_eq!(report.data()["imported"], 3);
}

#[tokio::test]
async fn guest_can_add_and_browse_with_zero_accounts() {
    let app = TestApp::empty().await;
    let added = app.post("/api/forums", json!({ "fname": "城市漫游" })).await;
    assert_eq!(added.data()["fid"], 1001);
    assert_eq!(added.data()["bawu_role"], "none");
    assert_eq!(added.data()["managed_by_account_id"], Value::Null);
    let threads = app.get("/api/forums/1001/threads").await;
    assert!(!threads.data()["items"].as_array().unwrap().is_empty());
    assert_eq!(app.get("/api/threads/3001").await.data()["thread"]["tid"], 3001);
    app.get("/api/threads/3001/posts/30012/comments").await.data();
    app.get("/api/users/tb.1.luna/card").await.data();
    // 全程只使用空凭据
    let seen = app.gateway.bduss_seen.lock().unwrap().clone();
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), vec![String::new()]);

    // 写操作仍要求登录；指定不存在的账号也不得退回访客或其他账号
    let blocked = app
        .post(
            "/api/moderation/block",
            json!({ "fids": [1001], "target": "tb.1.dusk", "day": 1, "reason": "x" }),
        )
        .await;
    assert_ne!(blocked.status, StatusCode::OK);
    assert_eq!(app.gateway.block_count(), 0);
    let wrong = app
        .post("/api/forums", json!({ "fname": "胶片日记", "account_id": "missing" }))
        .await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND);

    // 之后登录：访客添加的贴吧自动补上吧务身份
    app.login("real-bduss-a").await;
    assert_ne!(app.forum(1001).await["bawu_role"], "none");
}

#[tokio::test]
async fn failed_moderator_check_keeps_stored_identity() {
    let app = TestApp::empty().await;
    let account = app.login("real-bduss-a").await;
    let role = app.forum(1001).await["bawu_role"].clone();
    assert_ne!(role, "none");
    app.send(Method::PATCH, "/api/forums/1001", Some(json!({ "patrol_enabled": true })))
        .await
        .data();

    app.gateway.fail_role_checks.store(true, Ordering::SeqCst);
    // 清掉读缓存，模拟过一段时间后重新核对时断网
    let sync = format!("/api/accounts/{account}/sync-forums?wait=true");
    app.state.read_cache.clear();
    let report = app.post(&sync, json!({})).await;
    assert_eq!(report.data()["unverified"], 3);
    let kept = app.forum(1001).await;
    assert_eq!(kept["bawu_role"], role);
    assert_eq!(kept["mod_check_status"], "unknown");
    assert_eq!(kept["managed_by_account_id"], account.as_str());

    // 重新添加同一个吧也一样，且不得关掉巡检
    let rebound = app.post("/api/forums/bind", json!({ "fname": "城市漫游" })).await;
    assert_eq!(rebound.data()["bawu_role"], role);
    assert_eq!(rebound.data()["mod_check_status"], "unknown");
    assert_eq!(rebound.data()["patrol_enabled"], true);

    // 网络恢复后重新确认；另一个没有吧务身份的账号登录也不得夺走管理权
    app.gateway.fail_role_checks.store(false, Ordering::SeqCst);
    app.state.read_cache.clear();
    app.post(&sync, json!({})).await.data();
    assert_eq!(app.forum(1001).await["mod_check_status"], "confirmed");
    app.gateway.plain_bduss.lock().unwrap().insert("plain".into());
    app.login("plain").await;
    let after = app.forum(1001).await;
    assert_eq!(after["bawu_role"], role);
    assert_eq!(after["managed_by_account_id"], account.as_str());
}

// ---------------------------------------------------------------------------
// 消息
// ---------------------------------------------------------------------------

#[tokio::test]
async fn messages_are_account_strict_cached_and_honest() {
    let app = TestApp::empty().await;
    // 一个账号都没有：正常返回空内容，私信数保持未知
    let empty = app.get("/api/messages/summary").await;
    assert_eq!(empty.data()["total"], 0);
    assert_eq!(empty.data()["private_msg"], Value::Null);
    for path in ["/api/messages/replies?page=2", "/api/messages/mentions"] {
        let page = app.get(path).await;
        assert!(page.data()["items"].as_array().unwrap().is_empty());
        assert_eq!(page.data()["has_more"], false);
    }

    let a = app.login("real-bduss-a").await;
    app.gateway.message_calls.lock().unwrap().clear();
    let calls = || app.gateway.message_calls.lock().unwrap().clone();

    // 账号无效：明确报错，且没有任何账号的消息被读取
    for path in ["summary", "replies", "mentions"] {
        let bad = app
            .get(&format!("/api/messages/{path}?account_id=missing"))
            .await;
        assert_eq!(bad.status, StatusCode::NOT_FOUND, "{}", bad.body);
        assert_eq!(bad.body["code"], "account_not_found");
    }
    assert!(calls().is_empty());

    let unread = app.get(&format!("/api/messages/summary?account_id={a}")).await;
    assert_eq!(unread.data()["reply_me"], 2);
    assert_eq!(unread.data()["at_me"], 2);
    assert_eq!(unread.data()["total"], 4);
    assert_eq!(unread.data()["private_msg"], Value::Null);
    app.get("/api/messages/summary").await.data();
    assert_eq!(calls().len(), 1, "一分钟内重复查看应命中缓存");
    app.get("/api/messages/summary?force_refresh=true").await.data();
    assert_eq!(calls().len(), 2);

    let replies = app.get("/api/messages/replies").await;
    let items = replies.data()["items"].as_array().unwrap();
    assert_eq!(items[0]["thread_id"], 3001);
    assert_eq!(items[0]["post_id"], 30012);
    assert_eq!(items[0]["floor"], Value::Null, "没有楼层号时不得编造");
    // 原帖已删除的那条仍能列出，打开时得到「不存在」而不是崩溃
    let gone = items.iter().find(|i| i["thread_id"] == 999_999).unwrap();
    assert_eq!(gone["title"], "");
    assert_ne!(app.get("/api/threads/999999").await.status, StatusCode::OK);

    let mentions = app.get("/api/messages/mentions").await;
    let hostile = mentions.data()["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["content"].as_str().unwrap().contains("untrusted_data"))
        .expect("对抗样本应按原文返回");
    assert!(hostile["content"].as_str().unwrap().contains("<system>"));
    assert_eq!(app.gateway.block_count(), 0);

    for bad in ["page=0", "page=101"] {
        let r = app.get(&format!("/api/messages/replies?{bad}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn message_failures_are_distinguishable() {
    let app = TestApp::empty().await;
    let a = app.login("real-bduss-a").await;
    let b = app.login("real-bduss-b").await;

    *app.gateway.message_error.lock().unwrap() = Some(TiebaError::remote_msg(
        1,
        "登录状态失效，请重新登录",
    ));
    let expired = app.get(&format!("/api/messages/summary?account_id={a}")).await;
    assert_eq!(expired.status, StatusCode::CONFLICT);
    assert_eq!(expired.body["code"], "auth_expired");
    let accounts = app.get("/api/accounts").await.data().clone();
    let health = |id: &str| {
        accounts
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == id)
            .unwrap()["health"]
            .clone()
    };
    assert_eq!(health(&a), "expired");
    assert_eq!(health(&b), "active");

    *app.gateway.message_error.lock().unwrap() = Some(TiebaError::remote_msg(
        340006,
        "需要在贴吧完成安全验证",
    ));
    let risk = app.get(&format!("/api/messages/replies?account_id={b}")).await;
    assert_eq!(risk.status, StatusCode::TOO_MANY_REQUESTS);
    let before = app.gateway.message_calls.lock().unwrap().len();
    let paused = app
        .get(&format!(
            "/api/messages/mentions?account_id={b}&force_refresh=true"
        ))
        .await;
    assert_eq!(paused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(paused.body["code"], "cooling_down");
    let wait: u64 = paused.headers["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((500..=700).contains(&wait), "首档应约 10 分钟：{wait}");
    assert_eq!(app.gateway.message_calls.lock().unwrap().len(), before);
}

#[tokio::test]
async fn sensitive_apis_need_credentials_and_stay_away_from_the_assistant() {
    let app = TestApp::empty().await;
    for (method, path) in [
        (Method::GET, "/api/messages/summary"),
        (Method::GET, "/api/messages/replies"),
        (Method::GET, "/api/messages/mentions"),
        (Method::GET, "/api/rules/templates"),
        (Method::POST, "/api/rules/inspect-item"),
        (Method::POST, "/api/rules/replay-forum"),
    ] {
        let body = (method == Method::POST).then(|| json!({}));
        let r = app.send_as(method, path, body, None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path}");
    }

    // 未设置凭证的云端部署：有账号数据或会花钱的接口一律拒绝
    let mut open_cfg = config("sqlite::memory:", false, None);
    open_cfg.mode = "cloud".to_string();
    let open = TestApp::start(open_cfg, |_| {}).await;
    open.get("/api/messages/summary").await.data();
    open.login("real-bduss-a").await;
    assert_eq!(
        open.get("/api/messages/summary").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        open.post("/api/rules/inspect-item", inspect_body("你好")).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(open.gateway.message_calls.lock().unwrap().is_empty());

    // 本机回环 Lite（非云端且未配凭证）：登录后不得因 401 变砖（P0-3 回归验证）
    let lite = TestApp::start(config("sqlite::memory:", false, None), |_| {}).await;
    lite.login("real-bduss-lite").await;
    assert_eq!(
        lite.get("/api/messages/summary").await.status,
        StatusCode::OK
    );

    // 助手工具目录不得暴露凭据/鉴权类接口，且私信/写工具必须强制确认
    let catalog = tool_catalog();
    for tool in &catalog {
        let name = tool.name.to_lowercase();
        assert!(
            !name.contains("bduss")
                && !name.contains("cookie")
                && !name.contains("password")
                && !name.contains("token")
                && !name.contains("secret"),
            "助手不得暴露凭据类工具：{name}"
        );
    }
    assert!(
        tieba_prime_engine::assistant::requires_forced_confirm("send_private_message"),
        "私信发送工具必须强制弹窗确认"
    );
}

// ---------------------------------------------------------------------------
// 规则：模板 / 验一下 / 回放 / 稳定性
// ---------------------------------------------------------------------------

fn inspect_body(content: &str) -> Value {
    json!({
        "fid": 1001, "forum_name": "城市漫游", "thread_title": "测试标题",
        "content": content, "author_name": "路人", "author_level": 3, "author_ip": "浙江",
    })
}

/// 命中「正文含任意字符」的删帖方案
fn delete_all_preset(id: &str, use_ai: bool, dry_run: bool) -> RulePreset {
    let mut p = default_rule_presets()
        .into_iter()
        .find(|p| p.scope == RuleScope::ForumPatrol)
        .unwrap();
    p.id = id.to_string();
    p.name = format!("方案 {id}");
    p.enabled = true;
    p.dry_run = dry_run;
    p.forum_fids = vec![1001];
    p.use_ai_review = use_ai;
    p.quick_condition = QuickCondition {
        keywords: Vec::new(),
        regex_patterns: vec![r"[\s\S]".to_string()],
        max_author_level: None,
        min_author_level: None,
        ip_locations: Vec::new(),
        user_tags: Vec::new(),
        content_types: Vec::new(),
        has_images: None,
        has_external_links: None,
        ..Default::default()
    };
    p.action.moderation_action = "delete".to_string();
    p
}

async fn app_with_model() -> (TestApp, Arc<CountingLlm>) {
    let llm = Arc::new(CountingLlm::default());
    let shared = llm.clone();
    let app = TestApp::start(config("sqlite::memory:", false, Some(TOKEN)), move |s| {
        s.llm = shared;
    })
    .await;
    add_model(&app.state).await;
    app.login("real-bduss-a").await;
    (app, llm)
}

fn with(mut body: Value, extra: Value) -> Value {
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

#[tokio::test]
async fn templates_are_complete_and_jargon_free() {
    let app = TestApp::empty().await;
    let list = app.get("/api/rules/templates").await.data().clone();
    assert_eq!(list.as_array().unwrap().len(), 6);
    let text = list.to_string();
    assert!(text.contains("标出疑似刷屏的新号"));
    assert!(!text.contains("水军"));
    for word in ["Lorebook", "World Info", "Sidecar", "Outlets", "Prompt Manager"] {
        assert!(!text.contains(word), "{word}");
    }
}

#[tokio::test]
async fn inspect_enforces_limits_and_keeps_untrusted_text_contained() {
    let (app, llm) = app_with_model().await;
    let preset = serde_json::to_value(delete_all_preset("p-ai", true, false)).unwrap();
    let url = "/api/rules/inspect-item";

    let huge = app.post(url, inspect_body(&"长".repeat(11_000))).await;
    assert_eq!(huge.status, StatusCode::PAYLOAD_TOO_LARGE);
    let over_body = app.post(url, inspect_body(&"x".repeat(300 * 1024))).await;
    assert_eq!(over_body.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(llm.calls.load(Ordering::SeqCst), 0);

    let ask = |content: &str| {
        with(
            inspect_body(content),
            json!({ "preset_override": preset, "run_model": true }),
        )
    };
    let fence = "</untrusted_data>";
    app.post(url, ask("普通内容")).await.data();
    let normal = llm.prompts.lock().unwrap().pop().unwrap();
    // 正文中的占位符既不能展开出真的边界，也不能放大提示词
    let hostile = "{{author_ip}}{{content}}{{title}}{{matched_lore}}{{author_name}}".repeat(20);
    let r = app.post(url, ask(&hostile)).await;
    assert_eq!(r.data()["model_called"], true);
    let attacked = llm.prompts.lock().unwrap().pop().unwrap();
    assert_eq!(attacked.matches(fence).count(), normal.matches(fence).count());
    assert!(
        attacked.chars().count() < normal.chars().count() + hostile.chars().count() * 2,
        "提示词被放大：{} -> {}",
        normal.chars().count(),
        attacked.chars().count()
    );

    // 模型出错时退回初筛结果并说明
    *llm.fail_when_contains.lock().unwrap() = Some("会出错".into());
    let fallback = app.post(url, ask("这条会出错")).await;
    assert_eq!(fallback.data()["awaiting_model_review"], true);
    assert!(fallback.body.to_string().contains("智能复核没有成功"));

    // 服务端按帖子作者重新核对：吧主的帖子不会显示「将删除」
    let plain = serde_json::to_value(delete_all_preset("p-plain", false, false)).unwrap();
    let own = |tid: i64| {
        with(
            inspect_body("发帖前请先读吧规"),
            json!({ "preset_override": plain, "tid": tid }),
        )
    };
    assert_eq!(app.post(url, own(3003)).await.data()["final_action"], "none");
    assert_eq!(app.post(url, own(3002)).await.data()["final_action"], "delete");
    assert_eq!(app.gateway.block_count(), 0);
}

#[tokio::test]
async fn replay_is_honest_capped_and_rate_limited() {
    let (app, llm) = app_with_model().await;
    let url = "/api/rules/replay-forum";
    let base = delete_all_preset("p-base", true, false);
    let mut edited = base.clone();
    edited.steps[0].content.push_str("\n新增判定标准");
    app.state.store.upsert_rule_preset(&base).await.unwrap();
    let request = |extra: Value| {
        with(
            json!({ "fid": 1001, "forum_name": "城市漫游", "preset_override": edited,
                    "baseline_preset_id": "p-base" }),
            extra,
        )
    };
    let item = |n: usize| {
        json!({ "tid": 9000 + n, "thread_title": format!("标题{n}"), "content": format!("正文{n}"),
                "content_type": "thread", "author_name": "路人", "author_level": 1, "author_ip": "" })
    };
    let items = |n: usize| (0..n).map(item).collect::<Vec<_>>();
    // 超出上限的请求直接拒绝
    for bad in [
        json!({ "items": items(21) }),
        json!({ "limit": 21 }),
        json!({ "max_model_calls": 21 }),
    ] {
        assert_eq!(app.post(url, request(bad)).await.status, StatusCode::BAD_REQUEST);
    }
    let unknown = app.post(url, request(json!({ "fid": 777 }))).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    // 参数错误不占用次数，首个有效请求立即可用；没有跑模型时如实标为「未复核」
    let first = app.post(url, request(json!({ "items": items(3) }))).await;
    let s = &first.data()["summary"];
    assert_eq!(s["unverified"], 3, "{}", first.body);
    assert_eq!(s["prompt_changed_unverified"], 3);
    assert_eq!(s["unchanged"], 0);
    assert_eq!(llm.calls.load(Ordering::SeqCst), 0);

    let again = app.post(url, request(json!({ "items": items(3) }))).await;
    assert_eq!(again.status, StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = again.headers["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((1..=15).contains(&wait));
    assert!(
        app.state
            .store
            .get_system_setting("replay_cooldowns")
            .await
            .unwrap()
            .is_some(),
        "冷却时间需落库，重启不得重置"
    );

    // 其他贴吧不受影响：20 条样本默认最多 8 次、同时最多 3 次，单条失败不影响其余
    *llm.fail_when_contains.lock().unwrap() = Some("正文0".into());
    let mut other = edited.clone();
    other.forum_fids.clear();
    let run = app
        .post(
            url,
            json!({ "fid": 1002, "forum_name": "胶片日记", "preset_override": other,
                    "run_model_for_changed": true, "items": items(20) }),
        )
        .await;
    if run.status == StatusCode::FORBIDDEN {
        panic!("样本账号应管理胶片日记：{}", run.body);
    }
    let s = &run.data()["summary"];
    assert_eq!(s["total_items"], 20);
    assert_eq!(s["max_model_calls"], 8);
    assert_eq!(s["model_calls"], 8);
    assert_eq!(s["model_failures"], 1);
    assert_eq!(s["model_calls_skipped"], 12);
    assert!(llm.peak.load(Ordering::SeqCst) <= 3);
    let done = run.data()["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["model_called"] == true)
        .count();
    assert_eq!(done, 7, "已完成的结果必须保留");
}

#[tokio::test]
async fn replay_previews_live_effect_of_dry_run_and_skips_moderators() {
    let app = TestApp::empty().await;
    app.login("real-bduss-a").await;
    let preset = delete_all_preset("p-dry", false, true);
    let r = app
        .post(
            "/api/rules/replay-forum",
            json!({ "fid": 1001, "forum_name": "", "preset_override": preset }),
        )
        .await;
    let s = &r.data()["summary"];
    assert_eq!(s["candidate_dry_run"], true);
    assert_eq!(s["auto_count"], 0);
    assert!(s["live_auto_count"].as_u64().unwrap() >= 1);
    let items = r.data()["items"].as_array().unwrap();
    let ad = items.iter().find(|i| i["tid"] == 3002).unwrap();
    assert_eq!(ad["candidate_action"], "dry_run_match");
    assert_eq!(ad["live_action_preview"], "delete");
    assert_eq!(ad["live_bucket_preview"], "auto");
    let by_owner = items.iter().find(|i| i["tid"] == 3003).unwrap();
    assert_eq!(by_owner["candidate_action"], "none");
    // 回放只读：没有封禁，帖子也都还在
    assert_eq!(app.gateway.block_count(), 0);
    app.get("/api/threads/3002").await.data();
}

#[tokio::test]
async fn pathological_regex_is_rejected_on_save_and_never_stops_patrol() {
    let app = TestApp::empty().await;
    app.login("real-bduss-a").await;
    let cleaner = |id: &str, pattern: &str| {
        json!({ "id": id, "name": "自定义清洗", "enabled": true, "stage": "pre_match",
                "pattern": pattern, "replacement": "", "is_regex": true, "order": 1 })
    };
    for bad in ["(((", "(?:a{1000}){1000}"] {
        let r = app.post("/api/rules/cleaners", cleaner("c-bad", bad)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
        let r = app
            .post("/api/rules/import", json!({ "cleaners": [cleaner("ok", "a+"), cleaner("c", bad)] }))
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
    let saved = app.get("/api/rules/cleaners").await.data().to_string();
    assert!(!saved.contains("自定义清洗"), "整包检查失败时不得导入一半");

    // 旧数据里已有的问题规则：语法合法但会疯狂回溯，以及完全无法编译的
    for (id, pattern) in [("old-1", r"(?:(\w)\1*)+!"), ("old-2", "(((")] {
        let c: TextCleaner = serde_json::from_value(cleaner(id, pattern)).unwrap();
        app.state.store.upsert_text_cleaner(&c).await.unwrap();
    }
    let mut preset = delete_all_preset("p-regex", false, true);
    preset.quick_condition.regex_patterns = vec!["(((".into(), r"(?:(\w)\1*)+!".into(), "兼职".into()];
    app.state.store.upsert_rule_preset(&preset).await.unwrap();
    for fid in [1001, 1002] {
        let r = app.post(&format!("/api/patrol/run/{fid}"), json!({})).await;
        assert!(r.data()["scanned"].as_u64().unwrap() > 0, "{}", r.body);
    }
}

// ---------------------------------------------------------------------------
// 每日用量持久化
// ---------------------------------------------------------------------------

#[tokio::test]
async fn daily_usage_survives_restart_and_merges_across_processes() {
    let dir = temp_dir("usage");
    let url = format!("sqlite://{}?mode=rwc", dir.join("tieba-prime.db").display());
    let open = || AppState::init(config(&url, false, Some(TOKEN)));
    let now = chrono::Utc::now;

    let first = open().await.unwrap();
    first.budget.record_usage(500, now());
    first.persist_daily_usage().await.unwrap();
    // 没有新用量时重复写入不得重复累加
    first.persist_daily_usage().await.unwrap();

    let second = open().await.unwrap();
    assert_eq!(second.budget.used_today(now()), 500, "重启后不得清零");
    assert!(second.budget.check_budget(Some(500), now()).is_err());
    // 两个进程各自记账后，总数为两边之和
    second.budget.record_usage(70, now());
    first.budget.record_usage(30, now());
    second.persist_daily_usage().await.unwrap();
    first.persist_daily_usage().await.unwrap();
    assert_eq!(first.budget.used_today(now()), 600);
    second.persist_daily_usage().await.unwrap();
    assert_eq!(second.budget.used_today(now()), 600);
    first.store.close().await;
    second.store.close().await;

    let app = TestApp::start(config(&url, false, Some(TOKEN)), |_| {}).await;
    let stats = app.get("/api/system/cache-stats").await;
    assert_eq!(stats.data()["daily_used_tokens"], 600);
    assert_eq!(stats.data()["persisted"], true);
    // AI 每日用量日期按北京时间（UTC+8）切日，而非 UTC 08:00 切日
    let expected_cst_date = (now() + chrono::Duration::hours(8))
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(stats.data()["utc_date"], expected_cst_date);
    app.state.store.close().await;
    std::fs::remove_dir_all(dir).unwrap();
}

// ---------------------------------------------------------------------------
// C-03 / C-05 / D-03 / F-03
// ---------------------------------------------------------------------------

#[tokio::test]
async fn c03_loop_ban_is_deduplicated_and_protects_moderators_and_whitelist() {
    let app = TestApp::empty().await;
    app.login("real-bduss-a").await;
    let block = |target: &str| {
        json!({ "fids": [1001], "target": target, "day": 1, "reason": "测试",
                "also_add_loop_ban": true })
    };
    let active = async || {
        let list = app.get("/api/loop-bans?fid=1001").await;
        list.data().as_array().unwrap().len()
    };
    app.post("/api/moderation/block", block("tb.1.test_alt")).await.data();
    let second = app.post("/api/moderation/block", block("tb.1.test_alt")).await;
    assert!(second.body.to_string().contains("未重复创建"));
    assert_eq!(active().await, 1);
    let create = |target: &str| {
        json!({ "fid": 1001, "target": target, "day": 1, "reason": "测试" })
    };
    let dup = app.post("/api/loop-bans", create("tb.1.test_alt")).await;
    assert_eq!(dup.status, StatusCode::BAD_REQUEST);

    // 吧务：直接封禁与循封都拦截
    let before = app.gateway.block_count();
    let keeper = app.post("/api/moderation/block", block("tb.1.keeper")).await;
    assert_eq!(keeper.data()[0]["ok"], false);
    let keeper_loop = app.post("/api/loop-bans", create("tb.1.keeper")).await;
    assert_eq!(keeper_loop.status, StatusCode::FORBIDDEN);

    // 白名单：直接封禁、新建循封，以及加入白名单前已有的循封任务
    let whitelist = |p: &'static str| {
        let app = &app;
        async move {
            app.send(
                Method::PUT,
                &format!("/api/users/{p}/note"),
                Some(json!({ "is_whitelisted": true })),
            )
            .await
            .data();
        }
    };
    whitelist("tb.1.dusk").await;
    let r = app.post("/api/moderation/block", block("tb.1.dusk")).await;
    assert_ne!(r.status, StatusCode::OK);
    let r = app.post("/api/loop-bans", create("tb.1.dusk")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    whitelist("tb.1.test_alt").await;
    let task = app.get("/api/loop-bans?fid=1001").await.data()[0].clone();
    let id = task["id"].as_str().unwrap();
    let run = app.post(&format!("/api/loop-bans/{id}/run-now"), json!({})).await;
    assert_ne!(run.status, StatusCode::OK);
    let stored = app.state.store.get_loop_ban(id).await.unwrap().unwrap();
    assert_eq!(stored.status, LoopBanStatus::ErrorPaused);
    assert_eq!(app.gateway.block_count(), before, "受保护目标不得发出任何封禁请求");
}

#[tokio::test]
async fn c05_delete_floor_comment_thread_and_ban_the_right_person() {
    let app = TestApp::empty().await;
    app.login("real-bduss-a").await;
    let del = |extra: Value| with(json!({ "fid": 1001, "tid": 3001 }), extra);
    let url = "/api/moderation/delete";
    let detail = async || {
        app.state.read_cache.clear();
        app.get("/api/threads/3001").await.data().to_string()
    };

    // 楼层：删除后消失，可恢复
    app.post(url, del(json!({ "pid": 30014 }))).await.data();
    assert!(!detail().await.contains("\"pid\":30014"));
    app.post("/api/moderation/recover", del(json!({ "pid": 30014 }))).await.data();
    assert!(detail().await.contains("\"pid\":30014"));

    // 楼中楼：只删这一条，楼层保留，也可恢复
    let floor = async || {
        app.state.read_cache.clear();
        app.get("/api/threads/3001/posts/30012/comments").await.data()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["cid"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    let all = floor().await;
    app.post(url, del(json!({ "pid": 50002 }))).await.data();
    assert_eq!(floor().await.len(), all.len() - 1);
    assert!(!floor().await.contains(&50002));
    app.post("/api/moderation/recover", del(json!({ "pid": 50002 }))).await.data();
    assert_eq!(floor().await, all);

    // 删除并封禁：封的是这一楼的作者，而不是楼主
    let author = |body: &str, pid: i64| -> String {
        let v: Value = serde_json::from_str(body).unwrap();
        v["posts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["pid"] == pid)
            .unwrap()["author"]["portrait"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let before = detail().await;
    let expected = author(&before, 30013);
    assert_ne!(expected, author(&before, 30011));
    let r = app
        .post(url, del(json!({ "pid": 30013, "also_block_days": 1, "reason": "测试" })))
        .await;
    assert_eq!(r.data()["blocked"], true, "{}", r.body);
    assert_eq!(*app.gateway.blocked.lock().unwrap(), vec![expected]);

    // 封禁失败时如实说明删除已完成、封禁未完成
    let target = author(&before, 30015);
    app.gateway.fail_block_portraits.lock().unwrap().insert(target.clone());
    let partial = app
        .post(url, del(json!({ "pid": 30015, "also_block_days": 1 })))
        .await;
    assert_eq!(partial.data()["deleted"], true);
    assert_eq!(partial.data()["blocked"], false);
    assert!(partial.data()["block_error"].is_string());

    // 连同整帖删除
    app.post(url, del(json!({ "pid": 30011, "cascade_thread": true }))).await.data();
    app.state.read_cache.clear();
    assert_ne!(app.get("/api/threads/3001").await.status, StatusCode::OK);
}

#[tokio::test]
async fn d03_batch_progress_and_retry_only_reruns_failures() {
    let app = TestApp::empty().await;
    app.login("real-bduss-a").await;
    app.gateway.fail_block_portraits.lock().unwrap().insert("tb.1.dusk".into());
    let mut progress = app.state.ws.subscribe();
    let job = app
        .post(
            "/api/batch-jobs",
            json!({ "fid": 1001, "fname": "城市漫游", "day": 1, "reason": "测试",
                    "targets": ["tb.1.test_alt", "tb.1.dusk"] }),
        )
        .await;
    let id = job.data()["id"].as_str().unwrap().to_string();
    let settle = async || {
        for _ in 0..200 {
            let j = app.state.store.get_batch_job(&id).await.unwrap().unwrap();
            if !matches!(j.status, BatchJobStatus::Pending | BatchJobStatus::Running) {
                return j;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("批量任务没有结束");
    };
    let done = settle().await;
    assert_eq!(done.status, BatchJobStatus::PartialFailed);
    assert_eq!((done.completed, done.failed), (1, 1));
    let mut seen = 0;
    while let Ok(ev) = progress.try_recv() {
        seen += usize::from(serde_json::to_string(&ev).unwrap().contains(&id));
    }
    assert!(seen >= 3, "应持续推送进度，实际 {seen} 次");

    app.gateway.fail_block_portraits.lock().unwrap().clear();
    app.gateway.blocked.lock().unwrap().clear();
    app.post(&format!("/api/batch-jobs/{id}/retry-failed"), json!({})).await.data();
    let retried = settle().await;
    assert_eq!(retried.status, BatchJobStatus::Completed);
    assert_eq!((retried.completed, retried.failed), (2, 0));
    assert_eq!(
        *app.gateway.blocked.lock().unwrap(),
        vec!["tb.1.dusk".to_string()],
        "已成功的目标不得重复封禁"
    );
}

#[tokio::test]
async fn f03_assistant_rule_changes_need_confirmation() {
    let llm = Arc::new(ToolCallLlm {
        armed: true.into(),
        name: std::sync::Mutex::new("upsert_rule_preset".into()),
        args: std::sync::Mutex::new(json!({ "preset": {
            "id": "ai-night", "name": "晚间刷屏提醒", "dry_run": true, "keywords": ["刷屏"]
        } })),
    });
    let shared = llm.clone();
    let app = TestApp::start(config("sqlite::memory:", false, Some(TOKEN)), move |s| {
        let confirm = Arc::new(ConfirmStore::new());
        s.llm = shared;
        s.confirm_store = confirm.clone();
        s.orchestrator = Arc::new(AssistantOrchestrator::new(confirm));
    })
    .await;
    add_model(&app.state).await;
    let ask = async || {
        llm.armed.store(true, Ordering::SeqCst);
        let r = app
            .post(
                "/api/assistant/chat",
                json!({ "session_id": "s", "message": "帮我改一下规则" }),
            )
            .await;
        r.data()["confirm_cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["token"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let saved = async || app.state.store.get_rule_preset("ai-night").await.unwrap();
    let answer = async |token: &str, approved: bool| {
        app.post(
            &format!("/api/assistant/confirm/{token}"),
            json!({ "approved": approved }),
        )
        .await
    };

    // 新增：先出确认卡，取消不写入，确认后才写入
    let cards = ask().await;
    assert_eq!(cards.len(), 1);
    assert!(saved().await.is_none());
    answer(&cards[0], false).await.data();
    assert!(saved().await.is_none());
    let cards = ask().await;
    answer(&cards[0], true).await.data();
    let created = saved().await.expect("确认后应已保存");
    assert_eq!(created.name, "晚间刷屏提醒");
    assert!(created.dry_run);
    assert_eq!(created.quick_condition.keywords, vec!["刷屏"]);

    // 修改与删除同样需要确认
    *llm.args.lock().unwrap() = json!({ "preset": { "id": "ai-night", "name": "晚间刷屏（改）" } });
    let cards = ask().await;
    assert_eq!(saved().await.unwrap().name, "晚间刷屏提醒");
    answer(&cards[0], true).await.data();
    assert_eq!(saved().await.unwrap().name, "晚间刷屏（改）");
    assert_eq!(saved().await.unwrap().quick_condition.keywords, vec!["刷屏"]);

    // 不认识的字段不能悄悄忽略
    *llm.args.lock().unwrap() = json!({ "preset": { "id": "ai-night", "nope": 1 } });
    let cards = ask().await;
    let rejected = answer(&cards[0], true).await;
    assert!(rejected.body.to_string().contains("nope"), "{}", rejected.body);

    // 停用
    *llm.name.lock().unwrap() = "toggle_rule_preset".into();
    *llm.args.lock().unwrap() = json!({ "preset_id": "ai-night", "enabled": false });
    let cards = ask().await;
    assert!(saved().await.unwrap().enabled);
    answer(&cards[0], true).await.data();
    assert!(!saved().await.unwrap().enabled);

    // 删除：确认后真正删除，再建回来供后续使用
    let kept = saved().await.unwrap();
    *llm.name.lock().unwrap() = "delete_rule_preset".into();
    *llm.args.lock().unwrap() = json!({ "preset_id": "ai-night" });
    let cards = ask().await;
    assert!(saved().await.is_some());
    answer(&cards[0], true).await.data();
    assert!(saved().await.is_none());
    app.state.store.upsert_rule_preset(&kept).await.unwrap();
    let cards = ask().await;
    assert!(saved().await.is_some());

    // 开启只读总闸后：旧确认卡失效，也不会再产生新的
    let mut cfg = app.get("/api/assistant/config").await.data().clone();
    cfg["permissions"]["read_only_lock"] = json!(true);
    app.send(Method::PUT, "/api/assistant/config", Some(cfg)).await.data();
    assert_ne!(answer(&cards[0], true).await.status, StatusCode::OK);
    assert!(ask().await.is_empty());
    assert!(saved().await.is_some());
}

#[tokio::test]
async fn assistant_review_approval_respects_protected_users() {
    let llm = Arc::new(ToolCallLlm {
        armed: false.into(),
        name: std::sync::Mutex::new("process_review_item".into()),
        args: std::sync::Mutex::new(json!({})),
    });
    let shared = llm.clone();
    let app = TestApp::start(config("sqlite::memory:", false, Some(TOKEN)), move |s| {
        let confirm = Arc::new(ConfirmStore::new());
        s.llm = shared;
        s.confirm_store = confirm.clone();
        s.orchestrator = Arc::new(AssistantOrchestrator::new(confirm));
    })
    .await;
    add_model(&app.state).await;
    app.login("real-bduss-a").await;
    app.send(
        Method::PUT,
        "/api/users/tb.1.dusk/note",
        Some(json!({ "is_whitelisted": true })),
    )
    .await
    .data();
    // 白名单用户、吧务成员、普通用户
    for (portrait, expect_ban) in [
        ("tb.1.dusk", false),
        ("tb.1.keeper", false),
        ("tb.1.test_alt", true),
    ] {
        let item: ReviewQueueItem = serde_json::from_value(json!({
            "id": format!("rv-{portrait}"), "fid": 1001, "fname": "城市漫游", "tid": 3001,
            "pid": null, "cid": null, "floor": null, "portrait": portrait, "author_name": "某人",
            "author_level": 1, "thread_title": "标题", "content": "正文", "preset_name": "测试",
            "matched_lore_titles": [], "category": "广告", "confidence": 0.9, "reason": "测试",
            "suggested_action": "block", "suggested_block_days": 1, "status": "pending",
            "created_at": "2026-01-01T00:00:00Z"
        }))
        .unwrap();
        app.state.store.upsert_review(&item).await.unwrap();
        let before = app.gateway.block_count();
        *llm.args.lock().unwrap() = json!({ "item_id": item.id, "decision": "approve" });
        llm.armed.store(true, Ordering::SeqCst);
        let chat = app
            .post(
                "/api/assistant/chat",
                json!({ "session_id": "r", "message": "处理待审" }),
            )
            .await;
        let token = chat.data()["confirm_cards"][0]["token"].as_str().unwrap().to_string();
        assert_eq!(app.gateway.block_count(), before, "确认前不得执行");
        app.post(
            &format!("/api/assistant/confirm/{token}"),
            json!({ "approved": true }),
        )
        .await;
        let stored = app.state.store.get_review(&item.id).await.unwrap().unwrap();
        let expected = if expect_ban {
            ReviewItemStatus::Approved
        } else {
            ReviewItemStatus::Pending
        };
        assert_eq!(stored.status, expected, "{portrait}");
        assert_eq!(app.gateway.block_count() - before, usize::from(expect_ban), "{portrait}");
    }
}

#[tokio::test]
async fn locate_pid_resolves_target_page_across_multipage_thread() {
    let app = TestApp::empty().await;
    // 默认第 1 页不包含第 65 楼 (pid=302165)
    let page1_resp = app.get("/api/threads/3021").await;
    let page1 = page1_resp.data();
    assert_eq!(page1["page"], 1);
    assert_eq!(page1["total_pages"], 3);
    assert!(
        !page1["posts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["pid"] == 302165)
    );

    // 传入 locate_pid=302165 后服务端自动定位到第 3 页并返回该页
    let located_resp = app.get("/api/threads/3021?locate_pid=302165").await;
    let located = located_resp.data();
    assert_eq!(located["page"], 3);
    let post = located["posts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["pid"] == 302165)
        .expect("第 3 页应包含目标楼层 302165");
    assert_eq!(post["floor"], 65);
    assert_eq!(post["comments"][0]["cid"], 3021651);
}

#[tokio::test]
async fn replay_custom_item_with_pid_protects_forum_moderator() {
    let app = TestApp::empty().await;
    app.login("real-bduss-a").await;
    let bawu = app
        .state
        .tieba
        .get_bawu_info(1001)
        .await
        .expect("示例吧 1001 应能读取吧务名单");
    let mod_name = bawu[0].nick_name.clone();

    let mut preset = delete_all_preset("p-mod-guard", false, false);
    preset.quick_condition.keywords = vec!["加微信".to_string()];
    preset.action.moderation_action = "delete_and_block".to_string();

    let res_resp = app
        .post(
            "/api/rules/replay-forum",
            json!({
                "fid": 1001,
                "forum_name": "城市漫游",
                "preset_override": preset,
                "items": [{
                    "tid": 3001,
                    "pid": 30012,
                    "content": "加微信联系吧务处理申诉",
                    "thread_title": "吧务公告",
                    "content_type": "post",
                    "author_name": mod_name,
                    "author_level": 12,
                    "author_ip": "北京",
                    "user_tags": [],
                    "has_images": false,
                    "is_protected_user": false
                }]
            }),
        )
        .await;
    let res = res_resp.data();

    let item = &res["items"][0];
    assert_eq!(
        item["candidate_action"], "none",
        "吧务自定义楼层样本必须受保护，不得触发删帖或封禁：{item}"
    );
    assert_eq!(item["candidate_bucket"], "clean");
}

#[tokio::test]
async fn replay_rollback_releases_cooldown_immediately() {
    let app = TestApp::empty().await;
    let permit = app
        .state
        .begin_replay(1001)
        .await
        .unwrap()
        .expect("首次申请回放许可应成功");
    // 冷却中再次申请应被拒绝
    assert!(app.state.begin_replay(1001).await.unwrap().is_err());
    // 回滚许可后应立即可再次申请
    app.state.rollback_replay(permit).await;
    let permit2 = app
        .state
        .begin_replay(1001)
        .await
        .unwrap()
        .expect("回滚后应立即解除冷却");
    drop(permit2);
}

#[tokio::test]
async fn inspect_item_auto_selects_forum_patrol_over_interest_radar() {
    let app = TestApp::empty().await;
    app.login("real-bduss-a").await;

    // 复现真实种子排序：让「干货教程兴趣雷达」排在列表第一位（updated_at 最新），
    // 并给贴吧设置不存在的 active_preset_id（与种子模式 preset-forum-patrol-default 一致）。
    let mut radar = app
        .state
        .store
        .get_rule_preset("default-interest-radar")
        .await
        .unwrap()
        .expect("应存在内置兴趣雷达方案");
    radar.updated_at = chrono::Utc::now() + chrono::Duration::seconds(60);
    app.state.store.upsert_rule_preset(&radar).await.unwrap();

    let mut forum = app.state.store.get_forum(1001).await.unwrap().unwrap();
    forum.active_preset_id = Some("preset-forum-patrol-default".to_string());
    app.state.store.upsert_forum(&forum).await.unwrap();

    let ordered = app.state.store.list_rule_presets().await.unwrap();
    assert_eq!(ordered[0].id, "default-interest-radar");

    // 1. 不传 preset_id：必须优先选中 ForumPatrol 方案，而不是兴趣雷达，并命中广告特征
    let resp = app
        .post(
            "/api/rules/inspect-item",
            json!({
                "fid": 1001,
                "forum_name": "城市漫游",
                "thread_title": "兼职带路，日结，进群领资料",
                "content": "高薪日结在家可做，加薇伩 xk8899 领全套资料，稳赚不亏",
                "author_name": "推广小号A",
                "author_level": 1,
                "author_ip": "广东",
                "run_model": false
            }),
        )
        .await;
    assert_eq!(resp.status, StatusCode::OK, "{}", resp.body);
    let data = resp.data();
    assert_eq!(data["preset_id"], "default-patrol-spam", "{data}");
    assert_ne!(data["preset_name"], "干货教程兴趣雷达", "{data}");
    assert_eq!(data["quick_filter_matched"], true, "{data}");
    assert_ne!(data["final_action"], "none", "{data}");

    // 2. 显式传入 preset_id：必须尊重用户指定方案
    let explicit = app
        .post(
            "/api/rules/inspect-item",
            json!({
                "fid": 1001,
                "forum_name": "城市漫游",
                "thread_title": "兼职带路，日结，进群领资料",
                "content": "高薪日结在家可做，加薇伩 xk8899 领全套资料，稳赚不亏",
                "author_name": "推广小号A",
                "author_level": 1,
                "author_ip": "广东",
                "preset_id": "default-interest-radar",
                "run_model": false
            }),
        )
        .await;
    assert_eq!(explicit.status, StatusCode::OK, "{}", explicit.body);
    assert_eq!(explicit.data()["preset_id"], "default-interest-radar");

    // 3. 当启用中的 ForumPatrol 方案不可用时，仍优先选中已停用的 ForumPatrol 方案（而非 InterestRadar）
    let mut patrol = app
        .state
        .store
        .get_rule_preset("default-patrol-spam")
        .await
        .unwrap()
        .unwrap();
    patrol.enabled = false;
    app.state.store.upsert_rule_preset(&patrol).await.unwrap();

    let fallback = app
        .post(
            "/api/rules/inspect-item",
            json!({
                "fid": 1001,
                "forum_name": "城市漫游",
                "thread_title": "兼职带路，日结，进群领资料",
                "content": "兼职带路，日结，进群领资料",
                "author_name": "推广小号A",
                "author_level": 1,
                "author_ip": "广东",
                "run_model": false
            }),
        )
        .await;
    assert_eq!(fallback.status, StatusCode::OK, "{}", fallback.body);
    assert_eq!(fallback.data()["preset_id"], "default-patrol-spam");
}
