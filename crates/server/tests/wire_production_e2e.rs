//! 真实生产链路 Wire 级端到端集成测试（零 Mock LlmClient）：
//!
//! 请求完整穿过：
//!   Axum HTTP Router
//!     -> AppState
//!     -> AssistantOrchestrator
//!     -> RoleRoutedLlmAdapter
//!     -> UniversalLlmClient
//!     -> 真实本地 TcpListener HTTP 抓包服务器
//!
//! 覆盖 6 大场景：
//! 1. 三协议（OpenAI Compat / Anthropic / Gemini）真实 Wire 透传：
//!    `max_tokens` / `maxOutputTokens`、`temperature`、`top_p`、高优先级篇幅尾锚点（JSON + SSE）
//! 2. 严格网关扩展采样参数（`top_k` / `min_p` / `repetition_penalty`）400 自动剥离重试（JSON + SSE）
//! 3. `max_context` 按 SillyTavern 预算真实裁剪历史（含 >16 轮验证无硬编码上限，并与 prompt-preview 对齐）
//! 4. 上游 400 上下文超限「完全静默」降级重发 + 无历史硬超限 400 兜底且不打入健康冷却
//! 5. 跨日北京时间（CST UTC+8）`/api/sign/forums` 缓存与 `?refresh=true` / 签到后失效验证
//! 6. 高并发 SQLite WAL + 同会话 12 并发 HTTP 读写压测（零 `database is locked`、数据一致）

mod common;

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use chrono::Utc;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tieba_prime::{AppState, build_router};
use tieba_prime_domain::*;
use tieba_prime_tieba::{
    BawuMember, CachedTiebaGateway, FixtureTiebaClient, Page, QrLoginPoll, Result as TiebaRes,
    SelfInfo, TiebaGateway, gateway::SignForumOutcome as GatewaySignForumOutcome,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

const TEST_API_TOKEN: &str = "wire-e2e-token-9f8e7d";

// ============================================================================
// 真实本地 HTTP Wire 抓包服务器（TcpListener）
// ============================================================================

#[derive(Debug, Clone)]
struct CapturedHttpRequest {
    method: String,
    path: String,
    query: Option<String>,
    headers: HashMap<String, String>,
    raw_body: String,
    json_body: Option<Value>,
}

impl CapturedHttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    fn json(&self) -> &Value {
        self.json_body
            .as_ref()
            .unwrap_or_else(|| panic!("抓包请求体不是合法 JSON: {}", self.raw_body))
    }
}

#[derive(Debug, Clone)]
struct ScriptedHttpResponse {
    status_code: u16,
    reason: &'static str,
    content_type: &'static str,
    body: String,
    delay: Duration,
}

impl ScriptedHttpResponse {
    fn json_ok(body: Value) -> Self {
        Self {
            status_code: 200,
            reason: "OK",
            content_type: "application/json",
            body: body.to_string(),
            delay: Duration::ZERO,
        }
    }

    fn json_status(status_code: u16, reason: &'static str, body: Value) -> Self {
        Self {
            status_code,
            reason,
            content_type: "application/json",
            body: body.to_string(),
            delay: Duration::ZERO,
        }
    }

    fn sse(body: String) -> Self {
        Self {
            status_code: 200,
            reason: "OK",
            content_type: "text/event-stream; charset=utf-8",
            body,
            delay: Duration::ZERO,
        }
    }

    fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

fn openai_json_reply(text: &str) -> ScriptedHttpResponse {
    ScriptedHttpResponse::json_ok(json!({
        "id": "chatcmpl-wire-1",
        "object": "chat.completion",
        "model": "gpt-4o-mini",
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": text },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 120, "completion_tokens": 24, "total_tokens": 144 }
    }))
}

fn openai_sse_reply(text: &str) -> ScriptedHttpResponse {
    let chunk1 = json!({
        "id": "chatcmpl-wire-sse-1",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": { "role": "assistant", "content": text },
            "finish_reason": Value::Null
        }]
    });
    let chunk2 = json!({
        "id": "chatcmpl-wire-sse-1",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 120, "completion_tokens": 24, "total_tokens": 144 }
    });
    let body = format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n");
    ScriptedHttpResponse::sse(body)
}

fn anthropic_json_reply(text: &str) -> ScriptedHttpResponse {
    ScriptedHttpResponse::json_ok(json!({
        "id": "msg_wire_1",
        "type": "message",
        "role": "assistant",
        "model": "claude-sonnet-4-20250514",
        "content": [{ "type": "text", "text": text }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 130, "output_tokens": 28 }
    }))
}

fn anthropic_sse_reply(text: &str) -> ScriptedHttpResponse {
    let start = json!({
        "type": "message_start",
        "message": {
            "id": "msg_wire_sse_1",
            "type": "message",
            "role": "assistant",
            "content": [],
            "usage": { "input_tokens": 130, "output_tokens": 0 }
        }
    });
    let delta = json!({
        "type": "content_block_delta",
        "index": 0,
        "delta": { "type": "text_delta", "text": text }
    });
    let msg_delta = json!({
        "type": "message_delta",
        "delta": { "stop_reason": "end_turn" },
        "usage": { "output_tokens": 28 }
    });
    let stop = json!({ "type": "message_stop" });
    let body = format!(
        "event: message_start\ndata: {start}\n\n\
         event: content_block_delta\ndata: {delta}\n\n\
         event: message_delta\ndata: {msg_delta}\n\n\
         event: message_stop\ndata: {stop}\n\n"
    );
    ScriptedHttpResponse::sse(body)
}

fn gemini_json_reply(text: &str) -> ScriptedHttpResponse {
    ScriptedHttpResponse::json_ok(json!({
        "candidates": [{
            "content": { "role": "model", "parts": [{ "text": text }] },
            "finishReason": "STOP"
        }],
        "usageMetadata": {
            "promptTokenCount": 140,
            "candidatesTokenCount": 32,
            "totalTokenCount": 172
        }
    }))
}

fn gemini_sse_reply(text: &str) -> ScriptedHttpResponse {
    let chunk1 = json!({
        "candidates": [{
            "content": { "role": "model", "parts": [{ "text": text }] },
            "finishReason": "STOP"
        }],
        "usageMetadata": {
            "promptTokenCount": 140,
            "candidatesTokenCount": 32,
            "totalTokenCount": 172
        }
    });
    let body = format!("data: {chunk1}\n\n");
    ScriptedHttpResponse::sse(body)
}

struct WireCaptureServer {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<CapturedHttpRequest>>>,
    scripted: Arc<Mutex<VecDeque<ScriptedHttpResponse>>>,
    task: tokio::task::JoinHandle<()>,
}

impl WireCaptureServer {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let scripted = Arc::new(Mutex::new(VecDeque::new()));

        let reqs_bg = requests.clone();
        let scr_bg = scripted.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let reqs_conn = reqs_bg.clone();
                let scr_conn = scr_bg.clone();
                tokio::spawn(async move {
                    let Some(captured) = read_http_request(&mut socket).await else {
                        return;
                    };
                    reqs_conn.lock().unwrap().push(captured);
                    let resp = scr_conn
                        .lock()
                        .unwrap()
                        .pop_front()
                        .unwrap_or_else(|| openai_json_reply("默认抓包回复"));
                    if !resp.delay.is_zero() {
                        tokio::time::sleep(resp.delay).await;
                    }
                    let raw = format!(
                        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.status_code,
                        resp.reason,
                        resp.content_type,
                        resp.body.len(),
                        resp.body
                    );
                    let _ = socket.write_all(raw.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });

        Self {
            addr,
            requests,
            scripted,
            task,
        }
    }

    fn openai_base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    fn anthropic_base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn gemini_base_url(&self) -> String {
        format!("http://{}/v1beta", self.addr)
    }

    fn enqueue(&self, resp: ScriptedHttpResponse) {
        self.scripted.lock().unwrap().push_back(resp);
    }

    fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }

    fn clear_scripted(&self) {
        self.scripted.lock().unwrap().clear();
    }

    fn requests(&self) -> Vec<CapturedHttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for WireCaptureServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_http_request(stream: &mut TcpStream) -> Option<CapturedHttpRequest> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos;
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (target, None),
    };

    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    let mut is_chunked = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }
            headers.insert(key, val);
        }
    }

    let body_start = header_end + 4;
    let body_bytes = if is_chunked {
        loop {
            if find_subslice(&buf[body_start..], b"0\r\n\r\n").is_some() {
                break;
            }
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        decode_chunked(&buf[body_start..])
    } else {
        while buf.len() < body_start + content_length {
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let end = (body_start + content_length).min(buf.len());
        buf[body_start..end].to_vec()
    };

    let raw_body = String::from_utf8_lossy(&body_bytes).to_string();
    let json_body = serde_json::from_str::<Value>(&raw_body).ok();
    Some(CapturedHttpRequest {
        method,
        path,
        query,
        headers,
        raw_body,
        json_body,
    })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn decode_chunked(mut input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(pos) = find_subslice(input, b"\r\n") {
        let size_str = String::from_utf8_lossy(&input[..pos]);
        let size_hex = size_str.split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(size_hex, 16) else {
            break;
        };
        if len == 0 {
            break;
        }
        let start = pos + 2;
        if input.len() < start + len {
            break;
        }
        out.extend_from_slice(&input[start..start + len]);
        input = &input[start + len..];
        if input.starts_with(b"\r\n") {
            input = &input[2..];
        }
    }
    out
}

// ============================================================================
// 记录型签到网关（包装 FixtureTiebaClient，用于验证 /api/sign/forums 缓存边界）
// ============================================================================

struct RecordingSignGateway {
    inner: FixtureTiebaClient,
    snapshot: Arc<Mutex<SignForumListSnapshot>>,
    list_calls: Arc<AtomicUsize>,
    sign_calls: Arc<AtomicUsize>,
}

impl RecordingSignGateway {
    fn new(initial: SignForumListSnapshot) -> Self {
        Self {
            inner: FixtureTiebaClient::new(),
            snapshot: Arc::new(Mutex::new(initial)),
            list_calls: Arc::new(AtomicUsize::new(0)),
            sign_calls: Arc::new(AtomicUsize::new(0)),
        }
    }
}

macro_rules! impl_recording_sign_gateway {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        #[async_trait]
        impl TiebaGateway for RecordingSignGateway {
            async fn get_forum_list_for_sign(&self, _bduss: &str) -> TiebaRes<SignForumListSnapshot> {
                self.list_calls.fetch_add(1, Ordering::SeqCst);
                Ok(self.snapshot.lock().unwrap().clone())
            }

            async fn sign_forum(
                &self,
                fid: i64,
                _fname: &str,
                _bduss: &str,
                _stoken: Option<&str>,
            ) -> TiebaRes<GatewaySignForumOutcome> {
                self.sign_calls.fetch_add(1, Ordering::SeqCst);
                let mut snap = self.snapshot.lock().unwrap();
                let mut already_signed = false;
                let mut cont_days = 0i64;
                if let Some(item) = snap.forums.iter_mut().find(|f| f.fid == fid) {
                    already_signed = item.is_sign_in;
                    item.is_sign_in = true;
                    if !already_signed {
                        item.cont_sign_num += 1;
                        item.user_exp += 8;
                    }
                    cont_days = i64::from(item.cont_sign_num);
                }
                Ok(GatewaySignForumOutcome {
                    status: if already_signed {
                        SignForumStatus::AlreadySigned
                    } else {
                        SignForumStatus::Success
                    },
                    exp_gain: if already_signed { 0 } else { 8 },
                    continuous_days: cont_days,
                    rank: 42,
                    message: if already_signed {
                        "今日已签".to_string()
                    } else {
                        "签到成功".to_string()
                    },
                })
            }

            $(async fn $name(&self, $($arg: $ty),*) -> TiebaRes<$ret> {
                self.inner.$name($($arg),*).await
            })*
        }
    };
}

impl_recording_sign_gateway! {
    get_self_info(b: &str, s: Option<&str>) -> SelfInfo;
    qr_login_start() -> QrLoginSession;
    qr_login_poll(sign: &str) -> QrLoginPoll;
    get_follow_forums(b: &str) -> Vec<Forum>;
    resolve_forum(n: &str, b: &str, s: Option<&str>) -> Forum;
    get_threads(f: i64, n: &str, p: u32, s: i32, b: &str) -> Page<ThreadSummary>;
    get_posts(t: i64, p: u32, l: bool, b: &str) -> ThreadDetail;
    get_comments(t: i64, pid: i64, p: u32, b: &str) -> Page<CommentItem>;
    resolve_user(q: &str, b: &str) -> UserCard;
    get_user_posts(q: &str, p: u32, b: &str) -> Vec<ContentSnapshot>;
    block(b: &str, fid: i64, fname: &str, portrait: &str, day: u32, reason: &str, m: LoopBanFlagMode) -> ();
    get_blocks(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BanListEntry>;
    unblock(b: &str, s: Option<&str>, fid: i64, uid: i64, portrait: &str) -> ();
    del_thread(b: &str, s: Option<&str>, fid: i64, tid: i64) -> ();
    del_post(b: &str, s: Option<&str>, fid: i64, tid: i64, pid: i64) -> ();
    recover_thread(b: &str, s: Option<&str>, fid: i64, tid: i64) -> ();
    recover_post(b: &str, s: Option<&str>, fid: i64, tid: i64, pid: i64) -> ();
    get_bawu_info(fid: i64) -> Vec<BawuMember>;
    get_unblock_appeals(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<UnblockAppeal>;
    handle_unblock_appeals(b: &str, s: Option<&str>, fid: i64, a: &[i64], r: bool) -> ();
    get_bawu_postlogs(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BawuLogItem>;
    get_bawu_userlogs(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BawuLogItem>;
    search_users(q: &str, b: &str) -> Vec<UserSearchItem>;
    get_user_follows(uid: i64, p: u32, b: Option<&str>) -> Page<UserSearchItem>;
    get_user_fans(uid: i64, p: u32, b: Option<&str>) -> Page<UserSearchItem>;
    follow_user(b: &str, portrait: &str, follow: bool) -> ();
    get_official_notices(b: &str, s: Option<&str>) -> OfficialNoticesPage;
    get_message_unread(b: &str, r: bool) -> MessageUnreadSummary;
    get_reply_me(b: &str, p: u32, r: bool) -> TiebaMessagePage;
    get_at_me(b: &str, p: u32, r: bool) -> TiebaMessagePage;
}

// ============================================================================
// 测试服务脚手架（真实文件 SQLite WAL + 真实 Axum TCP Server）
// ============================================================================

struct RawHttpReply {
    status: StatusCode,
    text: String,
    json: Option<Value>,
}

impl RawHttpReply {
    fn expect_ok_data(&self) -> Value {
        assert!(
            self.status.is_success(),
            "预期 2xx，实际 {}：{}",
            self.status,
            self.text
        );
        let body = self
            .json
            .as_ref()
            .unwrap_or_else(|| panic!("响应体不是合法 JSON：{}", self.text));
        assert_eq!(body["ok"], true, "预期 ok=true，实际：{body}");
        body["data"].clone()
    }
}

struct WireHarness {
    _db_dir: std::path::PathBuf,
    addr: SocketAddr,
    http: Client,
    state: AppState,
    llm_wire: WireCaptureServer,
    server_task: tokio::task::JoinHandle<()>,
}

impl WireHarness {
    async fn start(tag: &str) -> Self {
        let initial_sign = SignForumListSnapshot {
            can_use: true,
            msign_step_num: 5,
            svip_is_sign: false,
            today_exp: 16,
            forums: vec![SignForumItem {
                fid: 1001,
                fname: "图拉丁".to_string(),
                is_sign_in: true,
                user_level: 9,
                user_exp: 1200,
                need_exp: 2000,
                cont_sign_num: 12,
                avatar: String::new(),
                user_level_name: "吧务".to_string(),
            }],
        };
        Self::start_with_gateway(tag, Arc::new(RecordingSignGateway::new(initial_sign))).await
    }

    async fn start_with_gateway(tag: &str, gateway: Arc<RecordingSignGateway>) -> Self {
        let llm_wire = WireCaptureServer::start().await;
        let dir = common::temp_dir(&format!("tp-wire-{tag}"));
        let db_path = dir.join("wire_e2e.sqlite");
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

        let cfg = common::config(&db_url, true, Some(TEST_API_TOKEN));

        let mut state = AppState::init(cfg).await.unwrap();
        let cached = Arc::new(CachedTiebaGateway::new(gateway));
        state.read_cache = cached.clone();
        state.tieba = cached;

        let now = Utc::now();
        let acc = Account {
            id: "acc-keeper".to_string(),
            label: "测试主力号".to_string(),
            role: AccountRole::Moderator,
            user_id: 2001,
            tieba_uid: 1234567889,
            user_name: "wire_keeper".to_string(),
            nick_name: "WireTester".to_string(),
            portrait: "tb.1.wire".to_string(),
            avatar_url: String::new(),
            is_svip: true,
            max_block_days: 90,
            is_default: true,
            has_stoken: true,
            health: AccountHealth::Active,
            created_at: now,
            updated_at: now,
        };
        state
            .store
            .upsert_account(&acc, "wire-bduss", Some("wire-stoken"))
            .await
            .unwrap();

        let router: Router = build_router(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap();

        Self {
            _db_dir: dir,
            addr,
            http,
            state,
            llm_wire,
            server_task,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    async fn req(&self, method: Method, path: &str, body: Option<Value>) -> RawHttpReply {
        let mut builder = self
            .http
            .request(method, self.url(path))
            .bearer_auth(TEST_API_TOKEN);
        if let Some(json_val) = body {
            builder = builder.json(&json_val);
        }
        let resp = builder.send().await.unwrap();
        let status = resp.status();
        let text = resp.text().await.unwrap();
        let json = serde_json::from_str::<Value>(&text).ok();
        RawHttpReply { status, text, json }
    }

    async fn get(&self, path: &str) -> RawHttpReply {
        self.req(Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> RawHttpReply {
        self.req(Method::POST, path, Some(body)).await
    }

    async fn put(&self, path: &str, body: Value) -> RawHttpReply {
        self.req(Method::PUT, path, Some(body)).await
    }

    async fn post_sse(&self, path: &str, body: Value) -> (StatusCode, Vec<(String, Value)>) {
        let resp = self
            .http
            .post(self.url(path))
            .bearer_auth(TEST_API_TOKEN)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = resp.status();
        let raw = resp.text().await.unwrap();
        (status, parse_sse_events(&raw))
    }

    async fn configure_provider_and_route(
        &self,
        id: &str,
        protocol: &str,
        base_url: &str,
        model_name: &str,
        api_key: &str,
    ) {
        let created = self
            .post(
                "/api/models/providers",
                json!({
                    "id": id,
                    "name": format!("Wire-{id}"),
                    "protocol": protocol,
                    "base_url": base_url,
                    "model_name": model_name,
                    "api_key": api_key,
                    "supports_tools": true,
                    "supports_vision": false,
                    "thinking_effort": "off",
                    "max_tokens": 512,
                    "temperature": 0.2,
                    "timeout_secs": 15,
                    "enabled": true
                }),
            )
            .await
            .expect_ok_data();
        assert_eq!(created["id"], id);

        let routing = self
            .put(
                "/api/models/routing",
                json!({
                    "assistant_provider_id": id,
                    "fast_filter_provider_id": id,
                    "deep_review_provider_id": id,
                    "vision_provider_id": null,
                    "fallback_provider_id": null,
                    "daily_token_budget": null
                }),
            )
            .await
            .expect_ok_data();
        assert_eq!(routing["assistant_provider_id"], id);
    }

    async fn disable_memory_and_tools(&self) {
        let mut cfg = self.get("/api/assistant/config").await.expect_ok_data();
        cfg["memory_enabled"] = json!(false);
        cfg["reply_length"] = json!("balanced");
        self.put("/api/assistant/config", cfg)
            .await
            .expect_ok_data();
    }

    async fn create_preset(
        &self,
        id: &str,
        name: &str,
        sampling: Value,
        system_prompt: &str,
        reply_length: Option<&str>,
    ) -> Value {
        let mut payload = json!({
            "id": id,
            "name": name,
            "description": "wire e2e preset",
            "steps": [
                {
                    "id": "step-sys",
                    "name": "System",
                    "role": "system",
                    "enabled": true,
                    "pinned_position": "top",
                    "content": system_prompt,
                    "order": 10
                },
                {
                    "id": "step-history",
                    "name": "History",
                    "role": "system",
                    "enabled": true,
                    "pinned_position": "before_context",
                    "content": "",
                    "order": 20,
                    "marker": "chatHistory"
                }
            ],
            "sampling": sampling,
            "permissions": {
                "browse_read": "disabled",
                "local_annotation": "disabled",
                "moderation_write": "disabled",
                "loop_ban_write": "disabled",
                "rule_management": "disabled",
                "notification_config": "disabled",
                "embedded_browser": "disabled"
            }
        });
        if let Some(len) = reply_length {
            payload["reply_length"] = json!(len);
        }
        let resp = self.post("/api/assistant/rp/presets", payload).await;
        resp.expect_ok_data()
    }

    async fn bind_session_preset(&self, session_id: &str, preset_id: &str) {
        let state = self
            .put(
                &format!("/api/assistant/sessions/{session_id}/rp"),
                json!({
                    "session_id": session_id,
                    "preset_id": preset_id
                }),
            )
            .await
            .expect_ok_data();
        assert_eq!(state["preset_id"], preset_id);
    }
}

impl Drop for WireHarness {
    fn drop(&mut self) {
        self.server_task.abort();
        let _ = std::fs::remove_dir_all(&self._db_dir);
    }
}

fn parse_sse_events(raw: &str) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for block in raw.replace("\r\n", "\n").split("\n\n") {
        let mut event = "message".to_string();
        let mut data_lines = Vec::new();
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("event:") {
                event = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("data:") {
                data_lines.push(rest.trim());
            }
        }
        if !data_lines.is_empty()
            && let Ok(val) = serde_json::from_str::<Value>(&data_lines.join("\n"))
        {
            out.push((event, val));
        }
    }
    out
}

fn collect_sse_text_and_errors(events: &[(String, Value)]) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut errors = Vec::new();
    for (event, val) in events {
        let ty = val
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or(event.as_str());
        match ty {
            "text_delta" | "token" | "delta" => {
                if let Some(delta) = val
                    .get("delta")
                    .or_else(|| val.get("text"))
                    .and_then(Value::as_str)
                {
                    text.push_str(delta);
                }
            }
            "message_complete" | "done" => {
                if text.is_empty()
                    && let Some(content) = val
                        .pointer("/message/content")
                        .or_else(|| val.get("content"))
                        .and_then(Value::as_str)
                {
                    text = content.to_string();
                }
            }
            "error" => {
                errors.push(
                    val.get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown error")
                        .to_string(),
                );
            }
            _ => {}
        }
    }
    (text, errors)
}

fn assert_approx(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() < 1e-4,
        "{label} 不匹配：actual={actual}, expected={expected}"
    );
}

fn extract_anthropic_last_user_text(body: &Value) -> String {
    let last_user = body["messages"]
        .as_array()
        .expect("anthropic messages 应为数组")
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .expect("anthropic messages 应包含 user 消息");
    match &last_user["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        other => panic!("意外的 anthropic user content: {other}"),
    }
}

fn extract_gemini_last_user_text(body: &Value) -> String {
    let last_user = body["contents"]
        .as_array()
        .expect("gemini contents 应为数组")
        .iter()
        .rev()
        .find(|c| c["role"] == "user")
        .expect("gemini contents 应包含 user 条目");
    last_user["parts"]
        .as_array()
        .expect("gemini parts 应为数组")
        .iter()
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

// ============================================================================
// 场景 1：三协议真实 Wire 透传验证（OpenAI Compat / Anthropic / Gemini）
// ============================================================================

#[tokio::test]
async fn wire_three_protocols_forward_preset_max_tokens_sampling_and_length_anchor() {
    let h = WireHarness::start("three-proto").await;
    h.disable_memory_and_tools().await;

    // 全局保持 balanced，由预设显式覆盖 reply_length: "detailed" + max_tokens / max_context / temperature / top_p
    h.create_preset(
        "preset-wire-proto",
        "Wire 三协议透传预设",
        json!({
            "max_tokens": 3333,
            "max_context": 16384,
            "temperature": 0.83,
            "top_p": 0.91
        }),
        "你是 Wire 协议端到端验证助手，请保持客观严谨。",
        Some("detailed"),
    )
    .await;

    // ---- 1A. OpenAI Compat (JSON + SSE) ----
    let oai_key = "sk-test_wire-openai-fixture-111";
    h.configure_provider_and_route(
        "prov-wire-openai",
        "open_ai_compat",
        &h.llm_wire.openai_base_url(),
        "gpt-4o-mini",
        oai_key,
    )
    .await;
    h.bind_session_preset("sess-wire-oai", "preset-wire-proto")
        .await;

    h.llm_wire.clear_requests();
    h.llm_wire.enqueue(openai_json_reply("OPENAI_JSON_OK"));
    let oai_json = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-wire-oai",
                "message": "请详细说明 OpenAI 协议透传情况"
            }),
        )
        .await
        .expect_ok_data();
    assert_eq!(oai_json["content"], "OPENAI_JSON_OK");
    assert!(!oai_json.to_string().contains(oai_key));

    h.llm_wire.enqueue(openai_sse_reply("OPENAI_SSE_OK"));
    let (sse_status, oai_events) = h
        .post_sse(
            "/api/assistant/chat/stream",
            json!({
                "session_id": "sess-wire-oai",
                "message": "继续用流式方式验证 OpenAI 透传"
            }),
        )
        .await;
    assert_eq!(sse_status, StatusCode::OK);
    let (oai_stream_text, oai_stream_errs) = collect_sse_text_and_errors(&oai_events);
    assert!(oai_stream_errs.is_empty(), "OpenAI SSE 不应报错: {oai_stream_errs:?}");
    assert_eq!(oai_stream_text, "OPENAI_SSE_OK");

    let oai_reqs = h.llm_wire.requests();
    assert_eq!(oai_reqs.len(), 2, "OpenAI JSON + SSE 应各发出 1 次真实 HTTP 请求");
    for (idx, req) in oai_reqs.iter().enumerate() {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/chat/completions");
        assert_eq!(req.header("authorization"), Some("Bearer sk-test_wire-openai-fixture-111"));
        let body = req.json();
        let max_tok = body
            .get("max_tokens")
            .or_else(|| body.get("max_completion_tokens"))
            .and_then(Value::as_u64)
            .expect("OpenAI wire 必须携带 max_tokens 或 max_completion_tokens");
        assert_eq!(max_tok, 3333, "OpenAI 请求 #{idx} max_tokens 未按预设透传: {body}");
        assert_approx(body["temperature"].as_f64().unwrap(), 0.83, "OpenAI temperature");
        assert_approx(body["top_p"].as_f64().unwrap(), 0.91, "OpenAI top_p");
        let last_user = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m["role"] == "user")
            .expect("OpenAI messages 应含 user")["content"]
            .as_str()
            .unwrap();
        assert!(
            last_user.contains("详聊模式") && last_user.contains("最高优先级"),
            "OpenAI 请求 #{idx} 末条 user 消息缺少篇幅尾锚点: {last_user}"
        );
    }
    assert_eq!(oai_reqs[0].json()["stream"], json!(false));
    assert_eq!(oai_reqs[1].json()["stream"], json!(true));
    assert_eq!(oai_reqs[1].json()["stream_options"]["include_usage"], json!(true));

    // ---- 1B. Anthropic Messages (JSON + SSE) ----
    let ant_key = "sk-test_wire-anthropic-fixture-222";
    h.configure_provider_and_route(
        "prov-wire-anthropic",
        "anthropic",
        &h.llm_wire.anthropic_base_url(),
        "claude-sonnet-4-20250514",
        ant_key,
    )
    .await;
    h.bind_session_preset("sess-wire-ant", "preset-wire-proto")
        .await;

    h.llm_wire.clear_requests();
    h.llm_wire.enqueue(anthropic_json_reply("ANTHROPIC_JSON_OK"));
    let ant_json = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-wire-ant",
                "message": "请详细说明 Anthropic 协议透传情况"
            }),
        )
        .await
        .expect_ok_data();
    assert_eq!(ant_json["content"], "ANTHROPIC_JSON_OK");
    assert!(!ant_json.to_string().contains(ant_key));

    h.llm_wire.enqueue(anthropic_sse_reply("ANTHROPIC_SSE_OK"));
    let (sse_status, ant_events) = h
        .post_sse(
            "/api/assistant/chat/stream",
            json!({
                "session_id": "sess-wire-ant",
                "message": "继续用流式方式验证 Anthropic 透传"
            }),
        )
        .await;
    assert_eq!(sse_status, StatusCode::OK);
    let (ant_stream_text, ant_stream_errs) = collect_sse_text_and_errors(&ant_events);
    assert!(ant_stream_errs.is_empty(), "Anthropic SSE 不应报错: {ant_stream_errs:?}");
    assert_eq!(ant_stream_text, "ANTHROPIC_SSE_OK");

    let ant_reqs = h.llm_wire.requests();
    assert_eq!(ant_reqs.len(), 2, "Anthropic JSON + SSE 应各发出 1 次真实 HTTP 请求");
    for (idx, req) in ant_reqs.iter().enumerate() {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/messages");
        assert_eq!(req.header("x-api-key"), Some(ant_key));
        assert!(req.header("anthropic-version").is_some());
        let body = req.json();
        assert_eq!(
            body["max_tokens"].as_u64(),
            Some(3333),
            "Anthropic 请求 #{idx} max_tokens 未按预设透传: {body}"
        );
        assert_approx(body["temperature"].as_f64().unwrap(), 0.83, "Anthropic temperature");
        assert_approx(body["top_p"].as_f64().unwrap(), 0.91, "Anthropic top_p");
        assert!(
            body.get("system")
                .and_then(Value::as_array)
                .is_some_and(|arr| !arr.is_empty()),
            "Anthropic system 应提升到顶层数组: {body}"
        );
        let last_user = extract_anthropic_last_user_text(body);
        assert!(
            last_user.contains("详聊模式") && last_user.contains("最高优先级"),
            "Anthropic 请求 #{idx} 末条 user 消息缺少篇幅尾锚点: {last_user}"
        );
    }
    assert_eq!(ant_reqs[1].json()["stream"], json!(true));

    // ---- 1C. Gemini GenerateContent (JSON + SSE) ----
    let gem_key = "sk-test_wire-gemini-fixture-333";
    h.configure_provider_and_route(
        "prov-wire-gemini",
        "gemini",
        &h.llm_wire.gemini_base_url(),
        "gemini-2.5-flash",
        gem_key,
    )
    .await;
    h.bind_session_preset("sess-wire-gem", "preset-wire-proto")
        .await;

    h.llm_wire.clear_requests();
    h.llm_wire.enqueue(gemini_json_reply("GEMINI_JSON_OK"));
    let gem_json = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-wire-gem",
                "message": "请详细说明 Gemini 协议透传情况"
            }),
        )
        .await
        .expect_ok_data();
    assert_eq!(gem_json["content"], "GEMINI_JSON_OK");
    assert!(!gem_json.to_string().contains(gem_key));

    h.llm_wire.enqueue(gemini_sse_reply("GEMINI_SSE_OK"));
    let (sse_status, gem_events) = h
        .post_sse(
            "/api/assistant/chat/stream",
            json!({
                "session_id": "sess-wire-gem",
                "message": "继续用流式方式验证 Gemini 透传"
            }),
        )
        .await;
    assert_eq!(sse_status, StatusCode::OK);
    let (gem_stream_text, gem_stream_errs) = collect_sse_text_and_errors(&gem_events);
    assert!(gem_stream_errs.is_empty(), "Gemini SSE 不应报错: {gem_stream_errs:?}");
    assert_eq!(gem_stream_text, "GEMINI_SSE_OK");

    let gem_reqs = h.llm_wire.requests();
    assert_eq!(gem_reqs.len(), 2, "Gemini JSON + SSE 应各发出 1 次真实 HTTP 请求");
    for (idx, req) in gem_reqs.iter().enumerate() {
        assert_eq!(req.method, "POST");
        assert_eq!(req.header("x-goog-api-key"), Some(gem_key));
        let body = req.json();
        assert_eq!(
            body.pointer("/generationConfig/maxOutputTokens")
                .and_then(Value::as_u64),
            Some(3333),
            "Gemini 请求 #{idx} maxOutputTokens 未按预设透传: {body}"
        );
        assert_approx(
            body.pointer("/generationConfig/temperature")
                .and_then(Value::as_f64)
                .unwrap(),
            0.83,
            "Gemini temperature",
        );
        assert_approx(
            body.pointer("/generationConfig/topP")
                .and_then(Value::as_f64)
                .unwrap(),
            0.91,
            "Gemini topP",
        );
        assert!(
            body.get("systemInstruction").is_some(),
            "Gemini 应将 system 提升至顶层 systemInstruction: {body}"
        );
        let last_user = extract_gemini_last_user_text(body);
        assert!(
            last_user.contains("详聊模式") && last_user.contains("最高优先级"),
            "Gemini 请求 #{idx} 末条 user contents 缺少篇幅尾锚点: {last_user}"
        );
    }
    assert_eq!(gem_reqs[0].path, "/v1beta/models/gemini-2.5-flash:generateContent");
    assert_eq!(
        gem_reqs[1].path,
        "/v1beta/models/gemini-2.5-flash:streamGenerateContent"
    );
    assert_eq!(gem_reqs[1].query.as_deref(), Some("alt=sse"));
}

// ============================================================================
// 场景 2：严格网关扩展采样参数自动剥离重试
// ============================================================================

#[tokio::test]
async fn wire_strict_gateway_strips_extended_sampling_params_and_retries() {
    let h = WireHarness::start("strip-sampling").await;
    h.disable_memory_and_tools().await;
    h.configure_provider_and_route(
        "prov-strict-gw",
        "open_ai_compat",
        &h.llm_wire.openai_base_url(),
        "gpt-4o-mini",
        "sk-wire-strict-gw",
    )
    .await;

    h.create_preset(
        "preset-ext-sampling",
        "扩展采样参数预设",
        json!({
            "max_tokens": 2222,
            "max_context": 16384,
            "temperature": 0.77,
            "top_p": 0.92,
            "top_k": 40,
            "min_p": 0.08,
            "repetition_penalty": 1.12
        }),
        "你是严格网关剥离参数测试助手。",
        None,
    )
    .await;
    h.bind_session_preset("sess-strict-gw", "preset-ext-sampling")
        .await;

    // ---- 非流式 400 -> 自动剥离重试 -> 200 ----
    h.llm_wire.clear_requests();
    h.llm_wire.enqueue(ScriptedHttpResponse::json_status(
        400,
        "Bad Request",
        json!({
            "error": {
                "message": "unknown parameter: top_k",
                "type": "invalid_request_error"
            }
        }),
    ));
    h.llm_wire.enqueue(openai_json_reply("剥离扩展参数后 JSON 成功"));

    let data = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-strict-gw",
                "message": "测试非流式扩展参数剥离"
            }),
        )
        .await
        .expect_ok_data();
    assert_eq!(data["content"], "剥离扩展参数后 JSON 成功");

    let reqs = h.llm_wire.requests();
    assert_eq!(reqs.len(), 2, "非流式遇到 unknown parameter: top_k 应精确重试 1 次");
    let first = reqs[0].json();
    assert_eq!(first["top_k"].as_u64(), Some(40));
    assert_approx(first["min_p"].as_f64().unwrap(), 0.08, "first min_p");
    assert_approx(
        first["repetition_penalty"].as_f64().unwrap(),
        1.12,
        "first repetition_penalty",
    );
    assert_eq!(first["max_tokens"].as_u64(), Some(2222));

    let second = reqs[1].json();
    assert!(second.get("top_k").is_none(), "重试体必须剥离 top_k: {second}");
    assert!(second.get("min_p").is_none(), "重试体必须剥离 min_p: {second}");
    assert!(
        second.get("repetition_penalty").is_none(),
        "重试体必须剥离 repetition_penalty: {second}"
    );
    assert_eq!(second["max_tokens"].as_u64(), Some(2222), "重试体必须保留 max_tokens");

    // ---- SSE 流式 400 -> 自动剥离重试 -> 200 ----
    h.llm_wire.clear_requests();
    h.llm_wire.enqueue(ScriptedHttpResponse::json_status(
        400,
        "Bad Request",
        json!({
            "error": {
                "message": "unknown parameter: top_k",
                "type": "invalid_request_error"
            }
        }),
    ));
    h.llm_wire.enqueue(openai_sse_reply("剥离扩展参数后 SSE 成功"));

    let (sse_status, events) = h
        .post_sse(
            "/api/assistant/chat/stream",
            json!({
                "session_id": "sess-strict-gw",
                "message": "测试流式扩展参数剥离"
            }),
        )
        .await;
    assert_eq!(sse_status, StatusCode::OK);
    let (stream_text, stream_errs) = collect_sse_text_and_errors(&events);
    assert!(stream_errs.is_empty(), "SSE 剥离重试不应发出错误事件: {stream_errs:?}");
    assert_eq!(stream_text, "剥离扩展参数后 SSE 成功");

    let sse_reqs = h.llm_wire.requests();
    assert_eq!(sse_reqs.len(), 2, "SSE 遇到 unknown parameter: top_k 应精确重试 1 次");
    assert_eq!(sse_reqs[0].json()["top_k"].as_u64(), Some(40));
    let sse_second = sse_reqs[1].json();
    assert!(sse_second.get("top_k").is_none());
    assert!(sse_second.get("min_p").is_none());
    assert!(sse_second.get("repetition_penalty").is_none());
    assert_eq!(sse_second["max_tokens"].as_u64(), Some(2222));
}

// ============================================================================
// 场景 3：`max_context` 按 SillyTavern 预算真实裁剪历史（>16 轮 + prompt-preview）
// ============================================================================

#[tokio::test]
async fn wire_max_context_trims_history_over_16_turns_and_matches_prompt_preview() {
    let h = WireHarness::start("max-context-trim").await;
    h.disable_memory_and_tools().await;
    h.configure_provider_and_route(
        "prov-ctx-trim",
        "open_ai_compat",
        &h.llm_wire.openai_base_url(),
        "gpt-4o-mini",
        "sk-wire-ctx-trim",
    )
    .await;

    let sys_sentinel = "SYS_SENTINEL_ANCHOR_CTX_E2E";
    h.create_preset(
        "preset-ctx-trim",
        "预算裁剪测试预设",
        json!({
            "max_tokens": 512,
            "max_context": 32768,
            "temperature": 0.5
        }),
        sys_sentinel,
        None,
    )
    .await;
    h.bind_session_preset("sess-ctx-trim", "preset-ctx-trim")
        .await;

    // 写入 18 轮较长对话（36 条消息，严格 > 16 条以验证无硬编码 16 条上限）
    let pad = "这是一段用于消耗上下文预算的中文测试填充内容。".repeat(4);
    for turn in 1..=18u32 {
        let user_msg = format!("HIST_TURN_{turn:02}_USER {pad}");
        let reply_msg = format!("HIST_TURN_{turn:02}_ASST {pad}");
        h.llm_wire.enqueue(openai_json_reply(&reply_msg));
        let data = h
            .post(
                "/api/assistant/chat",
                json!({
                    "session_id": "sess-ctx-trim",
                    "message": user_msg
                }),
            )
            .await
            .expect_ok_data();
        assert_eq!(data["content"], reply_msg);
    }

    // 第 18 轮请求在大预算下必须完整保留早期第 1 轮和第 17 轮（证明 >16 轮不被硬截断）
    let turn18_body = h.llm_wire.requests().last().unwrap().raw_body.clone();
    assert!(
        turn18_body.contains("HIST_TURN_01_USER"),
        "大预算下第 18 轮仍应包含 HIST_TURN_01_USER（说明旧 16 条硬上限已解除）"
    );
    assert!(
        turn18_body.contains("HIST_TURN_17_ASST"),
        "大预算下第 18 轮仍应包含 HIST_TURN_17_ASST"
    );
    let untrimmed_len = turn18_body.len();

    // 调小预设 max_context，触发 SillyTavern 预算从旧到新裁剪
    h.put(
        "/api/assistant/rp/presets/preset-ctx-trim",
        json!({
            "id": "preset-ctx-trim",
            "name": "预算裁剪测试预设",
            "description": "tight context",
            "steps": [
                {
                    "id": "step-sys",
                    "name": "System",
                    "role": "system",
                    "enabled": true,
                    "pinned_position": "top",
                    "content": sys_sentinel,
                    "order": 10
                },
                {
                    "id": "step-history",
                    "name": "History",
                    "role": "system",
                    "enabled": true,
                    "pinned_position": "before_context",
                    "content": "",
                    "order": 20,
                    "marker": "chatHistory"
                }
            ],
            "sampling": {
                "max_tokens": 400,
                "max_context": 1200,
                "temperature": 0.5
            },
            "permissions": {
                "browse_read": "disabled",
                "local_annotation": "disabled",
                "moderation_write": "disabled",
                "loop_ban_write": "disabled",
                "rule_management": "disabled",
                "notification_config": "disabled",
                "embedded_browser": "disabled"
            }
        }),
    )
    .await
    .expect_ok_data();

    // 调用真实 prompt-preview 路由：POST /api/assistant/sessions/{session_id}/prompt-preview
    let preview = h
        .post(
            "/api/assistant/sessions/sess-ctx-trim/prompt-preview",
            json!({
                "draft": "LATEST_WIRE_QUERY_19"
            }),
        )
        .await
        .expect_ok_data();
    assert_eq!(preview["max_context"].as_u64(), Some(1200));
    let preview_str = preview["messages"].to_string();
    assert!(preview_str.contains(sys_sentinel), "preview 应保留系统提示词");
    assert!(
        preview_str.contains("LATEST_WIRE_QUERY_19"),
        "preview 应保留最新草稿输入"
    );
    assert!(
        preview_str.contains("HIST_TURN_18_ASST"),
        "preview 应保留最近一轮历史"
    );
    assert!(
        !preview_str.contains("HIST_TURN_01_USER") && !preview_str.contains("HIST_TURN_02_USER"),
        "preview 应按预算裁掉最早的 HIST_TURN_01/02"
    );
    let preview_tokens = preview["total_estimated_tokens"].as_u64().unwrap();
    assert!(
        preview_tokens <= 1200,
        "preview 估算 token({preview_tokens}) 应不超过 max_context(1200)"
    );

    // 真实发送第 19 轮并抓包断言 Wire 请求体
    h.llm_wire.clear_requests();
    h.llm_wire.enqueue(openai_json_reply("TRIMMED_TURN_19_OK"));
    let turn19 = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-ctx-trim",
                "message": "LATEST_WIRE_QUERY_19"
            }),
        )
        .await
        .expect_ok_data();
    assert_eq!(turn19["content"], "TRIMMED_TURN_19_OK");

    let wire_reqs = h.llm_wire.requests();
    assert_eq!(wire_reqs.len(), 1);
    let wire_body = &wire_reqs[0].raw_body;
    assert!(
        wire_body.len() < untrimmed_len,
        "裁剪后 Wire 请求体({}) 应明显小于未裁剪的第 18 轮({})",
        wire_body.len(),
        untrimmed_len
    );
    let messages_str = wire_reqs[0].json()["messages"].to_string();
    assert!(messages_str.contains(sys_sentinel), "Wire 请求应完整保留系统提示词");
    assert!(
        messages_str.contains("LATEST_WIRE_QUERY_19"),
        "Wire 请求应完整保留最新用户输入"
    );
    assert!(
        messages_str.contains("HIST_TURN_18_ASST"),
        "Wire 请求应保留最新历史轮次"
    );
    assert!(
        !messages_str.contains("HIST_TURN_01_USER") && !messages_str.contains("HIST_TURN_02_USER"),
        "Wire 请求应从旧到新裁剪掉超预算的早期轮次"
    );
}

// ============================================================================
// 场景 4：上游 400 上下文超限「完全静默」降级重发 + 无历史兜底拒绝且不冷却
// ============================================================================

#[tokio::test]
async fn wire_context_overflow_400_silent_degrade_and_hard_reject_without_cooldown() {
    let h = WireHarness::start("ctx-overflow").await;
    h.disable_memory_and_tools().await;
    h.configure_provider_and_route(
        "prov-overflow-oai",
        "open_ai_compat",
        &h.llm_wire.openai_base_url(),
        "gpt-4o-mini",
        "sk-wire-overflow-oai",
    )
    .await;

    h.create_preset(
        "preset-overflow",
        "超限静默降级预设",
        json!({
            "max_tokens": 1024,
            "max_context": 16384,
            "temperature": 0.4
        }),
        "你是超限降级验证助手。",
        None,
    )
    .await;

    // ---- 4a-1. 非流式 OpenAI 风格 400 -> 静默压缩重发成功 ----
    h.bind_session_preset("sess-overflow-oai", "preset-overflow")
        .await;
    let pad = "长历史上下文填充内容用于触发静默裁剪。".repeat(6);
    for turn in 1..=10u32 {
        h.llm_wire
            .enqueue(openai_json_reply(&format!("SEED_ASST_{turn:02} {pad}")));
        h.post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-overflow-oai",
                "message": format!("SEED_USER_{turn:02} {pad}")
            }),
        )
        .await
        .expect_ok_data();
    }

    h.llm_wire.clear_requests();
    h.llm_wire.enqueue(ScriptedHttpResponse::json_status(
        400,
        "Bad Request",
        json!({
            "error": {
                "message": "This model's maximum context length is 4096 tokens. However, you requested 5500 tokens.",
                "type": "invalid_request_error"
            }
        }),
    ));
    h.llm_wire.enqueue(openai_json_reply("静默压缩后正常回复"));

    let ok_reply = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-overflow-oai",
                "message": "请继续回答当前问题"
            }),
        )
        .await
        .expect_ok_data();
    let content = ok_reply["content"].as_str().unwrap();
    assert_eq!(content, "静默压缩后正常回复");
    for forbidden in ["重试", "降级", "上下文", "400", "error"] {
        assert!(
            !content.to_ascii_lowercase().contains(forbidden),
            "静默降级成功回复不得泄露报错/重试前缀 ({forbidden}): {content}"
        );
    }

    let reqs = h.llm_wire.requests();
    assert_eq!(reqs.len(), 2, "超限 400 应静默降级重发 1 次");
    let first_msgs = reqs[0].json()["messages"].to_string();
    let second_msgs = reqs[1].json()["messages"].to_string();
    assert!(
        second_msgs.len() < first_msgs.len(),
        "静默降级重发消息体必须明显更短：before={}, after={}",
        first_msgs.len(),
        second_msgs.len()
    );
    assert!(
        !reqs[1].raw_body.contains("SEED_USER_01"),
        "降级后应优先裁掉最旧的历史 SEED_USER_01"
    );

    // ---- 4a-2. SSE 流式 Anthropic 风格 400 -> 静默压缩重发成功 ----
    h.configure_provider_and_route(
        "prov-overflow-ant",
        "anthropic",
        &h.llm_wire.anthropic_base_url(),
        "claude-sonnet-4-20250514",
        "sk-wire-overflow-ant",
    )
    .await;
    h.bind_session_preset("sess-overflow-ant", "preset-overflow")
        .await;
    for turn in 1..=8u32 {
        h.llm_wire
            .enqueue(anthropic_json_reply(&format!("ANT_SEED_ASST_{turn:02} {pad}")));
        h.post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-overflow-ant",
                "message": format!("ANT_SEED_USER_{turn:02} {pad}")
            }),
        )
        .await
        .expect_ok_data();
    }

    h.llm_wire.clear_requests();
    h.llm_wire.enqueue(ScriptedHttpResponse::json_status(
        400,
        "Bad Request",
        json!({
            "type": "error",
            "error": {
                "type": "invalid_request_error",
                "message": "prompt is too long: 9000 tokens > 4096 maximum"
            }
        }),
    ));
    h.llm_wire.enqueue(anthropic_sse_reply("流式静默压缩成功"));

    let (sse_status, ant_events) = h
        .post_sse(
            "/api/assistant/chat/stream",
            json!({
                "session_id": "sess-overflow-ant",
                "message": "流式超限静默降级验证"
            }),
        )
        .await;
    assert_eq!(sse_status, StatusCode::OK);
    let (ant_text, ant_errs) = collect_sse_text_and_errors(&ant_events);
    assert!(ant_errs.is_empty(), "流式静默降级不得输出任何 error 事件: {ant_errs:?}");
    assert_eq!(ant_text, "流式静默压缩成功");

    let ant_reqs = h.llm_wire.requests();
    assert_eq!(ant_reqs.len(), 2, "Anthropic 流式超限应静默重发 1 次");
    assert!(
        ant_reqs[1].json()["messages"].to_string().len()
            < ant_reqs[0].json()["messages"].to_string().len(),
        "Anthropic 降级重发消息体必须明显更短"
    );

    // ---- 4b. 无旧历史可裁时硬超限 -> HTTP 400 + 「上下文设置超量」 + 不打入健康冷却 ----
    h.configure_provider_and_route(
        "prov-overflow-oai",
        "open_ai_compat",
        &h.llm_wire.openai_base_url(),
        "gpt-4o-mini",
        "sk-wire-overflow-oai",
    )
    .await;
    h.llm_wire.clear_requests();
    // 连续 3 个独立空会话均触发上游超限 400（足以超过默认 3 次失败冷却阈值）
    for i in 0..3 {
        let sid = format!("sess-hard-overflow-{i}");
        h.bind_session_preset(&sid, "preset-overflow").await;
        // 每次用户请求内部最多静默降级重试 2 次（共 3 次上游 400）
        for _ in 0..3 {
            h.llm_wire.enqueue(ScriptedHttpResponse::json_status(
                400,
                "Bad Request",
                json!({
                    "error": {
                        "message": "maximum context length is 4096 tokens",
                        "type": "invalid_request_error"
                    }
                }),
            ));
        }
        let hard = h
            .post(
                "/api/assistant/chat",
                json!({
                    "session_id": sid,
                    "message": "无历史硬超限测试输入"
                }),
            )
            .await;
        assert_eq!(
            hard.status,
            StatusCode::BAD_REQUEST,
            "无历史硬超限应返回 HTTP 400，实际 {}: {}",
            hard.status,
            hard.text
        );
        let err_msg = hard.json.as_ref().unwrap()["error"].as_str().unwrap_or("");
        assert!(
            err_msg.contains("上下文设置超量"),
            "硬超限错误信息应包含「上下文设置超量」，实际：{err_msg}"
        );
    }

    assert!(
        !h.state
            .provider_health
            .is_in_cooldown("prov-overflow-oai", Utc::now()),
        "上下文超限 400 绝不能将模型打入健康冷却"
    );

    // 紧接着发送正常短请求：必须直接打通同一供应商并返回 200
    h.bind_session_preset("sess-after-hard-overflow", "preset-overflow")
        .await;
    h.llm_wire.clear_requests();
    h.llm_wire.clear_scripted();
    h.llm_wire.enqueue(openai_json_reply("健康未受影响恢复成功"));
    let recovered = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "sess-after-hard-overflow",
                "message": "正常短请求"
            }),
        )
        .await
        .expect_ok_data();
    assert_eq!(recovered["content"], "健康未受影响恢复成功");
    assert_eq!(h.llm_wire.requests().len(), 1);
}

// ============================================================================
// 场景 5：跨日北京时间（CST UTC+8）`/api/sign/forums` 缓存边界与刷新失效
// ============================================================================

#[tokio::test]
async fn wire_sign_forums_cst_cache_and_refresh_invalidate() {
    let initial = SignForumListSnapshot {
        can_use: true,
        msign_step_num: 5,
        svip_is_sign: false,
        today_exp: 8,
        forums: vec![SignForumItem {
            fid: 2027,
            fname: "Rust语言".to_string(),
            is_sign_in: true,
            user_level: 11,
            user_exp: 5000,
            need_exp: 8000,
            cont_sign_num: 30,
            avatar: String::new(),
            user_level_name: "核心会员".to_string(),
        }],
    };
    let gw = Arc::new(RecordingSignGateway::new(initial));
    let list_calls = gw.list_calls.clone();
    let sign_calls = gw.sign_calls.clone();
    let snapshot = gw.snapshot.clone();

    let h = WireHarness::start_with_gateway("sign-cst-cache", gw).await;

    // 1. 首次拉取：穿透网关并缓存（命中当日 CST 键）
    let first = h
        .get("/api/sign/forums?account_id=acc-keeper")
        .await
        .expect_ok_data();
    assert_eq!(first["forums"][0]["is_sign_in"], true);
    assert_eq!(list_calls.load(Ordering::SeqCst), 1);

    // 2. 同日二次拉取：命中缓存，不穿透网关
    let second = h
        .get("/api/sign/forums?account_id=acc-keeper")
        .await
        .expect_ok_data();
    assert_eq!(second["forums"][0]["is_sign_in"], true);
    assert_eq!(list_calls.load(Ordering::SeqCst), 1);

    // 3. 模拟跨过北京时间 00:00（UTC 16:00）：上游签到状态重置为未签
    {
        let mut s = snapshot.lock().unwrap();
        s.today_exp = 0;
        s.forums[0].is_sign_in = false;
    }

    // 4. 带 ?refresh=true 强制绕过陈旧缓存，拿到跨日重置后的真实未签状态
    let refreshed = h
        .get("/api/sign/forums?account_id=acc-keeper&refresh=true")
        .await
        .expect_ok_data();
    assert_eq!(
        refreshed["forums"][0]["is_sign_in"], false,
        "?refresh=true 不得返回陈旧已签状态"
    );
    assert_eq!(refreshed["today_exp"], 0);
    assert_eq!(list_calls.load(Ordering::SeqCst), 2);

    // 5. 刷新后再次普通请求应命中新缓存（不再重复穿透）
    let cached_fresh = h
        .get("/api/sign/forums?account_id=acc-keeper")
        .await
        .expect_ok_data();
    assert_eq!(cached_fresh["forums"][0]["is_sign_in"], false);
    assert_eq!(list_calls.load(Ordering::SeqCst), 2);

    // 6. 执行真实单吧签到后，列表缓存必须失效，后续 GET 能立即看到最新已签状态
    let signed = h
        .post(
            "/api/sign/forum",
            json!({
                "account_id": "acc-keeper",
                "fid": 2027,
                "fname": "Rust语言"
            }),
        )
        .await
        .expect_ok_data();
    assert_eq!(signed["status"], "success");
    assert_eq!(sign_calls.load(Ordering::SeqCst), 1);

    let after_sign = h
        .get("/api/sign/forums?account_id=acc-keeper")
        .await
        .expect_ok_data();
    assert_eq!(after_sign["forums"][0]["is_sign_in"], true);
    assert_eq!(list_calls.load(Ordering::SeqCst), 3);
}

// ============================================================================
// 场景 6：高并发 SQLite WAL + 同会话 12 并发 HTTP 读写稳定性压测
// ============================================================================

#[tokio::test]
async fn wire_sqlite_wal_concurrent_same_session_stability() {
    let h = WireHarness::start("sqlite-wal-concurrency").await;
    assert_eq!(h.state.store.db_kind(), "sqlite");
    h.disable_memory_and_tools().await;
    h.configure_provider_and_route(
        "prov-concurrent",
        "open_ai_compat",
        &h.llm_wire.openai_base_url(),
        "gpt-4o-mini",
        "sk-wire-concurrent",
    )
    .await;

    let sid = "sess-wal-burst";
    h.llm_wire.enqueue(openai_json_reply("INITIAL_TURN_OK"));
    h.post(
        "/api/assistant/chat",
        json!({
            "session_id": sid,
            "message": "初始化会话消息"
        }),
    )
    .await
    .expect_ok_data();

    // 预先排入带微小抖动的并发回复，制造真实 SQLite 写入竞争
    h.llm_wire.enqueue(
        openai_json_reply("CONCURRENT_CHAT_A").with_delay(Duration::from_millis(15)),
    );
    h.llm_wire.enqueue(
        openai_json_reply("CONCURRENT_CHAT_B").with_delay(Duration::from_millis(20)),
    );

    let base_url = format!("http://{}", h.addr);
    let client = h.http.clone();
    let cfg_snapshot = h.get("/api/assistant/config").await.expect_ok_data();

    let mut set: JoinSet<(String, StatusCode, String)> = JoinSet::new();

    let spawn_req = |set: &mut JoinSet<(String, StatusCode, String)>,
                     label: &'static str,
                     method: Method,
                     path: String,
                     body: Option<Value>| {
        let c = client.clone();
        let u = format!("{base_url}{path}");
        set.spawn(async move {
            let mut req = c.request(method, u).bearer_auth(TEST_API_TOKEN);
            if let Some(b) = body {
                req = req.json(&b);
            }
            let resp = req.send().await.expect("并发 HTTP 请求不应传输失败");
            let status = resp.status();
            let text = resp.text().await.expect("并发响应体读取失败");
            (label.to_string(), status, text)
        });
    };

    // 同时发起 12 个并发读写请求（覆盖同会话双写、会话列表/消息/重命名、配置读写、预设读写、健康与统计）
    spawn_req(
        &mut set,
        "chat-write-1",
        Method::POST,
        "/api/assistant/chat".to_string(),
        Some(json!({ "session_id": sid, "message": "并发写入 1" })),
    );
    spawn_req(
        &mut set,
        "chat-write-2",
        Method::POST,
        "/api/assistant/chat".to_string(),
        Some(json!({ "session_id": sid, "message": "并发写入 2" })),
    );
    spawn_req(
        &mut set,
        "sessions-list",
        Method::GET,
        "/api/assistant/sessions".to_string(),
        None,
    );
    spawn_req(
        &mut set,
        "session-messages",
        Method::GET,
        format!("/api/assistant/sessions/{sid}/messages"),
        None,
    );
    spawn_req(
        &mut set,
        "session-rename",
        Method::PATCH,
        format!("/api/assistant/sessions/{sid}"),
        Some(json!({ "title": "并发重命名会话" })),
    );
    spawn_req(
        &mut set,
        "config-get",
        Method::GET,
        "/api/assistant/config".to_string(),
        None,
    );
    let mut cfg_updated = cfg_snapshot;
    cfg_updated["persona_instruction"] = json!("并发更新后的人设说明");
    spawn_req(
        &mut set,
        "config-put",
        Method::PUT,
        "/api/assistant/config".to_string(),
        Some(cfg_updated),
    );
    spawn_req(
        &mut set,
        "presets-list",
        Method::GET,
        "/api/assistant/rp/presets".to_string(),
        None,
    );
    spawn_req(
        &mut set,
        "preset-create-1",
        Method::POST,
        "/api/assistant/rp/presets".to_string(),
        Some(json!({
            "id": "preset-wal-1",
            "name": "WAL 并发预设 1",
            "sampling": { "max_tokens": 1024, "max_context": 8192 }
        })),
    );
    spawn_req(
        &mut set,
        "preset-create-2",
        Method::POST,
        "/api/assistant/rp/presets".to_string(),
        Some(json!({
            "id": "preset-wal-2",
            "name": "WAL 并发预设 2",
            "sampling": { "max_tokens": 2048, "max_context": 16384 }
        })),
    );
    spawn_req(
        &mut set,
        "health",
        Method::GET,
        "/api/health".to_string(),
        None,
    );
    spawn_req(
        &mut set,
        "cache-stats",
        Method::GET,
        "/api/system/cache-stats".to_string(),
        None,
    );

    let mut count = 0usize;
    while let Some(joined) = set.join_next().await {
        let (label, status, body) = joined.expect("并发任务不应 panic");
        count += 1;
        let lower = body.to_ascii_lowercase();
        assert!(
            !lower.contains("database is locked") && !lower.contains("sqlite_busy"),
            "请求 {label} 出现 SQLite 锁竞争: {status} {body}"
        );
        assert!(
            status.is_success(),
            "并发请求 {label} 未返回 2xx，实际 {status}: {body}"
        );
    }
    assert_eq!(count, 12, "应完成全部 12 个并发请求");

    // 数据一致性复核
    let msgs = h
        .get(&format!("/api/assistant/sessions/{sid}/messages"))
        .await
        .expect_ok_data();
    let msg_arr = msgs.as_array().unwrap();
    assert_eq!(msg_arr.len(), 6, "初始 2 条 + 并发 4 条应完整落盘: {msgs}");

    let presets = h.get("/api/assistant/rp/presets").await.expect_ok_data();
    let preset_ids: Vec<&str> = presets
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(preset_ids.contains(&"preset-wal-1"), "preset-wal-1 未落盘");
    assert!(preset_ids.contains(&"preset-wal-2"), "preset-wal-2 未落盘");

    let sessions = h.get("/api/assistant/sessions").await.expect_ok_data();
    let renamed = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session_id"] == sid)
        .expect("应查到测试会话");
    assert_eq!(renamed["title"], "并发重命名会话");

    let final_cfg = h.get("/api/assistant/config").await.expect_ok_data();
    assert_eq!(final_cfg["persona_instruction"], "并发更新后的人设说明");

    let health = h.get("/api/health").await.expect_ok_data();
    assert_eq!(health["status"], "ok");
}
