//! End-to-end integration tests for:
//! 1. Rule engine, anti-obfuscation cleaners, glossary/knowledge packs, and strategy presets
//! 2. Auto-patrol pipeline (`run_now`, `replay-forum`, review inbox approve/reject/dedup, pause/resume)
//! 3. Dual-model routing/failover, LLM error/malformed/invalid-action resilience, and outbound secret redaction
//! 4. Batch ban and loop ban anti-misban guardrails (whitelist, self, fellow moderator, dedup, limits, lifecycle)
//! 5. Historical data retention cleanup and manual deletion APIs
//!
//! All external Baidu Tieba and OpenAI-compatible traffic is served strictly by local
//! `tokio::net::TcpListener` mock HTTP servers bound to `127.0.0.1:0`.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::extract::{Query, State as AxumState};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tieba_prime::{AppState, ServerConfig, build_router};
use tieba_prime_domain::*;
use tieba_prime_engine::{
    CircuitBreaker, EvalContext, PatrolOutcome, RuleEngine, apply_cleaners, default_cleaners,
};
use tieba_prime_tieba::{
    BawuMember, CachedTiebaGateway, FixtureTiebaClient, Page, QrLoginPoll, SelfInfo, TiebaError,
    TiebaGateway,
};

const TEST_FID: i64 = 9001;
const OTHER_FID: i64 = 9002;
const TEST_FNAME: &str = "测试巡检";
const OTHER_FNAME: &str = "其他贴吧";

const SENTINEL_BDUSS: &str = "SENTINEL_BDUSS_99f1c2e7_DO_NOT_LEAK";
const SENTINEL_STOKEN: &str = "SENTINEL_STOKEN_44a8b0d3_DO_NOT_LEAK";
const SENTINEL_LOCAL_TOKEN: &str = "SENTINEL_LOCAL_TOKEN_77e5d1f9_DO_NOT_LEAK";

const SELF_PORTRAIT: &str = "tb.1.self_mod";
const SELF_USER_ID: i64 = 1001;
const FELLOW_BAWU_PORTRAIT: &str = "tb.1.fellow_bawu";
const FELLOW_BAWU_USER_ID: i64 = 2002;
const WHITELIST_PORTRAIT: &str = "tb.1.white_user";
const WHITELIST_USER_ID: i64 = 3003;
const SPAMMER_PORTRAIT: &str = "tb.1.spammer_01";
const SPAMMER_USER_ID: i64 = 4004;
const SAME_PORTRAIT: &str = "tb.1.same_alias_user";
const SAME_USER_ID: i64 = 5005;

// =============================================================================
// Local OpenAI-compatible mock HTTP server (captures all raw headers & bodies)
// =============================================================================

#[derive(Debug, Clone)]
struct CapturedLlmRequest {
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

#[derive(Clone)]
struct MockLlmState {
    requests: Arc<Mutex<Vec<CapturedLlmRequest>>>,
    responses: Arc<Mutex<VecDeque<(StatusCode, String)>>>,
    default_response: Arc<Mutex<(StatusCode, String)>>,
}

#[derive(Clone)]
struct MockLlmServer {
    base_url: String,
    state: MockLlmState,
}

impl MockLlmServer {
    async fn start(default_body: impl Into<String>) -> Self {
        let state = MockLlmState {
            requests: Arc::new(Mutex::new(Vec::new())),
            responses: Arc::new(Mutex::new(VecDeque::new())),
            default_response: Arc::new(Mutex::new((StatusCode::OK, default_body.into()))),
        };
        let app = Router::new()
            .route("/v1/chat/completions", post(handle_mock_llm))
            .route("/chat/completions", post(handle_mock_llm))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            base_url: format!("http://{addr}/v1"),
            state,
        }
    }

    fn openai_verdict_body(
        violated: bool,
        category: &str,
        confidence: f32,
        suggested_action: &str,
        reason: &str,
    ) -> String {
        let content = json!({
            "violated": violated,
            "category": category,
            "confidence": confidence,
            "suggested_action": suggested_action,
            "reason": reason,
        })
        .to_string();
        json!({
            "id": "chatcmpl-mock-1",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": { "role": "assistant", "content": content },
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": 20,
                "completion_tokens": 12,
                "total_tokens": 32
            }
        })
        .to_string()
    }

    fn openai_raw_content_body(raw_content: &str) -> String {
        json!({
            "id": "chatcmpl-mock-raw",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": { "role": "assistant", "content": raw_content },
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": 15,
                "completion_tokens": 10,
                "total_tokens": 25
            }
        })
        .to_string()
    }

    fn push_response(&self, status: StatusCode, body: impl Into<String>) {
        self.state
            .responses
            .lock()
            .unwrap()
            .push_back((status, body.into()));
    }

    fn set_default_response(&self, status: StatusCode, body: impl Into<String>) {
        *self.state.default_response.lock().unwrap() = (status, body.into());
    }

    fn requests(&self) -> Vec<CapturedLlmRequest> {
        self.state.requests.lock().unwrap().clone()
    }

    fn call_count(&self) -> usize {
        self.state.requests.lock().unwrap().len()
    }

    fn assert_no_secrets_leaked(&self, secrets: &[&str]) {
        let reqs = self.requests();
        for (idx, req) in reqs.iter().enumerate() {
            for secret in secrets {
                assert!(
                    !req.body.contains(secret),
                    "Secret sentinel leaked in outbound LLM request #{idx} body ({}): {}",
                    req.path,
                    req.body
                );
                assert!(
                    !req.path.contains(secret),
                    "Secret sentinel leaked in outbound LLM request #{idx} path: {}",
                    req.path
                );
                for (k, v) in &req.headers {
                    assert!(
                        !k.contains(secret) && !v.contains(secret),
                        "Secret sentinel leaked in outbound LLM request #{idx} header {k}: {v}"
                    );
                }
            }
        }
    }
}

async fn handle_mock_llm(
    AxumState(state): AxumState<MockLlmState>,
    headers: HeaderMap,
    uri: axum::http::Uri,
    body: String,
) -> impl IntoResponse {
    let captured_headers = headers
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    state.requests.lock().unwrap().push(CapturedLlmRequest {
        path: uri.path().to_string(),
        headers: captured_headers,
        body,
    });
    let (status, resp_body) = state
        .responses
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or_else(|| state.default_response.lock().unwrap().clone());
    (status, [("content-type", "application/json")], resp_body)
}

// =============================================================================
// Local mock Baidu Tieba HTTP server + TiebaGateway HTTP adapter
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecordedBaiduWrite {
    action: String,
    fid: i64,
    tid: Option<i64>,
    pid: Option<i64>,
    portrait: Option<String>,
    day: Option<u32>,
    reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WireBawuMember {
    user_id: i64,
    portrait: String,
    user_name: String,
    nick_name: String,
    role: BawuRole,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WireSelfInfo {
    user_id: i64,
    tieba_uid: i64,
    user_name: String,
    nick_name: String,
    portrait: String,
    avatar_url: String,
    is_svip: bool,
    max_block_days: u32,
}

#[derive(Clone)]
struct MockBaiduInner {
    threads_by_fid: HashMap<i64, Vec<ThreadSummary>>,
    bawu_by_fid: HashMap<i64, Vec<WireBawuMember>>,
    users_by_query: HashMap<String, UserCard>,
    writes: Vec<RecordedBaiduWrite>,
    thread_fetches: usize,
    fail_bawu: bool,
    fail_block_code: Option<(i64, String)>,
}

#[derive(Clone)]
struct MockBaiduServer {
    base_url: String,
    inner: Arc<Mutex<MockBaiduInner>>,
}

#[derive(Deserialize)]
struct FidQuery {
    fid: i64,
}

#[derive(Deserialize)]
struct UserQuery {
    q: String,
}

#[derive(Deserialize)]
struct DelThreadBody {
    fid: i64,
    tid: i64,
}

#[derive(Deserialize)]
struct DelPostBody {
    fid: i64,
    tid: i64,
    pid: i64,
}

#[derive(Deserialize)]
struct BlockBody {
    fid: i64,
    portrait: String,
    day: u32,
    reason: String,
}

impl MockBaiduServer {
    async fn start() -> Self {
        let mut bawu_by_fid = HashMap::new();
        bawu_by_fid.insert(
            TEST_FID,
            vec![
                WireBawuMember {
                    user_id: SELF_USER_ID,
                    portrait: SELF_PORTRAIT.to_string(),
                    user_name: "self_mod".to_string(),
                    nick_name: "测试吧主".to_string(),
                    role: BawuRole::Admin,
                },
                WireBawuMember {
                    user_id: FELLOW_BAWU_USER_ID,
                    portrait: FELLOW_BAWU_PORTRAIT.to_string(),
                    user_name: "fellow_bawu".to_string(),
                    nick_name: "同行小吧".to_string(),
                    role: BawuRole::Manager,
                },
            ],
        );
        bawu_by_fid.insert(
            OTHER_FID,
            vec![WireBawuMember {
                user_id: SELF_USER_ID,
                portrait: SELF_PORTRAIT.to_string(),
                user_name: "self_mod".to_string(),
                nick_name: "测试吧主".to_string(),
                role: BawuRole::Admin,
            }],
        );

        let mut users_by_query = HashMap::new();
        for (keys, uid, uname, nick, portrait) in [
            (
                vec![SELF_PORTRAIT, "self_mod", "测试吧主"],
                SELF_USER_ID,
                "self_mod",
                "测试吧主",
                SELF_PORTRAIT,
            ),
            (
                vec![FELLOW_BAWU_PORTRAIT, "fellow_bawu", "同行小吧"],
                FELLOW_BAWU_USER_ID,
                "fellow_bawu",
                "同行小吧",
                FELLOW_BAWU_PORTRAIT,
            ),
            (
                vec![WHITELIST_PORTRAIT, "white_user", "白名单用户"],
                WHITELIST_USER_ID,
                "white_user",
                "白名单用户",
                WHITELIST_PORTRAIT,
            ),
            (
                vec![SPAMMER_PORTRAIT, "spammer_01", "广告哥"],
                SPAMMER_USER_ID,
                "spammer_01",
                "广告哥",
                SPAMMER_PORTRAIT,
            ),
            (
                vec![SAME_PORTRAIT, "alias_a", "alias_b"],
                SAME_USER_ID,
                "same_alias_user",
                "分身号",
                SAME_PORTRAIT,
            ),
        ] {
            let card = UserCard {
                portrait: portrait.to_string(),
                user_id: uid,
                tieba_uid: uid * 10,
                user_name: uname.to_string(),
                nick_name: nick.to_string(),
                avatar_url: String::new(),
                tb_age: "3.0".to_string(),
                ip_location: "广东".to_string(),
                intro: String::new(),
                post_num: 12,
                fan_num: 2,
                follow_num: 1,
                like_forum_num: 3,
                total_agree_num: 10,
                is_followed: false,
                sex: 0,
                is_svip: false,
                is_hide_posts: false,
                local_note: None,
                managed_forum_statuses: Vec::new(),
                recent_posts: Vec::new(),
                local_snapshots: Vec::new(),
            };
            for k in keys {
                users_by_query.insert(k.to_string(), card.clone());
            }
        }

        let inner = Arc::new(Mutex::new(MockBaiduInner {
            threads_by_fid: HashMap::new(),
            bawu_by_fid,
            users_by_query,
            writes: Vec::new(),
            thread_fetches: 0,
            fail_bawu: false,
            fail_block_code: None,
        }));

        let app = Router::new()
            .route("/mock-baidu/threads", get(baidu_get_threads))
            .route("/mock-baidu/bawu", get(baidu_get_bawu))
            .route("/mock-baidu/user", get(baidu_resolve_user))
            .route("/mock-baidu/self", get(baidu_get_self))
            .route("/mock-baidu/del_thread", post(baidu_del_thread))
            .route("/mock-baidu/del_post", post(baidu_del_post))
            .route("/mock-baidu/block", post(baidu_block))
            .with_state(inner.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self {
            base_url: format!("http://{addr}/mock-baidu"),
            inner,
        }
    }

    fn set_threads(&self, fid: i64, threads: Vec<ThreadSummary>) {
        self.inner.lock().unwrap().threads_by_fid.insert(fid, threads);
    }

    fn writes(&self) -> Vec<RecordedBaiduWrite> {
        self.inner.lock().unwrap().writes.clone()
    }

    fn clear_writes(&self) {
        self.inner.lock().unwrap().writes.clear();
    }

    fn thread_fetches(&self) -> usize {
        self.inner.lock().unwrap().thread_fetches
    }

    fn set_fail_bawu(&self, fail: bool) {
        self.inner.lock().unwrap().fail_bawu = fail;
    }

    fn set_fail_block(&self, err: Option<(i64, String)>) {
        self.inner.lock().unwrap().fail_block_code = err;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WirePage<T> {
    items: Vec<T>,
    has_more: bool,
}

async fn baidu_get_threads(
    AxumState(inner): AxumState<Arc<Mutex<MockBaiduInner>>>,
    Query(q): Query<FidQuery>,
) -> Json<WirePage<ThreadSummary>> {
    let mut g = inner.lock().unwrap();
    g.thread_fetches += 1;
    let items = g.threads_by_fid.get(&q.fid).cloned().unwrap_or_default();
    Json(WirePage {
        items,
        has_more: false,
    })
}

async fn baidu_get_bawu(
    AxumState(inner): AxumState<Arc<Mutex<MockBaiduInner>>>,
    Query(q): Query<FidQuery>,
) -> impl IntoResponse {
    let g = inner.lock().unwrap();
    if g.fail_bawu {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "bawu unavailable" })),
        );
    }
    let members = g.bawu_by_fid.get(&q.fid).cloned().unwrap_or_default();
    (StatusCode::OK, Json(json!(members)))
}

async fn baidu_resolve_user(
    AxumState(inner): AxumState<Arc<Mutex<MockBaiduInner>>>,
    Query(q): Query<UserQuery>,
) -> impl IntoResponse {
    let g = inner.lock().unwrap();
    let trimmed = q.q.trim();
    if let Some(card) = g.users_by_query.get(trimmed) {
        return (StatusCode::OK, Json(json!(card)));
    }
    let norm = trimmed.split('?').next().unwrap_or(trimmed);
    if let Some(card) = g.users_by_query.get(norm) {
        return (StatusCode::OK, Json(json!(card)));
    }
    if norm.starts_with("tb.1.") {
        return (
            StatusCode::OK,
            Json(json!(UserCard {
                portrait: norm.to_string(),
                user_id: 99999,
                tieba_uid: 999990,
                user_name: norm.to_string(),
                nick_name: norm.to_string(),
                avatar_url: String::new(),
                tb_age: "1.0".to_string(),
                ip_location: "未知".to_string(),
                intro: String::new(),
                post_num: 1,
                fan_num: 0,
                follow_num: 0,
                like_forum_num: 1,
                total_agree_num: 0,
                is_followed: false,
                sex: 0,
                is_svip: false,
                is_hide_posts: false,
                local_note: None,
                managed_forum_statuses: Vec::new(),
                recent_posts: Vec::new(),
                local_snapshots: Vec::new(),
            })),
        );
    }
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": format!("user not found: {trimmed}") })),
    )
}

async fn baidu_get_self() -> Json<WireSelfInfo> {
    Json(WireSelfInfo {
        user_id: SELF_USER_ID,
        tieba_uid: SELF_USER_ID * 10,
        user_name: "self_mod".to_string(),
        nick_name: "测试吧主".to_string(),
        portrait: SELF_PORTRAIT.to_string(),
        avatar_url: String::new(),
        is_svip: false,
        max_block_days: 10,
    })
}

async fn baidu_del_thread(
    AxumState(inner): AxumState<Arc<Mutex<MockBaiduInner>>>,
    Json(body): Json<DelThreadBody>,
) -> impl IntoResponse {
    inner.lock().unwrap().writes.push(RecordedBaiduWrite {
        action: "del_thread".to_string(),
        fid: body.fid,
        tid: Some(body.tid),
        pid: None,
        portrait: None,
        day: None,
        reason: None,
    });
    (StatusCode::OK, Json(json!({ "ok": true })))
}

async fn baidu_del_post(
    AxumState(inner): AxumState<Arc<Mutex<MockBaiduInner>>>,
    Json(body): Json<DelPostBody>,
) -> impl IntoResponse {
    inner.lock().unwrap().writes.push(RecordedBaiduWrite {
        action: "del_post".to_string(),
        fid: body.fid,
        tid: Some(body.tid),
        pid: Some(body.pid),
        portrait: None,
        day: None,
        reason: None,
    });
    (StatusCode::OK, Json(json!({ "ok": true })))
}

async fn baidu_block(
    AxumState(inner): AxumState<Arc<Mutex<MockBaiduInner>>>,
    Json(body): Json<BlockBody>,
) -> impl IntoResponse {
    let mut g = inner.lock().unwrap();
    if let Some((code, ref msg)) = g.fail_block_code {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "code": code, "message": msg })),
        );
    }
    g.writes.push(RecordedBaiduWrite {
        action: "block".to_string(),
        fid: body.fid,
        tid: None,
        pid: None,
        portrait: Some(body.portrait),
        day: Some(body.day),
        reason: Some(body.reason),
    });
    (StatusCode::OK, Json(json!({ "ok": true })))
}

/// Real HTTP-backed TiebaGateway talking exclusively to the local `MockBaiduServer`.
struct HttpMockTiebaGateway {
    base_url: String,
    http: Client,
    fallback: FixtureTiebaClient,
    active_blocks: std::sync::Mutex<Vec<(i64, String, u32, i64)>>,
}

impl HttpMockTiebaGateway {
    fn new(base_url: String) -> Self {
        Self {
            base_url,
            http: Client::builder().no_proxy().build().unwrap(),
            fallback: FixtureTiebaClient::new(),
            active_blocks: std::sync::Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl TiebaGateway for HttpMockTiebaGateway {
    async fn get_self_info(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> std::result::Result<SelfInfo, TiebaError> {
        let resp = self
            .http
            .get(format!("{}/self", self.base_url))
            .send()
            .await
            .map_err(|_| TiebaError::Network("mock baidu self failed"))?;
        let w: WireSelfInfo = resp
            .json()
            .await
            .map_err(|_| TiebaError::Network("invalid mock self json"))?;
        Ok(SelfInfo {
            user_id: w.user_id,
            tieba_uid: w.tieba_uid,
            user_name: w.user_name,
            nick_name: w.nick_name,
            portrait: w.portrait,
            avatar_url: w.avatar_url,
            is_svip: w.is_svip,
            max_block_days: w.max_block_days,
        })
    }

    async fn get_follow_forums(&self, _bduss: &str) -> std::result::Result<Vec<Forum>, TiebaError> {
        Ok(vec![
            test_forum_struct(TEST_FID, TEST_FNAME, BawuRole::Admin),
            test_forum_struct(OTHER_FID, OTHER_FNAME, BawuRole::Admin),
        ])
    }

    async fn get_forum_detail(
        &self,
        fid: i64,
        _bduss: &str,
    ) -> std::result::Result<Forum, TiebaError> {
        let fname = if fid == OTHER_FID {
            OTHER_FNAME
        } else {
            TEST_FNAME
        };
        Ok(test_forum_struct(fid, fname, BawuRole::Admin))
    }

    async fn get_bawu_info(&self, fid: i64) -> std::result::Result<Vec<BawuMember>, TiebaError> {
        let resp = self
            .http
            .get(format!("{}/bawu?fid={fid}", self.base_url))
            .send()
            .await
            .map_err(|_| TiebaError::Network("mock baidu bawu failed"))?;
        if !resp.status().is_success() {
            return Err(TiebaError::Network("mock baidu bawu error"));
        }
        let wire: Vec<WireBawuMember> = resp
            .json()
            .await
            .map_err(|_| TiebaError::Network("invalid mock bawu json"))?;
        Ok(wire
            .into_iter()
            .map(|m| BawuMember {
                user_id: m.user_id,
                portrait: m.portrait,
                user_name: m.user_name,
                nick_name: m.nick_name,
                role: m.role,
            })
            .collect())
    }

    async fn get_threads(
        &self,
        fid: i64,
        _fname: &str,
        _page: u32,
        _sort: i32,
        _bduss: &str,
    ) -> std::result::Result<Page<ThreadSummary>, TiebaError> {
        let resp = self
            .http
            .get(format!("{}/threads?fid={fid}", self.base_url))
            .send()
            .await
            .map_err(|_| TiebaError::Network("mock baidu threads failed"))?;
        let w: WirePage<ThreadSummary> = resp
            .json()
            .await
            .map_err(|_| TiebaError::Network("invalid mock threads json"))?;
        Ok(Page {
            items: w.items,
            has_more: w.has_more,
        })
    }

    async fn get_posts(
        &self,
        tid: i64,
        _page: u32,
        _lz_only: bool,
        _bduss: &str,
    ) -> std::result::Result<ThreadDetail, TiebaError> {
        Ok(ThreadDetail {
            thread: make_thread(TEST_FID, tid, "mock thread", "", SPAMMER_PORTRAIT, SPAMMER_USER_ID, "路人", false),
            posts: Vec::new(),
            video: None,
            page: 1,
            total_pages: 1,
            has_more: false,
        })
    }

    async fn get_comments(
        &self,
        _tid: i64,
        _pid: i64,
        _page: u32,
        _bduss: &str,
    ) -> std::result::Result<Page<CommentItem>, TiebaError> {
        Ok(Page {
            items: Vec::new(),
            has_more: false,
        })
    }

    async fn resolve_user(&self, query: &str, _bduss: &str) -> std::result::Result<UserCard, TiebaError> {
        let resp = self
            .http
            .get(format!("{}/user", self.base_url))
            .query(&[("q", query)])
            .send()
            .await
            .map_err(|_| TiebaError::Network("mock baidu resolve_user failed"))?;
        if !resp.status().is_success() {
            return Err(TiebaError::Invalid("用户不存在"));
        }
        resp.json()
            .await
            .map_err(|_| TiebaError::Network("invalid mock user json"))
    }

    async fn block(
        &self,
        _bduss: &str,
        fid: i64,
        _fname: &str,
        portrait: &str,
        day: u32,
        reason: &str,
        _flag_mode: LoopBanFlagMode,
    ) -> std::result::Result<(), TiebaError> {
        let resp = self
            .http
            .post(format!("{}/block", self.base_url))
            .json(&json!({
                "fid": fid,
                "portrait": portrait,
                "day": day,
                "reason": reason,
            }))
            .send()
            .await
            .map_err(|_| TiebaError::Network("mock baidu block failed"))?;
        if !resp.status().is_success() {
            let v: Value = resp.json().await.unwrap_or_default();
            let code = v["code"].as_i64().unwrap_or(1);
            let msg = v["message"].as_str().unwrap_or("mock block error").to_string();
            return Err(TiebaError::Remote {
                code,
                message: msg.into(),
            });
        }
        let now = chrono::Utc::now().timestamp();
        let mut blocks = self.active_blocks.lock().unwrap();
        blocks.retain(|(f, p, _, _)| !(*f == fid && p == portrait));
        blocks.push((fid, portrait.to_string(), day, now));
        Ok(())
    }

    async fn del_thread(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> std::result::Result<(), TiebaError> {
        let resp = self
            .http
            .post(format!("{}/del_thread", self.base_url))
            .json(&json!({ "fid": fid, "tid": tid }))
            .send()
            .await
            .map_err(|_| TiebaError::Network("mock baidu del_thread failed"))?;
        if !resp.status().is_success() {
            return Err(TiebaError::Network("mock baidu del_thread error"));
        }
        Ok(())
    }

    async fn del_post(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> std::result::Result<(), TiebaError> {
        let resp = self
            .http
            .post(format!("{}/del_post", self.base_url))
            .json(&json!({ "fid": fid, "tid": tid, "pid": pid }))
            .send()
            .await
            .map_err(|_| TiebaError::Network("mock baidu del_post failed"))?;
        if !resp.status().is_success() {
            return Err(TiebaError::Network("mock baidu del_post error"));
        }
        Ok(())
    }

    async fn qr_login_start(&self) -> std::result::Result<QrLoginSession, TiebaError> {
        self.fallback.qr_login_start().await
    }
    async fn qr_login_poll(&self, sign: &str) -> std::result::Result<QrLoginPoll, TiebaError> {
        self.fallback.qr_login_poll(sign).await
    }
    async fn resolve_forum(&self, fname: &str, bduss: &str, stoken: Option<&str>) -> std::result::Result<Forum, TiebaError> {
        self.fallback.resolve_forum(fname, bduss, stoken).await
    }
    async fn get_user_posts(&self, portrait_or_uid: &str, page: u32, bduss: &str) -> std::result::Result<Vec<ContentSnapshot>, TiebaError> {
        self.fallback.get_user_posts(portrait_or_uid, page, bduss).await
    }
    async fn unblock(&self, bduss: &str, stoken: Option<&str>, fid: i64, user_id: i64, portrait: &str) -> std::result::Result<(), TiebaError> {
        self.fallback.unblock(bduss, stoken, fid, user_id, portrait).await
    }
    async fn get_blocks(&self, _bduss: &str, _stoken: Option<&str>, fid: i64, page: u32) -> std::result::Result<Vec<BanListEntry>, TiebaError> {
        if page > 1 {
            return Ok(Vec::new());
        }
        let blocks = self.active_blocks.lock().unwrap();
        Ok(blocks
            .iter()
            .filter(|(f, _, _, _)| *f == fid)
            .enumerate()
            .map(|(idx, (_, portrait, day, block_time))| BanListEntry {
                user_id: 900_000 + idx as i64,
                user_name: portrait.clone(),
                nick_name: portrait.clone(),
                portrait: portrait.clone(),
                day: *day,
                block_time: *block_time,
            })
            .collect())
    }
    async fn recover_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> std::result::Result<(), TiebaError> {
        self.fallback.recover_thread(bduss, stoken, fid, tid).await
    }
    async fn recover_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> std::result::Result<(), TiebaError> {
        self.fallback.recover_post(bduss, stoken, fid, tid, pid).await
    }
    async fn get_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> std::result::Result<Vec<UnblockAppeal>, TiebaError> {
        self.fallback.get_unblock_appeals(bduss, stoken, fid, page).await
    }
    async fn handle_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, appeal_ids: &[i64], refuse: bool) -> std::result::Result<(), TiebaError> {
        self.fallback.handle_unblock_appeals(bduss, stoken, fid, appeal_ids, refuse).await
    }
    async fn get_bawu_postlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> std::result::Result<Vec<BawuLogItem>, TiebaError> {
        self.fallback.get_bawu_postlogs(bduss, stoken, fid, page).await
    }
    async fn get_bawu_userlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> std::result::Result<Vec<BawuLogItem>, TiebaError> {
        self.fallback.get_bawu_userlogs(bduss, stoken, fid, page).await
    }
    async fn search_users(&self, q: &str, bduss: &str) -> std::result::Result<Vec<UserSearchItem>, TiebaError> {
        self.fallback.search_users(q, bduss).await
    }
    async fn get_user_follows(&self, uid: i64, page: u32, bduss: Option<&str>) -> std::result::Result<Page<UserSearchItem>, TiebaError> {
        self.fallback.get_user_follows(uid, page, bduss).await
    }
    async fn get_user_fans(&self, uid: i64, page: u32, bduss: Option<&str>) -> std::result::Result<Page<UserSearchItem>, TiebaError> {
        self.fallback.get_user_fans(uid, page, bduss).await
    }
    async fn follow_user(&self, bduss: &str, portrait: &str, follow: bool) -> std::result::Result<(), TiebaError> {
        self.fallback.follow_user(bduss, portrait, follow).await
    }
    async fn get_official_notices(&self, bduss: &str, stoken: Option<&str>) -> std::result::Result<OfficialNoticesPage, TiebaError> {
        self.fallback.get_official_notices(bduss, stoken).await
    }
}

// =============================================================================
// Shared test harness
// =============================================================================

struct Reply {
    status: StatusCode,
    body: Value,
}

impl Reply {
    fn data(&self) -> &Value {
        &self.body["data"]
    }
}

struct E2eEnv {
    base: String,
    state: AppState,
    baidu: MockBaiduServer,
    account_id: String,
    http: Client,
    db_path: Option<PathBuf>,
}

impl Drop for E2eEnv {
    fn drop(&mut self) {
        if let Some(ref p) = self.db_path {
            let _ = std::fs::remove_file(p);
            let _ = std::fs::remove_file(p.with_extension("db-wal"));
            let _ = std::fs::remove_file(p.with_extension("db-shm"));
        }
    }
}

impl E2eEnv {
    async fn new() -> Self {
        Self::build("sqlite::memory:", None).await
    }

    async fn with_temp_sqlite() -> Self {
        let path = std::env::temp_dir().join(format!("tp-w5-{}.db", uuid::Uuid::new_v4()));
        let url = format!("sqlite://{}?mode=rwc", path.display());
        Self::build(&url, Some(path)).await
    }

    async fn build(database_url: &str, db_path: Option<PathBuf>) -> Self {
        let cfg = ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            database_url: database_url.to_string(),
            mode: "desktop".to_string(),
            local_token: Some(SENTINEL_LOCAL_TOKEN.to_string()),
            admin_password: None,
            master_key: "tp-w5-test-master-key-0123456789ab".to_string(),
            fixture_mode: false,
        };
        let mut state = AppState::init(cfg).await.unwrap();
        let baidu = MockBaiduServer::start().await;
        let gw = Arc::new(HttpMockTiebaGateway::new(baidu.base_url.clone()));
        let cached = Arc::new(CachedTiebaGateway::new(gw));
        state.read_cache = cached.clone();
        state.tieba = cached;

        let app = build_router(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let http = Client::builder().no_proxy().build().unwrap();
        let mut env = Self {
            base,
            state,
            baidu,
            account_id: String::new(),
            http,
            db_path,
        };

        // Disable all seeded patrol presets by default so each test controls exact active rules.
        let presets = env.state.store.list_rule_presets().await.unwrap();
        for mut p in presets {
            p.enabled = false;
            env.state.store.upsert_rule_preset(&p).await.unwrap();
        }

        // Seed active moderator account with sentinel BDUSS & STOKEN.
        let created = env
            .post(
                "/api/accounts",
                json!({
                    "bduss": SENTINEL_BDUSS,
                    "stoken": SENTINEL_STOKEN,
                    "label": "test-mod"
                }),
            )
            .await;
        assert_eq!(created.status, StatusCode::OK, "login failed: {}", created.body);
        let account_id = created.data()["id"].as_str().unwrap().to_string();

        // Register managed forums with patrol enabled.
        for (fid, fname) in [(TEST_FID, TEST_FNAME), (OTHER_FID, OTHER_FNAME)] {
            let mut forum = test_forum_struct(fid, fname, BawuRole::Admin);
            forum.managed_by_account_id = Some(account_id.clone());
            forum.patrol_enabled = true;
            env.state.store.upsert_forum(&forum).await.unwrap();
        }

        env.account_id = account_id;
        env
    }

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Reply {
        let mut req = self
            .http
            .request(method, format!("{}{}", self.base, path))
            .bearer_auth(SENTINEL_LOCAL_TOKEN);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status();
        let text = resp.text().await.unwrap();
        let body = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
        Reply { status, body }
    }

    async fn get(&self, path: &str) -> Reply {
        self.send(Method::GET, path, None).await
    }
    async fn post(&self, path: &str, body: Value) -> Reply {
        self.send(Method::POST, path, Some(body)).await
    }
    async fn put(&self, path: &str, body: Value) -> Reply {
        self.send(Method::PUT, path, Some(body)).await
    }
    async fn patch(&self, path: &str, body: Value) -> Reply {
        self.send(Method::PATCH, path, Some(body)).await
    }
    async fn delete(&self, path: &str) -> Reply {
        self.send(Method::DELETE, path, None).await
    }

    async fn register_llm_provider(&self, id: &str, base_url: &str) {
        let provider = ModelProvider {
            id: id.to_string(),
            name: format!("mock-{id}"),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: base_url.to_string(),
            model_name: "mock-model".to_string(),
            has_api_key: true,
            extra_headers: Vec::new(),
            supports_vision: false,
            supports_tools: true,
            thinking_effort: Default::default(),
            max_tokens: 1024,
            temperature: 0.2,
            timeout_secs: 5,
            enabled: true,
            updated_at: Utc::now(),
        };
        self.state
            .store
            .upsert_model_provider(&provider, Some("mock-api-key-not-secret"))
            .await
            .unwrap();
    }

    async fn set_routing(&self, fast: Option<&str>, deep: Option<&str>, fallback: Option<&str>) {
        let mut cfg = self.state.store.get_assistant_config().await.unwrap();
        cfg.routing.fast_filter_provider_id = fast.map(str::to_string);
        cfg.routing.deep_review_provider_id = deep.map(str::to_string);
        cfg.routing.fallback_provider_id = fallback.map(str::to_string);
        self.state.store.save_assistant_config(&cfg).await.unwrap();
    }

    async fn whitelist_user(&self, portrait: &str) {
        let r = self
            .put(
                &format!("/api/users/{portrait}/note"),
                json!({
                    "portrait": portrait,
                    "alias": "白名单好友",
                    "tags": ["白名单"],
                    "color": "#10b981",
                    "is_whitelisted": true,
                    "memo": "protected in test"
                }),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "whitelist failed: {}", r.body);
    }

    async fn wait_for_batch_terminal(&self, job_id: &str) -> BatchBanJob {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let jobs = self.state.store.list_batch_jobs().await.unwrap();
            if let Some(job) = jobs.into_iter().find(|j| j.id == job_id)
                && matches!(
                    job.status,
                    BatchJobStatus::Completed
                        | BatchJobStatus::PartialFailed
                        | BatchJobStatus::Cancelled
                )
            {
                return job;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "batch job {job_id} did not reach terminal status in time"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    async fn run_due_loop_bans(&self) {
        let tasks = self.state.store.list_loop_bans(None).await.unwrap();
        for t in tasks {
            let _ = self.state.run_due_loop_ban_task(&t.id).await;
        }
    }
}

fn test_forum_struct(fid: i64, fname: &str, role: BawuRole) -> Forum {
    Forum {
        fid,
        fname: fname.to_string(),
        avatar_url: String::new(),
        slogan: String::new(),
        member_num: 100,
        post_num: 500,
        thread_num: 50,
        nav_tabs: Vec::new(),
        bawu_role: role,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: None,
        is_pinned: false,
        patrol_enabled: false,
        active_preset_id: None,
        updated_at: Utc::now(),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_thread(
    fid: i64,
    tid: i64,
    title: &str,
    body: &str,
    portrait: &str,
    uid: i64,
    name: &str,
    is_bawu: bool,
) -> ThreadSummary {
    let now = Utc::now().timestamp();
    ThreadSummary {
        tid,
        fid,
        fname: if fid == OTHER_FID {
            OTHER_FNAME.to_string()
        } else {
            TEST_FNAME.to_string()
        },
        title: title.to_string(),
        snippet: body.to_string(),
        author: AuthorBrief {
            portrait: portrait.to_string(),
            user_id: uid,
            tieba_uid: uid * 10,
            user_name: name.to_string(),
            nick_name: name.to_string(),
            avatar_url: String::new(),
            level: 3,
            ip_location: "北京".to_string(),
            is_bawu,
            local_note: None,
        },
        reply_num: 0,
        view_num: 10,
        agree_num: 0,
        create_time: now - 30,
        last_time: now - 30,
        is_top: false,
        is_good: false,
        is_ad: false,
        images: Vec::new(),
        badges: Vec::new(),
        display_mode: DisplayMode::Normal,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_patrol_preset(
    id: &str,
    name: &str,
    keywords: Vec<&str>,
    regex_patterns: Vec<&str>,
    forum_fids: Vec<i64>,
    dry_run: bool,
    use_ai_review: bool,
    moderation_action: &str,
    auto_conf: f32,
    review_conf: f32,
) -> RulePreset {
    RulePreset {
        id: id.to_string(),
        name: name.to_string(),
        description: "e2e test preset".to_string(),
        scope: RuleScope::ForumPatrol,
        enabled: true,
        dry_run,
        forum_fids,
        quick_condition: QuickCondition {
            keywords: keywords.into_iter().map(str::to_string).collect(),
            regex_patterns: regex_patterns.into_iter().map(str::to_string).collect(),
            ..Default::default()
        },
        use_ai_review,
        model_role: "fast".to_string(),
        auto_execute_confidence: auto_conf,
        review_confidence: review_conf,
        max_actions_per_10min: 20,
        steps: vec![PromptStep {
            id: "step-sys".to_string(),
            name: "规则判定".to_string(),
            role: "system".to_string(),
            enabled: true,
            pinned_position: "top".to_string(),
            content: "请判断以下贴吧内容是否违规，返回JSON。".to_string(),
            order: 0,
            marker: None,
            injection_depth: 0,
            injection_order: 100,
        }],
        action: RuleActionConfig {
            display_mode: None,
            badge_label: None,
            badge_tone: None,
            moderation_action: moderation_action.to_string(),
            block_days: Some(3),
            cascade_thread_if_op: false,
            reason_template: "违规测试".to_string(),
            notify_event: None,
        },
        updated_at: Utc::now(),
    }
}

fn make_eval_ctx(title: &str, content: &str, fid: i64, protected: bool) -> EvalContext {
    EvalContext {
        fid,
        forum_name: TEST_FNAME.to_string(),
        thread_title: title.to_string(),
        parent_content: None,
        content: content.to_string(),
        content_type: "thread".to_string(),
        author_name: "路人".to_string(),
        author_level: 2,
        author_ip: "广东".to_string(),
        user_tags: Vec::new(),
        has_images: false,
        has_external_links: false,
        is_protected_user: protected,
        thread_age_days: None,
        inactive_days: None,
        is_top: false,
        is_good: false,
        flood_count: None,
        flood_window_secs: None,
        qr_texts: Vec::new(),
        forum_profile: None,
    }
}

// =============================================================================
// 1. Rule Engine & Strategy / Glossary Packs
// =============================================================================

#[tokio::test]
async fn rule_engine_keyword_regex_anti_obfuscation_and_packs() {
    let env = E2eEnv::new().await;
    let cleaners = default_cleaners();

    // Anti-obfuscation normalization via PreMatch cleaners: zero-width, full-width, homoglyphs, slang.
    let obfuscated = "加\u{200B}薇\u{FEFF}·信 ＱＱ①❷③④ 领资料";
    let cleaned = apply_cleaners(obfuscated, &cleaners, TextCleanerStage::PreMatch);
    assert!(cleaned.contains("微信"), "expected slang fold to 微信, got {cleaned}");
    assert!(cleaned.to_lowercase().contains("qq1234"), "expected NFKC+circled fold to qq1234 (case-insensitive), got {cleaned}");

    // Keyword match + negative exclude keyword (!official).
    let kw_preset = make_patrol_preset(
        "p-kw",
        "关键词防广告",
        vec!["微信", "!官方"],
        vec![],
        vec![],
        false,
        false,
        "review",
        0.9,
        0.5,
    );
    let hit = RuleEngine::test_rule(
        &RuleTestRequest {
            preset_id: None,
            preset_override: Some(kw_preset.clone()),
            fid: None,
            forum_name: TEST_FNAME.to_string(),
            thread_title: "私信领福利".to_string(),
            parent_content: None,
            content: obfuscated.to_string(),
            author_name: "user".to_string(),
            author_level: 1,
            author_ip: "上海".to_string(),
            run_model: false,
        },
        &kw_preset,
        &cleaners,
        &[],
        None,
        None,
    )
    .await
    .unwrap();
    assert!(hit.quick_filter_matched, "obfuscated ad must match keyword 微信");

    let excluded = RuleEngine::test_rule(
        &RuleTestRequest {
            preset_id: None,
            preset_override: Some(kw_preset.clone()),
            fid: None,
            forum_name: TEST_FNAME.to_string(),
            thread_title: "官方通知".to_string(),
            parent_content: None,
            content: "官方微信活动入口".to_string(),
            author_name: "user".to_string(),
            author_level: 1,
            author_ip: "北京".to_string(),
            run_model: false,
        },
        &kw_preset,
        &cleaners,
        &[],
        None,
        None,
    )
    .await
    .unwrap();
    assert!(!excluded.quick_filter_matched, "negative keyword !官方 must exclude");

    // Regex match.
    let rx_preset = make_patrol_preset(
        "p-rx",
        "正则导流",
        vec![],
        vec![r"微信\s*\d{6,}"],
        vec![],
        false,
        false,
        "review",
        0.9,
        0.5,
    );
    let rx_hit = RuleEngine::test_rule(
        &RuleTestRequest {
            preset_id: None,
            preset_override: Some(rx_preset.clone()),
            fid: None,
            forum_name: TEST_FNAME.to_string(),
            thread_title: "加我".to_string(),
            parent_content: None,
            content: "详情联系 v信 1234567".to_string(),
            author_name: "user".to_string(),
            author_level: 1,
            author_ip: "北京".to_string(),
            run_model: false,
        },
        &rx_preset,
        &cleaners,
        &[],
        None,
        None,
    )
    .await
    .unwrap();
    assert!(rx_hit.quick_filter_matched, "regex pattern must match");

    // Built-in strategy templates and knowledge/glossary packs API.
    let tpl_resp = env.get("/api/rules/templates").await;
    assert_eq!(tpl_resp.status, StatusCode::OK);
    let templates = tpl_resp.data().as_array().unwrap();
    assert!(!templates.is_empty(), "expected built-in strategy templates");

    let packs_resp = env.get("/api/knowledge/packs").await;
    assert_eq!(packs_resp.status, StatusCode::OK);
    let packs = packs_resp.data()["packs"].as_array().unwrap();
    assert!(!packs.is_empty(), "expected built-in knowledge packs");
    let first_pack_id = packs[0]["id"].as_str().unwrap().to_string();

    // Toggle pack off and back on via API.
    let off = env
        .put(
            &format!("/api/knowledge/packs/{first_pack_id}/toggle"),
            json!({ "enabled": false }),
        )
        .await;
    assert_eq!(off.status, StatusCode::OK, "toggle off failed: {}", off.body);
    let on = env
        .put(
            &format!("/api/knowledge/packs/{first_pack_id}/toggle"),
            json!({ "enabled": true }),
        )
        .await;
    assert_eq!(on.status, StatusCode::OK, "toggle on failed: {}", on.body);

    // Glossary/lore entry expands into the rendered LLM prompt preview.
    let lore = LoreEntry {
        id: "lore-slang-1".to_string(),
        title: "黑话词条-米".to_string(),
        category: "slang".to_string(),
        enabled: true,
        always_active: false,
        primary_keywords: vec!["收米".to_string()],
        secondary_keywords: Vec::new(),
        secondary_logic: LoreSecondaryLogic::AndAny,
        is_regex: false,
        priority: 100,
        content: "黑话释义：「收米」通常指收费/收款引流行为".to_string(),
        shared_with_assistant: true,
        scope: LoreScope::Global,
        fid: None,
        updated_at: Utc::now(),
        ..Default::default()
    };
    let mut lore_preset = kw_preset.clone();
    lore_preset.steps.push(PromptStep {
        id: "step-lore".to_string(),
        name: "吧规词库".to_string(),
        role: "system".to_string(),
        enabled: true,
        pinned_position: "before_context".to_string(),
        content: "参考词条：\n{{matched_lore}}".to_string(),
        order: 1,
        marker: None,
        injection_depth: 0,
        injection_order: 100,
    });
    let lore_hit = RuleEngine::test_rule(
        &RuleTestRequest {
            preset_id: None,
            preset_override: Some(lore_preset.clone()),
            fid: None,
            forum_name: TEST_FNAME.to_string(),
            thread_title: "收米教学".to_string(),
            parent_content: None,
            content: "私信收米".to_string(),
            author_name: "user".to_string(),
            author_level: 1,
            author_ip: "北京".to_string(),
            run_model: false,
        },
        &lore_preset,
        &cleaners,
        &[lore],
        None,
        None,
    )
    .await
    .unwrap();
    let preview_joined = lore_hit
        .prompt_blocks
        .iter()
        .map(|b| b.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        preview_joined.contains("收米") && preview_joined.contains("收费/收款引流"),
        "expected lore glossary expansion in prompt preview, got: {preview_joined}"
    );
}

#[tokio::test]
async fn rule_preset_crud_scoping_toggle_and_export_import() {
    let env = E2eEnv::new().await;

    // Create forum-scoped preset via REST API.
    let scoped = make_patrol_preset(
        "",
        "仅本吧广告规则",
        vec!["代刷测试"],
        vec![],
        vec![TEST_FID],
        false,
        false,
        "review",
        0.9,
        0.5,
    );
    let created = env
        .post("/api/rules/presets", serde_json::to_value(&scoped).unwrap())
        .await;
    assert_eq!(created.status, StatusCode::OK, "create preset: {}", created.body);
    let created_id = created.data()["id"].as_str().unwrap().to_string();

    // Create global preset (empty forum_fids).
    let global = make_patrol_preset(
        "",
        "全局广告规则",
        vec!["全局违规词"],
        vec![],
        vec![],
        false,
        false,
        "review",
        0.9,
        0.5,
    );
    let created_global = env
        .post("/api/rules/presets", serde_json::to_value(&global).unwrap())
        .await;
    assert_eq!(created_global.status, StatusCode::OK);
    let global_id = created_global.data()["id"].as_str().unwrap().to_string();

    // Patrol on OTHER_FID must trigger ONLY the global rule, NOT the TEST_FID-scoped rule.
    env.baidu.set_threads(
        OTHER_FID,
        vec![make_thread(
            OTHER_FID,
            51001,
            "代刷测试标题",
            "普通正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let r_other = env
        .post(&format!("/api/patrol/trigger/{OTHER_FID}"), json!({}))
        .await;
    assert_eq!(r_other.status, StatusCode::OK);
    assert_eq!(
        r_other.data()["review_added"].as_u64(),
        Some(0),
        "TEST_FID-scoped rule must not fire on OTHER_FID"
    );

    // Patrol on TEST_FID triggers the scoped rule.
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            51002,
            "代刷测试标题",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let r_test = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(r_test.status, StatusCode::OK);
    assert_eq!(r_test.data()["review_added"].as_u64(), Some(1));

    // Disable the scoped preset via PUT and verify a fresh thread is NOT queued.
    let mut updated_preset: RulePreset = serde_json::from_value(created.data().clone()).unwrap();
    updated_preset.enabled = false;
    let upd = env
        .put(
            &format!("/api/rules/presets/{created_id}"),
            serde_json::to_value(&updated_preset).unwrap(),
        )
        .await;
    assert_eq!(upd.status, StatusCode::OK);
    assert_eq!(upd.data()["enabled"].as_bool(), Some(false));

    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            51003,
            "代刷测试新帖",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let r_disabled = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(r_disabled.status, StatusCode::OK);
    assert_eq!(
        r_disabled.data()["review_added"].as_u64(),
        Some(0),
        "disabled preset must not fire"
    );

    // Export and import round-trip skips builtin items.
    let exported = env.get("/api/rules/export").await;
    assert_eq!(exported.status, StatusCode::OK);
    let imported = env
        .post("/api/rules/import", exported.data().clone())
        .await;
    assert_eq!(imported.status, StatusCode::OK, "import failed: {}", imported.body);
    assert!(
        imported.data()["skipped_builtins"].as_u64().unwrap_or(0) >= 1,
        "builtin presets must be skipped during import"
    );

    // Delete both custom presets and verify persistence.
    assert_eq!(
        env.delete(&format!("/api/rules/presets/{created_id}")).await.status,
        StatusCode::OK
    );
    assert_eq!(
        env.delete(&format!("/api/rules/presets/{global_id}")).await.status,
        StatusCode::OK
    );
    let list_after = env.get("/api/rules/presets").await;
    let ids: Vec<&str> = list_after
        .data()
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(!ids.contains(&created_id.as_str()));
    assert!(!ids.contains(&global_id.as_str()));
}

#[tokio::test]
async fn rule_engine_modes_dry_run_review_auto_execute_and_no_action_escalation() {
    let env = E2eEnv::new().await;
    let llm = MockLlmServer::start(MockLlmServer::openai_verdict_body(
        true,
        "spam_ad",
        0.96,
        "delete_and_block",
        "高置信广告",
    ))
    .await;
    env.register_llm_provider("llm-modes", &llm.base_url).await;
    env.set_routing(Some("llm-modes"), None, None).await;

    // Case A: dry_run = true -> DryRunMatched, ZERO Baidu writes.
    let dry_preset = make_patrol_preset(
        "p-dry",
        "演练模式",
        vec!["演练词"],
        vec![],
        vec![TEST_FID],
        true,
        true,
        "delete_and_block",
        0.85,
        0.5,
    );
    env.state.store.upsert_rule_preset(&dry_preset).await.unwrap();
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            52001,
            "演练词广告",
            "加我",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let dry_run = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(dry_run.status, StatusCode::OK);
    assert_eq!(dry_run.data()["dry_run_matched"].as_u64(), Some(1));
    assert_eq!(dry_run.data()["auto_executed"].as_u64(), Some(0));
    assert!(env.baidu.writes().is_empty(), "dry_run must execute zero writes");

    // Case B: review-only preset MUST NOT escalate even if LLM outputs delete_and_block (0.99).
    env.state.read_cache.refresh_threads(TEST_FID);
    let mut rev_preset = dry_preset.clone();
    rev_preset.dry_run = false;
    rev_preset.action.moderation_action = "review".to_string();
    env.state.store.upsert_rule_preset(&rev_preset).await.unwrap();
    env.state.clear_decision_caches();
    llm.push_response(
        StatusCode::OK,
        MockLlmServer::openai_verdict_body(true, "spam_ad", 0.99, "delete_and_block", "试图越权"),
    );
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            52002,
            "演练词越权测试",
            "加我",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let rev_run = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(rev_run.status, StatusCode::OK);
    assert_eq!(rev_run.data()["review_added"].as_u64(), Some(1));
    assert_eq!(rev_run.data()["auto_executed"].as_u64(), Some(0));
    assert!(
        env.baidu.writes().is_empty(),
        "model must not escalate review-only preset to write actions"
    );

    // Case C: active auto_execute with delete_and_block + high confidence executes del_thread & block.
    env.state.read_cache.refresh_threads(TEST_FID);
    let mut auto_preset = rev_preset.clone();
    auto_preset.action.moderation_action = "delete_and_block".to_string();
    auto_preset.auto_execute_confidence = 0.85;
    env.state.store.upsert_rule_preset(&auto_preset).await.unwrap();
    env.state.clear_decision_caches();
    llm.push_response(
        StatusCode::OK,
        MockLlmServer::openai_verdict_body(true, "spam_ad", 0.96, "delete_and_block", "确认广告"),
    );
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            52003,
            "演练词自动处置",
            "加我",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let auto_run = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(auto_run.status, StatusCode::OK);
    assert_eq!(auto_run.data()["auto_executed"].as_u64(), Some(1));
    let writes = env.baidu.writes();
    let actions: Vec<&str> = writes.iter().map(|w| w.action.as_str()).collect();
    assert!(actions.contains(&"del_thread"), "expected del_thread, got {:?}", actions);
    assert!(actions.contains(&"block"), "expected block, got {:?}", actions);

    // Unit-level confirmation: protected user context returns Skipped directly.
    let outcome = RuleEngine::evaluate_patrol_item(
        &make_eval_ctx("演练词", "正文", TEST_FID, true),
        &auto_preset,
        &default_cleaners(),
        &[],
        &CircuitBreaker::default(),
        None,
        None,
        Utc::now(),
    )
    .await
    .unwrap();
    assert!(matches!(outcome, PatrolOutcome::Skipped { .. }));
}

// =============================================================================
// 2. Auto-Patrol End-to-End Pipeline
// =============================================================================

#[tokio::test]
async fn patrol_run_now_fetches_evaluates_and_queues_pending_review() {
    let env = E2eEnv::new().await;
    let llm = MockLlmServer::start(MockLlmServer::openai_verdict_body(
        true,
        "spam_ad",
        0.72,
        "delete",
        "疑似引流待人工确认",
    ))
    .await;
    env.register_llm_provider("llm-patrol", &llm.base_url).await;
    env.set_routing(Some("llm-patrol"), None, None).await;

    let preset = make_patrol_preset(
        "p-patrol-1",
        "自动巡检入箱",
        vec!["刷单兼职"],
        vec![],
        vec![TEST_FID],
        false,
        true,
        "delete",
        0.95, // 0.72 < 0.95 -> queued to pending review
        0.5,
    );
    env.state.store.upsert_rule_preset(&preset).await.unwrap();
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            53001,
            "日结刷单兼职",
            "联系我",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );

    let run = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(run.status, StatusCode::OK, "trigger failed: {}", run.body);
    assert_eq!(run.data()["scanned"].as_u64(), Some(1));
    assert_eq!(run.data()["llm_calls"].as_u64(), Some(1));
    assert_eq!(run.data()["review_added"].as_u64(), Some(1));
    assert_eq!(run.data()["auto_executed"].as_u64(), Some(0));
    assert!(env.baidu.writes().is_empty(), "queued item must not write to Baidu");

    let reviews = env.get("/api/reviews?status=pending").await;
    assert_eq!(reviews.status, StatusCode::OK);
    let items = reviews.data().as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["tid"].as_i64(), Some(53001));
    assert_eq!(items[0]["status"].as_str(), Some("pending"));

    let status = env.get("/api/patrol/status").await;
    assert_eq!(status.status, StatusCode::OK);
    assert!(
        !status.data()["recent_runs"].as_array().unwrap().is_empty(),
        "expected patrol run history recorded"
    );
}

#[tokio::test]
async fn patrol_replay_forum_dry_run_executes_zero_baidu_writes() {
    let env = E2eEnv::new().await;
    let llm = MockLlmServer::start(MockLlmServer::openai_verdict_body(
        true,
        "spam_ad",
        0.99,
        "delete_and_block",
        "回放命中高置信广告",
    ))
    .await;
    env.register_llm_provider("llm-replay", &llm.base_url).await;
    env.set_routing(Some("llm-replay"), None, None).await;

    let preset = make_patrol_preset(
        "p-replay",
        "回放规则",
        vec!["外挂脚本"],
        vec![],
        vec![TEST_FID],
        false,
        true,
        "delete_and_block",
        0.8,
        0.5,
    );
    env.state.store.upsert_rule_preset(&preset).await.unwrap();
    env.baidu.set_threads(
        TEST_FID,
        vec![
            make_thread(
                TEST_FID,
                54001,
                "稳定外挂脚本出售",
                "私聊",
                SPAMMER_PORTRAIT,
                SPAMMER_USER_ID,
                "广告哥",
                false,
            ),
            make_thread(
                TEST_FID,
                54002,
                "正常讨论帖",
                "天气不错",
                SPAMMER_PORTRAIT,
                SPAMMER_USER_ID,
                "普通人",
                false,
            ),
        ],
    );

    let replay = env
        .post(
            "/api/rules/replay-forum",
            json!({
                "fid": TEST_FID,
                "forum_name": TEST_FNAME,
                "preset_id": "p-replay",
                "limit": 10,
                "run_model_for_changed": true,
                "max_model_calls": 5
            }),
        )
        .await;
    assert_eq!(replay.status, StatusCode::OK, "replay failed: {}", replay.body);
    let results = replay.data()["items"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert!(
        env.baidu.writes().is_empty(),
        "replay-forum MUST execute zero Baidu writes, got {:?}",
        env.baidu.writes()
    );
    assert_eq!(
        llm.call_count(),
        1,
        "only the matching thread should invoke LLM during replay"
    );
}

#[tokio::test]
async fn pending_review_approve_reject_and_double_approve_conflict() {
    let env = E2eEnv::new().await;
    let now = Utc::now();
    let item_approve = ReviewQueueItem {
        id: "rev-approve-1".to_string(),
        fid: TEST_FID,
        fname: TEST_FNAME.to_string(),
        tid: 55001,
        pid: None,
        cid: None,
        floor: None,
        portrait: SPAMMER_PORTRAIT.to_string(),
        author_name: "广告哥".to_string(),
        author_level: 2,
        thread_title: "广告帖1".to_string(),
        content: "加微信".to_string(),
        preset_name: "广告规则".to_string(),
        matched_lore_titles: Vec::new(),
        category: "spam_ad".to_string(),
        confidence: 0.9,
        reason: "广告确认".to_string(),
        suggested_action: "delete_and_block".to_string(),
        suggested_block_days: Some(3),
        status: ReviewItemStatus::Pending,
        account_id: Some(env.account_id.clone()),
        created_at: now,
    };
    let mut item_dismiss = item_approve.clone();
    item_dismiss.id = "rev-dismiss-1".to_string();
    item_dismiss.tid = 55002;
    env.state.store.upsert_review(&item_approve).await.unwrap();
    env.state.store.upsert_review(&item_dismiss).await.unwrap();

    // Approve first item with delete + block.
    let ok_approve = env
        .post(
            "/api/reviews/rev-approve-1/decide",
            json!({ "decision": "approve", "block_days": 3, "reason": "广告确认" }),
        )
        .await;
    assert_eq!(ok_approve.status, StatusCode::OK, "approve failed: {}", ok_approve.body);
    assert_eq!(ok_approve.data()["status"].as_str(), Some("approved"));
    let writes_after_approve = env.baidu.writes();
    assert!(
        writes_after_approve.iter().any(|w| w.action == "del_thread" && w.tid == Some(55001)),
        "expected del_thread on 55001, got {:?}",
        writes_after_approve
    );
    assert!(
        writes_after_approve
            .iter()
            .any(|w| w.action == "block" && w.portrait.as_deref() == Some(SPAMMER_PORTRAIT)),
        "expected block on spammer, got {:?}",
        writes_after_approve
    );
    let write_count_after_first = writes_after_approve.len();

    // Re-approving the already-approved item must return 409 Conflict and perform ZERO extra writes.
    let dup = env
        .post(
            "/api/reviews/rev-approve-1/decide",
            json!({ "decision": "approve_block", "block_days": 3 }),
        )
        .await;
    assert_eq!(dup.status, StatusCode::CONFLICT, "double approve must conflict: {}", dup.body);
    assert_eq!(env.baidu.writes().len(), write_count_after_first);

    // Dismissing the second item executes ZERO writes and prevents subsequent approval.
    let dismissed = env
        .post(
            "/api/reviews/rev-dismiss-1/decide",
            json!({ "decision": "dismiss", "reason": "误报" }),
        )
        .await;
    assert_eq!(dismissed.status, StatusCode::OK);
    assert_eq!(dismissed.data()["status"].as_str(), Some("dismissed"));
    assert_eq!(env.baidu.writes().len(), write_count_after_first);

    let approve_after_dismiss = env
        .post(
            "/api/reviews/rev-dismiss-1/decide",
            json!({ "decision": "approve_delete" }),
        )
        .await;
    assert_eq!(approve_after_dismiss.status, StatusCode::CONFLICT);
    assert_eq!(env.baidu.writes().len(), write_count_after_first);
}

#[tokio::test]
async fn pending_review_protected_user_block_denied_and_delete_gap_documented() {
    let env = E2eEnv::new().await;
    env.whitelist_user(WHITELIST_PORTRAIT).await;

    let item_block = ReviewQueueItem {
        id: "rev-protected-1".to_string(),
        fid: TEST_FID,
        fname: TEST_FNAME.to_string(),
        tid: 55100,
        pid: None,
        cid: None,
        floor: None,
        portrait: WHITELIST_PORTRAIT.to_string(),
        author_name: "白名单用户".to_string(),
        author_level: 5,
        thread_title: "白名单用户的帖子".to_string(),
        content: "误报内容".to_string(),
        preset_name: "规则".to_string(),
        matched_lore_titles: Vec::new(),
        category: "spam_ad".to_string(),
        confidence: 0.85,
        reason: "误报测试".to_string(),
        suggested_action: "delete_and_block".to_string(),
        suggested_block_days: Some(3),
        status: ReviewItemStatus::Pending,
        account_id: Some(env.account_id.clone()),
        created_at: Utc::now(),
    };
    let mut item_del = item_block.clone();
    item_del.id = "rev-protected-del-1".to_string();
    item_del.tid = 55101;
    env.state.store.upsert_review(&item_block).await.unwrap();
    env.state.store.upsert_review(&item_del).await.unwrap();

    // 1. approve_block calls execute_block_request -> protected_target_reason denies the block!
    let block_res = env
        .post(
            "/api/reviews/rev-protected-1/decide",
            json!({ "decision": "approve_block", "block_days": 3, "reason": "误封测试" }),
        )
        .await;
    assert_eq!(
        block_res.status,
        StatusCode::BAD_REQUEST,
        "protected user block must be denied, got {}: {}",
        block_res.status,
        block_res.body
    );
    assert!(
        env.baidu.writes().is_empty(),
        "denied approve_block must produce ZERO Baidu writes, got {:?}",
        env.baidu.writes()
    );

    // 2. W5 Bug #1 fixed: `approve_delete` / `approve` / `override` also check
    //    `state.protected_target_reason(...)` and deny deleting protected users' threads.
    let del_res = env
        .post(
            "/api/reviews/rev-protected-del-1/decide",
            json!({ "decision": "approve_delete", "reason": "误删测试" }),
        )
        .await;
    assert_eq!(
        del_res.status,
        StatusCode::BAD_REQUEST,
        "protected user delete must be denied, got {}: {}",
        del_res.status,
        del_res.body
    );
    let writes = env.baidu.writes();
    assert!(
        writes.is_empty(),
        "denied approve_delete must produce ZERO Baidu writes, got {writes:?}"
    );
}

#[tokio::test]
async fn patrol_thread_dedup_prevents_re_llm_and_duplicate_reviews() {
    let env = E2eEnv::new().await;
    let llm = MockLlmServer::start(MockLlmServer::openai_verdict_body(
        true,
        "spam_ad",
        0.70,
        "review",
        "需人工复核",
    ))
    .await;
    env.register_llm_provider("llm-dedup", &llm.base_url).await;
    env.set_routing(Some("llm-dedup"), None, None).await;

    let preset = make_patrol_preset(
        "p-dedup",
        "防重规则",
        vec!["重复测试"],
        vec![],
        vec![TEST_FID],
        false,
        true,
        "review",
        0.95,
        0.5,
    );
    env.state.store.upsert_rule_preset(&preset).await.unwrap();
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            56001,
            "重复测试帖",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );

    let first = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.data()["review_added"].as_u64(), Some(1));
    assert_eq!(llm.call_count(), 1);

    let second = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(second.status, StatusCode::OK);
    assert_eq!(second.data()["review_added"].as_u64(), Some(0));
    assert_eq!(
        llm.call_count(),
        1,
        "second patrol on already-judged thread must NOT re-call LLM"
    );

    let reviews = env.get("/api/reviews?status=pending").await;
    assert_eq!(reviews.data().as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn patrol_global_pause_and_resume() {
    let env = E2eEnv::new().await;
    let preset = make_patrol_preset(
        "p-pause",
        "暂停测试",
        vec!["暂停关键词"],
        vec![],
        vec![TEST_FID],
        false,
        false,
        "review",
        0.9,
        0.5,
    );
    env.state.store.upsert_rule_preset(&preset).await.unwrap();
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            57001,
            "暂停关键词测试",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );

    let paused = env
        .post("/api/patrol/pause", json!({ "paused": true }))
        .await;
    assert_eq!(paused.status, StatusCode::OK);
    assert_eq!(
        env.get("/api/patrol/status").await.data()["paused"].as_bool(),
        Some(true)
    );

    let before_fetches = env.baidu.thread_fetches();
    let run_paused = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(run_paused.status, StatusCode::OK);
    assert_eq!(run_paused.data()["scanned"].as_u64(), Some(0));
    assert_eq!(run_paused.data()["review_added"].as_u64(), Some(0));
    assert_eq!(env.baidu.thread_fetches(), before_fetches, "paused patrol must not fetch threads");
    assert!(env.baidu.writes().is_empty());

    let resumed = env.post("/api/patrol/resume", json!({})).await;
    assert_eq!(resumed.status, StatusCode::OK);
    let run_resumed = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(run_resumed.status, StatusCode::OK);
    assert_eq!(run_resumed.data()["scanned"].as_u64(), Some(1));
    assert_eq!(run_resumed.data()["review_added"].as_u64(), Some(1));
}

// =============================================================================
// 3. Dual-Model Routing/Failover, LLM Resilience & Outbound Secret Redaction
// =============================================================================

#[tokio::test]
async fn llm_routing_failover_on_500_vs_missing_confidence_escalation() {
    let env = E2eEnv::new().await;
    let fast_llm = MockLlmServer::start(MockLlmServer::openai_verdict_body(
        true,
        "spam_ad",
        0.96,
        "review",
        "clear hit",
    ))
    .await;
    let deep_llm = MockLlmServer::start(MockLlmServer::openai_verdict_body(
        true,
        "spam_ad",
        0.94,
        "review",
        "secondary verdict",
    ))
    .await;
    env.register_llm_provider("fast-p", &fast_llm.base_url).await;
    env.register_llm_provider("deep-p", &deep_llm.base_url).await;
    env.set_routing(Some("fast-p"), Some("deep-p"), Some("deep-p"))
        .await;

    let preset = make_patrol_preset(
        "p-dual",
        "双模型路由测试",
        vec!["双模词"],
        vec![],
        vec![TEST_FID],
        false,
        true,
        "review",
        0.90,
        0.50,
    );
    env.state.store.upsert_rule_preset(&preset).await.unwrap();

    // Part A: Clear hit on primary -> secondary receives 0 calls.
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            58001,
            "双模词清晰命中",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let r1 = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(r1.status, StatusCode::OK);
    assert_eq!(fast_llm.call_count(), 1);
    assert_eq!(deep_llm.call_count(), 0);

    // Part B: Low-confidence/uncertain verdict (0.65 < 0.90) from primary.
    env.state.read_cache.refresh_threads(TEST_FID);
    // REAL ARCHITECTURAL GAP: `RoutedLlmClient` only fails over on errors/cooldowns;
    // there is NO confidence-based escalation from `fast_filter_provider_id` to
    // `deep_review_provider_id` (`crates/engine/src/llm/routing.rs` & `evaluator.rs`).
    fast_llm.push_response(
        StatusCode::OK,
        MockLlmServer::openai_verdict_body(true, "spam_ad", 0.65, "review", "uncertain"),
    );
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            58002,
            "双模词低置信",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let r2 = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(r2.status, StatusCode::OK);
    assert_eq!(r2.data()["review_added"].as_u64(), Some(1));
    assert_eq!(fast_llm.call_count(), 2);
    assert_eq!(
        deep_llm.call_count(),
        0,
        "currently no confidence escalation to deep_review_provider_id exists"
    );

    // Part C: Primary returns sustained HTTP 500 across `MAX_RETRY_ATTEMPTS` ->
    // transparent failover to `fallback_provider_id` (`deep-p`).
    env.state.read_cache.refresh_threads(TEST_FID);
    for _ in 0..4 {
        fast_llm.push_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": "upstream outage" }).to_string(),
        );
    }
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            58003,
            "双模词主模型故障",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let r3 = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(r3.status, StatusCode::OK);
    assert_eq!(r3.data()["review_added"].as_u64(), Some(1));
    assert_eq!(
        deep_llm.call_count(),
        1,
        "fallback provider MUST be invoked when primary returns HTTP 500"
    );
}

#[tokio::test]
async fn llm_malformed_json_http_500_and_invalid_action_handled_safely() {
    let env = E2eEnv::new().await;
    let llm = MockLlmServer::start("{}").await;
    env.register_llm_provider("llm-resilience", &llm.base_url).await;
    env.set_routing(Some("llm-resilience"), None, None).await;

    let preset = make_patrol_preset(
        "p-resilience",
        "容错自动处置规则",
        vec!["容错测试"],
        vec![],
        vec![TEST_FID],
        false,
        true,
        "delete_and_block",
        0.80,
        0.50,
    );
    env.state.store.upsert_rule_preset(&preset).await.unwrap();

    // A: HTTP 500 with no fallback -> no panic, zero Baidu writes.
    llm.set_default_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({ "error": "boom" }).to_string(),
    );
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            59001,
            "容错测试500",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let r500 = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(r500.status, StatusCode::OK);
    assert!(env.baidu.writes().is_empty(), "HTTP 500 must not trigger any write");
    assert!(
        !env.state
            .store
            .is_patrol_seen(&format!("t:{TEST_FID}:59001"))
            .await
            .unwrap(),
        "transient LLM 500 leaves thread unseen for retry"
    );

    // B: Malformed JSON content -> no panic, zero Baidu writes.
    llm.set_default_response(
        StatusCode::OK,
        MockLlmServer::openai_raw_content_body("not json at all {{{{"),
    );
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            59002,
            "容错测试乱码JSON",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let rbad = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(rbad.status, StatusCode::OK);
    assert!(env.baidu.writes().is_empty(), "malformed JSON must not trigger any write");

    // C: Valid JSON with hallucinated invalid action -> safely downgraded to SendToReview, zero writes.
    llm.set_default_response(
        StatusCode::OK,
        MockLlmServer::openai_verdict_body(
            true,
            "spam_ad",
            0.99,
            "nuke_entire_forum",
            "invalid action",
        ),
    );
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            59003,
            "容错测试非法动作",
            "正文",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );
    let rinv = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(rinv.status, StatusCode::OK);
    assert_eq!(rinv.data()["auto_executed"].as_u64(), Some(0));
    assert_eq!(rinv.data()["review_added"].as_u64(), Some(1));
    assert!(
        env.baidu.writes().is_empty(),
        "invalid suggested_action must NEVER auto-execute"
    );
}

#[tokio::test]
async fn outbound_llm_requests_redact_all_secret_sentinels() {
    let env = E2eEnv::new().await;
    let llm = MockLlmServer::start(MockLlmServer::openai_verdict_body(
        true,
        "spam_ad",
        0.78,
        "review",
        "safe verdict",
    ))
    .await;
    env.register_llm_provider("llm-privacy", &llm.base_url).await;
    env.set_routing(Some("llm-privacy"), None, None).await;

    let preset = make_patrol_preset(
        "p-privacy",
        "隐私脱敏验证",
        vec!["脱敏测试"],
        vec![],
        vec![TEST_FID],
        false,
        true,
        "review",
        0.95,
        0.5,
    );
    env.state.store.upsert_rule_preset(&preset).await.unwrap();
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            60001,
            "脱敏测试帖子",
            "普通正文内容",
            SPAMMER_PORTRAIT,
            SPAMMER_USER_ID,
            "广告哥",
            false,
        )],
    );

    // 1. Patrol trigger invoking LLM.
    let p = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(p.status, StatusCode::OK);

    // 2. Replay-forum invoking LLM.
    let rp = env
        .post(
            "/api/rules/replay-forum",
            json!({
                "fid": TEST_FID,
                "forum_name": TEST_FNAME,
                "preset_id": "p-privacy",
                "limit": 5,
                "run_model_for_changed": true,
                "max_model_calls": 5
            }),
        )
        .await;
    assert_eq!(rp.status, StatusCode::OK);

    // 3. Inspect-item invoking LLM.
    let insp = env
        .post(
            "/api/rules/inspect-item",
            json!({
                "preset_id": "p-privacy",
                "fid": TEST_FID,
                "forum_name": TEST_FNAME,
                "thread_title": "脱敏测试单条",
                "parent_content": "",
                "content": "检查出站请求头与正文",
                "content_type": "thread",
                "author_name": "路人",
                "author_level": 2,
                "author_ip": "上海",
                "run_model": true
            }),
        )
        .await;
    assert_eq!(insp.status, StatusCode::OK);

    assert!(
        llm.call_count() >= 3,
        "expected >=3 outbound LLM calls captured, got {}",
        llm.call_count()
    );
    llm.assert_no_secrets_leaked(&[SENTINEL_BDUSS, SENTINEL_STOKEN, SENTINEL_LOCAL_TOKEN]);
}

// =============================================================================
// 4. Batch Ban & Loop Ban Anti-Misban Guardrails
// =============================================================================

#[tokio::test]
async fn protected_whitelist_user_skipped_across_patrol_batch_and_loop_ban() {
    let env = E2eEnv::new().await;
    env.whitelist_user(WHITELIST_PORTRAIT).await;

    // 1. Patrol auto-execute skips whitelisted user (0 del_thread, 0 block).
    let preset = make_patrol_preset(
        "p-wl",
        "白名单保护巡检",
        vec!["白名单触发"],
        vec![],
        vec![TEST_FID],
        false,
        false,
        "delete_and_block",
        0.5,
        0.2,
    );
    env.state.store.upsert_rule_preset(&preset).await.unwrap();
    env.baidu.set_threads(
        TEST_FID,
        vec![make_thread(
            TEST_FID,
            61001,
            "白名单触发标题",
            "白名单用户发言",
            WHITELIST_PORTRAIT,
            WHITELIST_USER_ID,
            "白名单用户",
            false,
        )],
    );
    let patrol = env
        .post(&format!("/api/patrol/trigger/{TEST_FID}"), json!({}))
        .await;
    assert_eq!(patrol.status, StatusCode::OK);
    assert_eq!(patrol.data()["auto_executed"].as_u64(), Some(0));
    assert!(env.baidu.writes().is_empty(), "patrol must skip whitelisted user");

    // 2. Batch ban skips whitelisted user and still bans the real spammer.
    let batch = env
        .post(
            "/api/batch-jobs",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "fname": TEST_FNAME,
                "day": 3,
                "reason": "批量清理广告",
                "targets": [WHITELIST_PORTRAIT, SPAMMER_PORTRAIT]
            }),
        )
        .await;
    assert_eq!(batch.status, StatusCode::OK, "batch create failed: {}", batch.body);
    let job_id = batch.data()["id"].as_str().unwrap().to_string();
    let final_job = env.wait_for_batch_terminal(&job_id).await;
    let wl_item = final_job
        .items
        .iter()
        .find(|i| i.portrait.contains(WHITELIST_PORTRAIT) || i.raw_input.contains(WHITELIST_PORTRAIT))
        .unwrap();
    assert_eq!(wl_item.status, "skipped_protected");
    let sp_item = final_job
        .items
        .iter()
        .find(|i| i.portrait.contains(SPAMMER_PORTRAIT) || i.raw_input.contains(SPAMMER_PORTRAIT))
        .unwrap();
    assert_eq!(sp_item.status, "ok");
    let writes = env.baidu.writes();
    assert!(!writes.iter().any(|w| w.portrait.as_deref() == Some(WHITELIST_PORTRAIT)));
    assert_eq!(
        writes
            .iter()
            .filter(|w| w.action == "block" && w.portrait.as_deref() == Some(SPAMMER_PORTRAIT))
            .count(),
        1
    );

    // 3. Loop ban creation rejects whitelisted user.
    let lb_create = env
        .post(
            "/api/loop-bans",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "target": WHITELIST_PORTRAIT,
                "day": 3,
                "interval_hours": 12,
                "reason": "不应创建"
            }),
        )
        .await;
    assert_eq!(lb_create.status, StatusCode::FORBIDDEN, "loop ban must block whitelist: {}", lb_create.body);

    // 4. Loop ban created BEFORE user was whitelisted pauses & skips on due tick.
    env.baidu.clear_writes();
    let lb_ok = env
        .post(
            "/api/loop-bans",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "target": SPAMMER_PORTRAIT,
                "day": 3,
                "interval_hours": 12,
                "reason": "先建后白",
                "run_immediately": false
            }),
        )
        .await;
    assert_eq!(lb_ok.status, StatusCode::OK);
    let lb_id = lb_ok.data()["id"].as_str().unwrap().to_string();
    env.whitelist_user(SPAMMER_PORTRAIT).await;
    let mut task = env.state.store.get_loop_ban(&lb_id).await.unwrap().unwrap();
    task.next_run_at = Utc::now() - chrono::Duration::minutes(5);
    env.state.store.upsert_loop_ban(&task).await.unwrap();
    env.run_due_loop_bans().await;
    assert!(env.baidu.writes().is_empty(), "due loop ban must not ban newly-whitelisted user");
    let after = env.state.store.get_loop_ban(&lb_id).await.unwrap().unwrap();
    assert_eq!(after.status, LoopBanStatus::ErrorPaused);
}

#[tokio::test]
async fn self_ban_and_fellow_moderator_protection_all_paths() {
    let env = E2eEnv::new().await;

    // 1. Direct moderation block endpoint blocks self and fellow moderator.
    for target in [SELF_PORTRAIT, FELLOW_BAWU_PORTRAIT] {
        let resp = env
            .post(
                "/api/moderation/block",
                json!({
                    "account_id": env.account_id,
                    "fids": [TEST_FID],
                    "target": target,
                    "day": 1,
                    "reason": "误封测试"
                }),
            )
            .await;
        assert!(
            resp.status == StatusCode::OK || resp.status == StatusCode::FORBIDDEN || resp.status == StatusCode::BAD_REQUEST,
            "unexpected status for {target}: {} {}",
            resp.status,
            resp.body
        );
        if resp.status == StatusCode::OK {
            let results = resp.data().as_array().unwrap();
            assert!(!results[0]["ok"].as_bool().unwrap_or(true), "direct block must deny {target}");
        }
    }
    assert!(env.baidu.writes().is_empty());

    // 2. Batch ban skips self & fellow moderator.
    let batch = env
        .post(
            "/api/batch-jobs",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "fname": TEST_FNAME,
                "day": 1,
                "reason": "误封批测",
                "targets": [SELF_PORTRAIT, FELLOW_BAWU_PORTRAIT]
            }),
        )
        .await;
    assert_eq!(batch.status, StatusCode::OK);
    let final_job = env
        .wait_for_batch_terminal(batch.data()["id"].as_str().unwrap())
        .await;
    for item in &final_job.items {
        assert_eq!(item.status, "skipped_protected", "expected skipped_protected for {}", item.raw_input);
    }
    assert!(env.baidu.writes().is_empty());

    // 3. Loop ban creation rejects self & fellow moderator.
    for target in [SELF_PORTRAIT, FELLOW_BAWU_PORTRAIT] {
        let lb = env
            .post(
                "/api/loop-bans",
                json!({
                    "account_id": env.account_id,
                    "fid": TEST_FID,
                    "target": target,
                    "day": 1,
                    "interval_hours": 12,
                    "reason": "误封循封"
                }),
            )
            .await;
        assert_eq!(lb.status, StatusCode::FORBIDDEN, "loop ban must reject {target}: {}", lb.body);
    }
    assert!(env.baidu.writes().is_empty());

    // 4. Fail-closed when get_bawu_info fails on an uncached forum (`OTHER_FID = 9002`).
    env.baidu.set_fail_bawu(true);
    let fail_closed_uncached = env
        .post(
            "/api/loop-bans",
            json!({
                "account_id": env.account_id,
                "fid": OTHER_FID,
                "target": SPAMMER_PORTRAIT,
                "day": 1,
                "interval_hours": 12,
                "reason": "吧务列表失败"
            }),
        )
        .await;
    assert_ne!(
        fail_closed_uncached.status,
        StatusCode::OK,
        "must fail closed when bawu roster lookup fails on uncached forum: {}",
        fail_closed_uncached.body
    );
    assert!(
        env.baidu.writes().is_empty(),
        "fail-closed loop ban must execute ZERO Baidu writes"
    );

    // Document stale-cache caveat: `TEST_FID` was queried earlier in this test, so
    // `CachedTiebaGateway::get_bawu_info` serves the cached roster for 300s (DEFAULT_FORUM_META_TTL).
    let warm_cache = env
        .post(
            "/api/loop-bans",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "target": SPAMMER_PORTRAIT,
                "day": 1,
                "interval_hours": 12,
                "reason": "warm cache observation"
            }),
        )
        .await;
    assert_eq!(
        warm_cache.status,
        StatusCode::OK,
        "warm 300s bawu cache serves previously fetched roster despite upstream error"
    );
}

#[tokio::test]
async fn batch_ban_dedup_alias_gap_size_limit_gap_and_no_cancel_route() {
    let env = E2eEnv::new().await;

    // 1. Exact duplicate targets are deduplicated -> 1 block call.
    let exact_dup = env
        .post(
            "/api/batch-jobs",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "fname": TEST_FNAME,
                "day": 1,
                "reason": "去重测试",
                "targets": [SPAMMER_PORTRAIT, SPAMMER_PORTRAIT]
            }),
        )
        .await;
    assert_eq!(exact_dup.status, StatusCode::OK);
    let job1 = env
        .wait_for_batch_terminal(exact_dup.data()["id"].as_str().unwrap())
        .await;
    assert_eq!(job1.items.len(), 1);
    assert_eq!(env.baidu.writes().len(), 1);

    // 2. REAL BUG (crates/server/src/state/batch_loop_ban.rs:348,402):
    // `seen_portraits` is checked BEFORE `resolve_user`, and is NEVER checked/inserted
    // after resolving aliases into canonical `user.portrait`! Two aliases for the same
    // user both execute `block`.
    env.baidu.clear_writes();
    let alias_dup = env
        .post(
            "/api/batch-jobs",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "fname": TEST_FNAME,
                "day": 1,
                "reason": "别名去重测试",
                "targets": ["alias_a", "alias_b"]
            }),
        )
        .await;
    assert_eq!(alias_dup.status, StatusCode::OK);
    let job2 = env
        .wait_for_batch_terminal(alias_dup.data()["id"].as_str().unwrap())
        .await;
    assert_eq!(job2.items.len(), 2);
    let same_user_blocks = env
        .baidu
        .writes()
        .iter()
        .filter(|w| w.action == "block" && w.portrait.as_deref() == Some(SAME_PORTRAIT))
        .count();
    assert_eq!(
        same_user_blocks, 1,
        "D3-05 fixed: resolved alias targets must deduplicate to a single block"
    );

    // 3. W5 Gap #3 fixed: create_batch_job enforces MAX_BATCH_BAN_ITEMS (200).
    let over_cap_targets: Vec<String> = (0..201)
        .map(|i| format!("tb.1.overcap_user_{i}"))
        .collect();
    let over_cap_resp = env
        .post(
            "/api/batch-jobs",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "fname": TEST_FNAME,
                "day": 1,
                "reason": "上限检查",
                "targets": over_cap_targets
            }),
        )
        .await;
    assert_eq!(
        over_cap_resp.status,
        StatusCode::BAD_REQUEST,
        "201 targets must be rejected by MAX_BATCH_BAN_ITEMS=200, got {}: {}",
        over_cap_resp.status,
        over_cap_resp.body
    );

    let many_targets: Vec<String> = (0..120)
        .map(|i| format!("tb.1.bulk_user_{i}"))
        .collect();
    let bulk_resp = env
        .post(
            "/api/batch-jobs",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "fname": TEST_FNAME,
                "day": 1,
                "reason": "上限检查",
                "targets": many_targets
            }),
        )
        .await;
    assert_eq!(
        bulk_resp.status,
        StatusCode::OK,
        "120 targets within cap should be accepted: {}",
        bulk_resp.body
    );
    let bulk_id = bulk_resp.data()["id"].as_str().unwrap().to_string();

    // 4. W5 Gap #4 fixed: cancel endpoint exists and returns 200 OK.
    let cancel_resp = env
        .post(&format!("/api/batch-jobs/{bulk_id}/cancel"), json!({}))
        .await;
    assert_eq!(
        cancel_resp.status,
        StatusCode::OK,
        "POST /api/batch-jobs/{{id}}/cancel should return 200 OK, got {}: {}",
        cancel_resp.status,
        cancel_resp.body
    );
}

#[tokio::test]
async fn loop_ban_lifecycle_due_renew_pause_complete_delete_and_failure_pause() {
    let env = E2eEnv::new().await;

    // Create loop ban with total_rounds = 2, run_immediately = false.
    let created = env
        .post(
            "/api/loop-bans",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "target": SPAMMER_PORTRAIT,
                "day": 3,
                "interval_hours": 12,
                "reason": "周期封禁测试",
                "total_rounds": 2,
                "run_immediately": false
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "create loop ban: {}", created.body);
    let id = created.data()["id"].as_str().unwrap().to_string();

    // Not yet due -> 0 block calls.
    env.run_due_loop_bans().await;
    assert!(env.baidu.writes().is_empty());

    // Backdate next_run_at -> round 1 executes.
    let mut task = env.state.store.get_loop_ban(&id).await.unwrap().unwrap();
    task.next_run_at = Utc::now() - chrono::Duration::minutes(1);
    env.state.store.upsert_loop_ban(&task).await.unwrap();
    env.run_due_loop_bans().await;
    assert_eq!(env.baidu.writes().len(), 1);
    let after_r1 = env.state.store.get_loop_ban(&id).await.unwrap().unwrap();
    assert_eq!(after_r1.executed_rounds, 1);
    assert_eq!(after_r1.status, LoopBanStatus::Active);

    // Pause task and backdate -> 0 block calls.
    let paused = env
        .patch(&format!("/api/loop-bans/{id}"), json!({ "status": "paused" }))
        .await;
    assert_eq!(paused.status, StatusCode::OK);
    let mut t_paused = env.state.store.get_loop_ban(&id).await.unwrap().unwrap();
    t_paused.next_run_at = Utc::now() - chrono::Duration::minutes(1);
    env.state.store.upsert_loop_ban(&t_paused).await.unwrap();
    env.run_due_loop_bans().await;
    assert_eq!(env.baidu.writes().len(), 1, "paused loop ban must not renew");

    // Resume task and backdate -> round 2 executes and completes.
    let resumed = env
        .patch(&format!("/api/loop-bans/{id}"), json!({ "status": "active" }))
        .await;
    assert_eq!(resumed.status, StatusCode::OK);
    let mut t_resumed = env.state.store.get_loop_ban(&id).await.unwrap().unwrap();
    t_resumed.next_run_at = Utc::now() - chrono::Duration::minutes(1);
    env.state.store.upsert_loop_ban(&t_resumed).await.unwrap();
    env.run_due_loop_bans().await;
    assert_eq!(env.baidu.writes().len(), 2);
    let after_r2 = env.state.store.get_loop_ban(&id).await.unwrap().unwrap();
    assert_eq!(after_r2.executed_rounds, 2);
    assert_eq!(after_r2.status, LoopBanStatus::Completed);

    // Completed task stops renewing even if next_run_at is backdated.
    let mut t_done = after_r2;
    t_done.next_run_at = Utc::now() - chrono::Duration::minutes(1);
    env.state.store.upsert_loop_ban(&t_done).await.unwrap();
    env.run_due_loop_bans().await;
    assert_eq!(env.baidu.writes().len(), 2);

    // Delete completed task -> removed from DB.
    assert_eq!(
        env.delete(&format!("/api/loop-bans/{id}")).await.status,
        StatusCode::OK
    );
    assert!(env.state.store.get_loop_ban(&id).await.unwrap().is_none());

    // Repeated failures (MAX_LOOP_BAN_FAILURES = 5) auto-pause task into ErrorPaused.
    env.baidu.set_fail_block(Some((500, "mock ban failure".to_string())));
    let fail_task = env
        .post(
            "/api/loop-bans",
            json!({
                "account_id": env.account_id,
                "fid": TEST_FID,
                "target": SPAMMER_PORTRAIT,
                "day": 3,
                "interval_hours": 12,
                "reason": "连续失败测试",
                "run_immediately": false
            }),
        )
        .await;
    assert_eq!(fail_task.status, StatusCode::OK);
    let fail_id = fail_task.data()["id"].as_str().unwrap().to_string();
    for attempt in 1..=5 {
        let mut t = env.state.store.get_loop_ban(&fail_id).await.unwrap().unwrap();
        t.next_run_at = Utc::now() - chrono::Duration::minutes(1);
        env.state.store.upsert_loop_ban(&t).await.unwrap();
        env.run_due_loop_bans().await;
        let t_after = env.state.store.get_loop_ban(&fail_id).await.unwrap().unwrap();
        assert_eq!(t_after.consecutive_failures, attempt);
        if attempt < 5 {
            assert_eq!(t_after.status, LoopBanStatus::Active);
        } else {
            assert_eq!(t_after.status, LoopBanStatus::ErrorPaused);
        }
    }
}

// =============================================================================
// 5. Historical Data Retention & Manual Deletion
// =============================================================================

#[tokio::test]
async fn retention_maintenance_purges_old_sqlite_records_and_keeps_recent() {
    let env = E2eEnv::with_temp_sqlite().await;
    let db_path = env.db_path.as_ref().unwrap();
    let pool = SqlitePool::connect(&format!("sqlite://{}", db_path.display()))
        .await
        .unwrap();

    let now = Utc::now();
    let old_40d = (now - chrono::Duration::days(40)).to_rfc3339();
    let old_100d = (now - chrono::Duration::days(100)).to_rfc3339();
    let old_200d_ts = (now - chrono::Duration::days(200)).timestamp();
    let old_400d_date = (now - chrono::Duration::days(400)).format("%Y-%m-%d").to_string();
    let fresh = (now - chrono::Duration::days(1)).to_rfc3339();
    let fresh_ts = (now - chrono::Duration::days(1)).timestamp();
    let fresh_date = now.format("%Y-%m-%d").to_string();
    let expired = (now - chrono::Duration::hours(2)).to_rfc3339();
    let future = (now + chrono::Duration::hours(2)).to_rfc3339();

    // Seed old + fresh rows across retention-managed tables.
    sqlx::query("INSERT INTO patrol_seen_items (item_key, fid, seen_at) VALUES ('old', 1, ?1), ('new', 1, ?2)")
        .bind(&old_40d).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO patrol_runs (id, fid, forum_name, started_at, status) VALUES ('pr-old', 1, 'f', ?1, 'ok'), ('pr-new', 1, 'f', ?2, 'ok')")
        .bind(&old_40d).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO notification_deliveries (id, channel_id, channel_name, title, body, status, created_at) VALUES ('nd-old', 'c', 'cn', 't', 'b', 'ok', ?1), ('nd-new', 'c', 'cn', 't', 'b', 'ok', ?2)")
        .bind(&old_40d).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO audit_events (id, actor, action, ok, payload_json, created_at) VALUES ('ae-old', 'u', 'a', 1, '{}', ?1), ('ae-new', 'u', 'a', 1, '{}', ?2)")
        .bind(&old_100d).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO batch_ban_jobs (id, account_id, fid, fname, day, reason, total, status, items_json, created_at, updated_at) VALUES ('bj-old-done', 'a', 1, 'f', 1, 'r', 1, 'completed', '[]', ?1, ?1), ('bj-old-run', 'a', 1, 'f', 1, 'r', 1, 'running', '[]', ?1, ?1), ('bj-new-done', 'a', 1, 'f', 1, 'r', 1, 'completed', '[]', ?2, ?2)")
        .bind(&old_40d).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO patrol_thread_watermarks (fid, tid, last_reply_count, updated_at) VALUES (1, 10, 1, ?1), (1, 20, 1, ?2)")
        .bind(&old_100d).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO daily_usage_stats (usage_date, used_tokens, updated_at) VALUES (?1, 10, ?3), (?2, 20, ?3)")
        .bind(&old_400d_date).bind(&fresh_date).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO archive_sync_state (tid, fid, fname, title, author_name, post_count, last_synced_floor, last_synced_page, last_synced_at) VALUES (777, 1, 'f', 't', 'a', 1, 1, 1, ?1)")
        .bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO user_post_archive (id, portrait, fid, fname, tid, title, content, create_time, nick_name, source, captured_at) VALUES ('upa-old', 'p', 1, 'f', 666, 't', 'c', ?1, 'n', 's', ?3), ('upa-synced', 'p', 1, 'f', 777, 't', 'c', ?1, 'n', 's', ?3), ('upa-new', 'p', 1, 'f', 888, 't', 'c', ?2, 'n', 's', ?3)")
        .bind(old_200d_ts).bind(fresh_ts).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO confirm_cards (token, status, payload_json, expires_at, updated_at) VALUES ('cc-exp', 'pending', '{}', ?1, ?1), ('cc-live', 'pending', '{}', ?2, ?3)")
        .bind(&expired).bind(&future).bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO user_history_analysis_cache (portrait, fid, profile_hash, result_json, expires_at, updated_at) VALUES ('p-exp', 1, 'h1', '{}', ?1, ?1), ('p-live', 1, 'h2', '{}', ?2, ?3)")
        .bind(&expired).bind(&future).bind(&fresh).execute(&pool).await.unwrap();

    let report = env.state.store.run_retention_maintenance(now).await.unwrap();
    assert_eq!(report.deleted_seen_items, 1);
    assert_eq!(report.deleted_patrol_runs, 1);
    assert_eq!(report.deleted_deliveries, 1);
    assert_eq!(report.deleted_audit_events, 1);
    assert_eq!(report.deleted_batch_ban_jobs, 1);
    assert_eq!(report.deleted_patrol_watermarks, 1);
    assert_eq!(report.deleted_daily_usage_stats, 1);
    assert_eq!(report.deleted_user_post_archive, 1);
    assert_eq!(report.deleted_confirm_cards, 1);
    assert_eq!(report.deleted_history_analysis_cache, 1);

    // Verify exact surviving rows in SQLite.
    let count = |sql: &str| {
        let pool = pool.clone();
        let sql = sql.to_string();
        async move {
            sqlx::query_scalar::<_, i64>(&sql)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(count("SELECT COUNT(*) FROM patrol_seen_items").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM patrol_runs").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM notification_deliveries").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM audit_events WHERE id = 'ae-old'").await, 0);
    assert_eq!(count("SELECT COUNT(*) FROM audit_events WHERE id = 'ae-new'").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM batch_ban_jobs").await, 2, "running old job + fresh completed job must survive");
    assert_eq!(count("SELECT COUNT(*) FROM patrol_thread_watermarks").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM daily_usage_stats").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM user_post_archive").await, 2, "synced archive + fresh archive must survive");
    assert_eq!(count("SELECT COUNT(*) FROM confirm_cards").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM user_history_analysis_cache").await, 1);
}

#[tokio::test]
async fn manual_deletion_apis_remove_records_and_report_missing_retention_route() {
    let env = E2eEnv::with_temp_sqlite().await;
    let db_path = env.db_path.as_ref().unwrap();
    let pool = SqlitePool::connect(&format!("sqlite://{}", db_path.display()))
        .await
        .unwrap();

    // 1. Forum analysis profile CRUD + delete.
    let mut profile = ForumAnalysisProfile::empty(TEST_FID, TEST_FNAME);
    profile.forum_summary = "测试画像".to_string();
    env.state.store.upsert_forum_analysis_profile(&profile).await.unwrap();
    let del_profile = env
        .delete(&format!("/api/analysis/profiles/{TEST_FID}"))
        .await;
    assert_eq!(del_profile.status, StatusCode::OK, "delete profile: {}", del_profile.body);
    assert!(
        env.state
            .store
            .get_forum_analysis_profile(TEST_FID)
            .await
            .unwrap()
            .is_none()
    );

    // 2. Read history deletion via DELETE /api/history.
    let hist = ReadHistoryItem {
        tid: 70001,
        fid: TEST_FID,
        fname: TEST_FNAME.to_string(),
        title: "浏览记录测试".to_string(),
        author_name: "路人".to_string(),
        last_page: 1,
        last_floor: 1,
        viewed_at: Utc::now(),
    };
    env.state
        .store
        .record_read_history_for_account(&env.account_id, &hist)
        .await
        .unwrap();
    let del_hist = env.delete("/api/history").await;
    assert_eq!(del_hist.status, StatusCode::OK);
    let hist_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM read_history")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(hist_count, 0, "DELETE /api/history must wipe active account history");

    // 3. Lore entry & TextCleaner deletion.
    let lore = env
        .post(
            "/api/rules/lore",
            json!({
                "id": "",
                "title": "待删词条",
                "category": "slang",
                "enabled": true,
                "always_active": false,
                "primary_keywords": ["测试词"],
                "secondary_keywords": [],
                "secondary_logic": "and_any",
                "is_regex": false,
                "priority": 10,
                "content": "释义",
                "shared_with_assistant": true,
                "updated_at": Utc::now().to_rfc3339(),
                "scope": "global",
                "fid": null
            }),
        )
        .await;
    assert_eq!(lore.status, StatusCode::OK);
    let lore_id = lore.data()["id"].as_str().unwrap().to_string();
    assert_eq!(
        env.delete(&format!("/api/rules/lore/{lore_id}")).await.status,
        StatusCode::OK
    );

    let cleaner = env
        .post(
            "/api/rules/cleaners",
            json!({
                "id": "",
                "name": "待删清洗规则",
                "enabled": true,
                "stage": "pre_match",
                "pattern": "abc",
                "replacement": "def",
                "is_regex": false,
                "order": 99
            }),
        )
        .await;
    assert_eq!(cleaner.status, StatusCode::OK);
    let cleaner_id = cleaner.data()["id"].as_str().unwrap().to_string();
    assert_eq!(
        env.delete(&format!("/api/rules/cleaners/{cleaner_id}")).await.status,
        StatusCode::OK
    );

    // 4. W5 Gap #7 / D4-01 fixed: manual retention cleanup route is exposed and returns 200 OK.
    let retention_res = env.post("/api/system/retention/run", json!({})).await;
    assert_eq!(
        retention_res.status,
        StatusCode::OK,
        "retention run should return 200 OK, got {}: {}",
        retention_res.status,
        retention_res.body
    );
    assert!(retention_res.data().get("deleted_reviews").is_some());
    assert!(retention_res.data().get("deleted_assistant_messages").is_some());

    // 5. D4-02: single-user privacy erasure endpoint removes user dossier/notes/history/cache.
    let target_p = "tb.1.privacy-target";
    env.state
        .store
        .upsert_user_note(&tieba_prime_domain::UserLocalNote {
            portrait: target_p.to_string(),
            alias: "privacy_u".to_string(),
            memo: "待删除备注".to_string(),
            color: String::new(),
            tags: vec!["测试".to_string()],
            is_whitelisted: false,
            violation_count: 0,
            updated_at: Utc::now(),
        })
        .await
        .unwrap();
    let erase_res = env
        .delete(&format!("/api/privacy/users/{target_p}"))
        .await;
    assert_eq!(
        erase_res.status,
        StatusCode::OK,
        "privacy erase should return 200 OK, got {}: {}",
        erase_res.status,
        erase_res.body
    );
    assert!(
        env.state.store.get_user_note(target_p).await.unwrap().is_none(),
        "erased user note must be gone"
    );
}
