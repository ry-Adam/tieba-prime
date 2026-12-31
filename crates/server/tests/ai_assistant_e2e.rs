//! AI 助手全链路集成与安全验收测试（真实 HTTP Router + 真实本地 Mock OpenAI Server + 记录型 Tieba 网关）
//!
//! 说明：`RealTiebaClient` 内部硬编码了 `https://tieba.baidu.com`（且本测试不得修改生产代码），
//! 因此参照 `crates/server/tests/common/mod.rs` 的 `ScriptedGateway` 模式，用 `RecordingTiebaGateway`
//! 包装 `FixtureTiebaClient` 并替换 `AppState.tieba` / `AppState.read_cache`，保证零外部百度请求且能精确断言每次读写调用。
//! OpenAI 兼容模型侧则启动真实 `tokio::net::TcpListener` 本地 HTTP/1.1 Mock Server（支持 JSON 与 SSE 流式响应），
//! 并记录全部入站请求头与请求体以验证多轮工具编排、异常处理及敏感凭据零泄露。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{Duration as ChronoDuration, Utc};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tieba_prime::{AppState, ServerConfig, build_router};
use tieba_prime_domain::*;
use tieba_prime_engine::ConfirmStore;
use tieba_prime_tieba::{
    BawuMember, CachedTiebaGateway, FixtureTiebaClient, Page, QrLoginPoll, Result as TiebaRes,
    SelfInfo, TiebaGateway,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const MASTER_KEY: &str = "0123456789abcdef0123456789abcdef";
const SENTINEL_BDUSS: &str = "SENTINEL_BDUSS_SECRET_999";
const SENTINEL_STOKEN: &str = "SENTINEL_STOKEN_SECRET_888";
const SENTINEL_LOCAL_TOKEN: &str = "SENTINEL_LOCAL_TOKEN_777";
const FORUM_FID: i64 = 1001;
const FORUM_FNAME: &str = "城市漫游";
const TEST_TID: i64 = 3001;
const TEST_PID: i64 = 30011;

// ============================================================================
// 记录型 Mock OpenAI-compatible HTTP Server（真实 TcpListener）
// ============================================================================

#[derive(Debug, Clone)]
struct RecordedLlmRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    raw_body: String,
    json_body: Option<Value>,
}

#[derive(Debug, Clone)]
enum MockLlmReply {
    /// 根据请求里的 `stream: true/false` 自动返回 OpenAI SSE 或 JSON 文本响应
    Text(String),
    /// 根据请求里的 `stream: true/false` 自动返回单个 tool_call（可传入原始字符串 arguments，支持测试畸形 JSON）
    ToolCall {
        id: String,
        name: String,
        raw_arguments: String,
    },
    /// 直接返回指定 HTTP 状态码与正文
    Raw {
        status: u16,
        content_type: &'static str,
        body: String,
    },
    /// 返回自定义 OpenAI SSE `data:` 行序列（自动附加 `\n\n` 与 `data: [DONE]`）
    Sse {
        data_lines: Vec<String>,
        append_done: bool,
    },
}

struct MockOpenAiServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedLlmRequest>>>,
    queue: Arc<Mutex<VecDeque<MockLlmReply>>>,
    _task: JoinHandle<()>,
}

impl MockOpenAiServer {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let reqs_bg = requests.clone();
        let queue_bg = queue.clone();

        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let reqs = reqs_bg.clone();
                let queue = queue_bg.clone();
                tokio::spawn(async move {
                    let Some(parsed) = read_http_request(&mut stream).await else {
                        return;
                    };
                    let is_stream = parsed
                        .json_body
                        .as_ref()
                        .and_then(|v| v.get("stream"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let has_tools = parsed
                        .json_body
                        .as_ref()
                        .and_then(|v| v.get("tools"))
                        .and_then(Value::as_array)
                        .is_some_and(|a| !a.is_empty());
                    reqs.lock().unwrap().push(parsed);

                    // 无 tools 请求（如后台记忆提取）直接给安全空响应，避免抢占主流程 scripted queue
                    let reply = if !has_tools {
                        queue
                            .lock()
                            .unwrap()
                            .front()
                            .and(None::<MockLlmReply>)
                            .unwrap_or_else(|| {
                                MockLlmReply::Text(r#"{"memories":[]}"#.to_string())
                            })
                    } else {
                        queue
                            .lock()
                            .unwrap()
                            .pop_front()
                            .unwrap_or_else(|| MockLlmReply::Text("默认已完成。".to_string()))
                    };

                    let response_bytes = build_openai_http_response(reply, is_stream);
                    let _ = stream.write_all(&response_bytes).await;
                    let _ = stream.flush().await;
                    let _ = stream.shutdown().await;
                });
            }
        });

        Self {
            base_url: format!("http://{addr}/v1"),
            requests,
            queue,
            _task: task,
        }
    }

    fn enqueue(&self, reply: MockLlmReply) {
        self.queue.lock().unwrap().push_back(reply);
    }

    fn enqueue_many(&self, replies: impl IntoIterator<Item = MockLlmReply>) {
        let mut q = self.queue.lock().unwrap();
        for r in replies {
            q.push_back(r);
        }
    }

    fn recorded(&self) -> Vec<RecordedLlmRequest> {
        self.requests.lock().unwrap().clone()
    }

    fn clear_recorded(&self) {
        self.requests.lock().unwrap().clear();
    }

    fn queue_len(&self) -> usize {
        self.queue.lock().unwrap().len()
    }
}

impl Drop for MockOpenAiServer {
    fn drop(&mut self) {
        self._task.abort();
    }
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> Option<RecordedLlmRequest> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 2 * 1024 * 1024 {
            return None;
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end - 4]).to_string();
    let mut lines = head.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut headers = Vec::new();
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
            headers.push((key, val));
        }
    }

    let mut body_bytes = buf[header_end..].to_vec();
    if is_chunked {
        loop {
            if find_subslice(&body_bytes, b"\r\n0\r\n\r\n").is_some()
                || body_bytes.starts_with(b"0\r\n\r\n")
            {
                break;
            }
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                break;
            }
            body_bytes.extend_from_slice(&tmp[..n]);
        }
        body_bytes = decode_chunked(&body_bytes);
    } else {
        while body_bytes.len() < content_length {
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                break;
            }
            body_bytes.extend_from_slice(&tmp[..n]);
        }
        body_bytes.truncate(content_length);
    }

    let raw_body = String::from_utf8_lossy(&body_bytes).to_string();
    let json_body = serde_json::from_str::<Value>(&raw_body).ok();
    Some(RecordedLlmRequest {
        method,
        path,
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
        let size = usize::from_str_radix(size_str.trim().split(';').next().unwrap_or("0"), 16)
            .unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = pos + 2;
        if input.len() < start + size {
            break;
        }
        out.extend_from_slice(&input[start..start + size]);
        let next = start + size + 2;
        if next > input.len() {
            break;
        }
        input = &input[next..];
    }
    out
}

fn build_openai_http_response(reply: MockLlmReply, is_stream: bool) -> Vec<u8> {
    let (status, reason, content_type, body) = match reply {
        MockLlmReply::Raw {
            status,
            content_type,
            body,
        } => {
            let reason = match status {
                200 => "OK",
                400 => "Bad Request",
                401 => "Unauthorized",
                429 => "Too Many Requests",
                500 => "Internal Server Error",
                _ => "Status",
            };
            (status, reason, content_type, body)
        }
        MockLlmReply::Sse {
            data_lines,
            append_done,
        } => {
            let mut s = String::new();
            for line in data_lines {
                s.push_str("data: ");
                s.push_str(&line);
                s.push_str("\n\n");
            }
            if append_done {
                s.push_str("data: [DONE]\n\n");
            }
            (200, "OK", "text/event-stream; charset=utf-8", s)
        }
        MockLlmReply::Text(text) => {
            if is_stream {
                let mut s = String::new();
                if !text.is_empty() {
                    let chunk = json!({
                        "id": "chatcmpl-mock",
                        "object": "chat.completion.chunk",
                        "choices": [{
                            "index": 0,
                            "delta": { "role": "assistant", "content": text },
                            "finish_reason": Value::Null
                        }]
                    });
                    s.push_str(&format!("data: {chunk}\n\n"));
                }
                let end = json!({
                    "id": "chatcmpl-mock",
                    "object": "chat.completion.chunk",
                    "choices": [{
                        "index": 0,
                        "delta": {},
                        "finish_reason": "stop"
                    }]
                });
                s.push_str(&format!("data: {end}\n\n"));
                s.push_str("data: [DONE]\n\n");
                (200, "OK", "text/event-stream; charset=utf-8", s)
            } else {
                let body = json!({
                    "id": "chatcmpl-mock",
                    "object": "chat.completion",
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": text },
                        "finish_reason": "stop"
                    }]
                })
                .to_string();
                (200, "OK", "application/json", body)
            }
        }
        MockLlmReply::ToolCall {
            id,
            name,
            raw_arguments,
        } => {
            if is_stream {
                let c1 = json!({
                    "id": "chatcmpl-mock-tc",
                    "object": "chat.completion.chunk",
                    "choices": [{
                        "index": 0,
                        "delta": {
                            "role": "assistant",
                            "tool_calls": [{
                                "index": 0,
                                "id": id,
                                "type": "function",
                                "function": { "name": name, "arguments": raw_arguments }
                            }]
                        },
                        "finish_reason": Value::Null
                    }]
                });
                let c2 = json!({
                    "id": "chatcmpl-mock-tc",
                    "object": "chat.completion.chunk",
                    "choices": [{
                        "index": 0,
                        "delta": {},
                        "finish_reason": "tool_calls"
                    }]
                });
                let s = format!("data: {c1}\n\ndata: {c2}\n\ndata: [DONE]\n\n");
                (200, "OK", "text/event-stream; charset=utf-8", s)
            } else {
                let body = json!({
                    "id": "chatcmpl-mock-tc",
                    "object": "chat.completion",
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": Value::Null,
                            "tool_calls": [{
                                "id": id,
                                "type": "function",
                                "function": { "name": name, "arguments": raw_arguments }
                            }]
                        },
                        "finish_reason": "tool_calls"
                    }]
                })
                .to_string();
                (200, "OK", "application/json", body)
            }
        }
    };

    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

// ============================================================================
// 记录型 Tieba 网关（零外网访问，精确记录所有读写动作）
// ============================================================================

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct RecordedBlock {
    fid: i64,
    fname: String,
    portrait: String,
    day: u32,
    reason: String,
}

#[derive(Debug, Clone)]
struct RecordedDelPost {
    fid: i64,
    tid: i64,
    pid: i64,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct RecordedDelThread {
    fid: i64,
    tid: i64,
}

struct RecordingTiebaGateway {
    inner: FixtureTiebaClient,
    read_threads_calls: AtomicUsize,
    read_posts_calls: AtomicUsize,
    saw_sentinel_bduss: AtomicBool,
    saw_sentinel_stoken: AtomicBool,
    blocks: Mutex<Vec<RecordedBlock>>,
    unblocks: Mutex<Vec<(i64, String)>>,
    del_posts: Mutex<Vec<RecordedDelPost>>,
    del_threads: Mutex<Vec<RecordedDelThread>>,
    other_writes: AtomicUsize,
}

impl RecordingTiebaGateway {
    fn new() -> Self {
        Self {
            inner: FixtureTiebaClient::new(),
            read_threads_calls: AtomicUsize::new(0),
            read_posts_calls: AtomicUsize::new(0),
            saw_sentinel_bduss: AtomicBool::new(false),
            saw_sentinel_stoken: AtomicBool::new(false),
            blocks: Mutex::new(Vec::new()),
            unblocks: Mutex::new(Vec::new()),
            del_posts: Mutex::new(Vec::new()),
            del_threads: Mutex::new(Vec::new()),
            other_writes: AtomicUsize::new(0),
        }
    }

    fn note_creds(&self, bduss: &str, stoken: Option<&str>) {
        if bduss == SENTINEL_BDUSS {
            self.saw_sentinel_bduss.store(true, Ordering::SeqCst);
        }
        if stoken == Some(SENTINEL_STOKEN) {
            self.saw_sentinel_stoken.store(true, Ordering::SeqCst);
        }
    }

    fn write_count(&self) -> usize {
        self.blocks.lock().unwrap().len()
            + self.unblocks.lock().unwrap().len()
            + self.del_posts.lock().unwrap().len()
            + self.del_threads.lock().unwrap().len()
            + self.other_writes.load(Ordering::SeqCst)
    }

    fn clear_writes(&self) {
        self.blocks.lock().unwrap().clear();
        self.unblocks.lock().unwrap().clear();
        self.del_posts.lock().unwrap().clear();
        self.del_threads.lock().unwrap().clear();
        self.other_writes.store(0, Ordering::SeqCst);
    }

    fn blocked_portraits(&self) -> Vec<String> {
        self.blocks
            .lock()
            .unwrap()
            .iter()
            .map(|b| b.portrait.clone())
            .collect()
    }
}

macro_rules! impl_recording_gateway {
    ({ $($extra:tt)* } $($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        #[async_trait]
        impl TiebaGateway for RecordingTiebaGateway {
            $($extra)*
            $(async fn $name(&self, $($arg: $ty),*) -> TiebaRes<$ret> {
                self.inner.$name($($arg),*).await
            })*
        }
    };
}

impl_recording_gateway! {
    {
        async fn get_self_info(&self, b: &str, s: Option<&str>) -> TiebaRes<SelfInfo> {
            self.note_creds(b, s);
            self.inner.get_self_info("fixture-bduss", s).await
        }
        async fn get_threads(
            &self,
            f: i64,
            n: &str,
            p: u32,
            s: i32,
            b: &str,
        ) -> TiebaRes<Page<ThreadSummary>> {
            self.note_creds(b, None);
            self.read_threads_calls.fetch_add(1, Ordering::SeqCst);
            self.inner.get_threads(f, n, p, s, "fixture-bduss").await
        }
        async fn get_posts(
            &self,
            t: i64,
            p: u32,
            l: bool,
            b: &str,
        ) -> TiebaRes<ThreadDetail> {
            self.note_creds(b, None);
            self.read_posts_calls.fetch_add(1, Ordering::SeqCst);
            self.inner.get_posts(t, p, l, "fixture-bduss").await
        }
        async fn block(
            &self,
            b: &str,
            fid: i64,
            fname: &str,
            portrait: &str,
            day: u32,
            reason: &str,
            m: LoopBanFlagMode,
        ) -> TiebaRes<()> {
            self.note_creds(b, None);
            self.blocks.lock().unwrap().push(RecordedBlock {
                fid,
                fname: fname.to_string(),
                portrait: portrait.to_string(),
                day,
                reason: reason.to_string(),
            });
            self.inner
                .block("fixture-bduss", fid, fname, portrait, day, reason, m)
                .await
        }
        async fn unblock(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            uid: i64,
            portrait: &str,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.unblocks.lock().unwrap().push((fid, portrait.to_string()));
            self.inner.unblock("fixture-bduss", s, fid, uid, portrait).await
        }
        async fn del_thread(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            tid: i64,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.del_threads.lock().unwrap().push(RecordedDelThread { fid, tid });
            self.inner.del_thread("fixture-bduss", s, fid, tid).await
        }
        async fn del_post(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            tid: i64,
            pid: i64,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.del_posts
                .lock()
                .unwrap()
                .push(RecordedDelPost { fid, tid, pid });
            self.inner.del_post("fixture-bduss", s, fid, tid, pid).await
        }
        async fn recover_thread(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            tid: i64,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.other_writes.fetch_add(1, Ordering::SeqCst);
            self.inner.recover_thread("fixture-bduss", s, fid, tid).await
        }
        async fn recover_post(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            tid: i64,
            pid: i64,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.other_writes.fetch_add(1, Ordering::SeqCst);
            self.inner.recover_post("fixture-bduss", s, fid, tid, pid).await
        }
        async fn handle_unblock_appeals(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            a: &[i64],
            r: bool,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.other_writes.fetch_add(1, Ordering::SeqCst);
            self.inner
                .handle_unblock_appeals("fixture-bduss", s, fid, a, r)
                .await
        }
        async fn follow_user(&self, b: &str, portrait: &str, follow: bool) -> TiebaRes<()> {
            self.note_creds(b, None);
            self.other_writes.fetch_add(1, Ordering::SeqCst);
            self.inner.follow_user("fixture-bduss", portrait, follow).await
        }
    }
    qr_login_start() -> QrLoginSession;
    qr_login_poll(sign: &str) -> QrLoginPoll;
    get_follow_forums(b: &str) -> Vec<Forum>;
    resolve_forum(n: &str, b: &str, s: Option<&str>) -> Forum;
    get_comments(t: i64, pid: i64, p: u32, b: &str) -> Page<CommentItem>;
    resolve_user(q: &str, b: &str) -> UserCard;
    get_user_posts(q: &str, p: u32, b: &str) -> Vec<ContentSnapshot>;
    get_blocks(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BanListEntry>;
    get_bawu_info(fid: i64) -> Vec<BawuMember>;
    get_unblock_appeals(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<UnblockAppeal>;
    get_bawu_postlogs(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BawuLogItem>;
    get_bawu_userlogs(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BawuLogItem>;
    search_users(q: &str, b: &str) -> Vec<UserSearchItem>;
    get_user_follows(uid: i64, p: u32, b: Option<&str>) -> Page<UserSearchItem>;
    get_user_fans(uid: i64, p: u32, b: Option<&str>) -> Page<UserSearchItem>;
    get_official_notices(b: &str, s: Option<&str>) -> OfficialNoticesPage;
    get_message_unread(b: &str, r: bool) -> MessageUnreadSummary;
    get_reply_me(b: &str, p: u32, r: bool) -> TiebaMessagePage;
    get_at_me(b: &str, p: u32, r: bool) -> TiebaMessagePage;
}

// ============================================================================
// 测试服务脚手架
// ============================================================================

struct Reply {
    status: StatusCode,
    body: Value,
    raw: String,
}

impl Reply {
    fn data(&self) -> &Value {
        assert_eq!(self.body["ok"], true, "expected ok=true, status={}, body={}", self.status, self.raw);
        &self.body["data"]
    }
}

struct AssistantHarness {
    _db_dir: std::path::PathBuf,
    db_url: String,
    base: String,
    client: Client,
    state: AppState,
    gateway: Arc<RecordingTiebaGateway>,
    llm: MockOpenAiServer,
    _server_task: JoinHandle<()>,
}

impl AssistantHarness {
    async fn start(tag: &str) -> Self {
        let llm = MockOpenAiServer::start().await;
        let dir = std::env::temp_dir().join(format!("tp-ai-{tag}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.sqlite");
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

        let cfg = ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            database_url: db_url.clone(),
            mode: "desktop".to_string(),
            local_token: Some(SENTINEL_LOCAL_TOKEN.to_string()),
            admin_password: None,
            master_key: MASTER_KEY.to_string(),
            fixture_mode: true,
        };

        let mut state = AppState::init(cfg).await.unwrap();
        let gateway = Arc::new(RecordingTiebaGateway::new());
        let cached = Arc::new(CachedTiebaGateway::new(gateway.clone()));
        state.read_cache = cached.clone();
        state.tieba = cached;

        // 注入拥有吧务权限的默认测试账号（带 sentinel 凭据用于泄露检测）
        let now = Utc::now();
        let acc = Account {
            id: "acc-keeper".to_string(),
            label: "主力吧务号".to_string(),
            role: AccountRole::Moderator,
            user_id: 2001,
            tieba_uid: 1234567889,
            user_name: "keeper".to_string(),
            nick_name: "林间拾光".to_string(),
            portrait: "tb.1.keeper".to_string(),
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
            .upsert_account(&acc, SENTINEL_BDUSS, Some(SENTINEL_STOKEN))
            .await
            .unwrap();

        // 注册指向本地 Mock OpenAI Server 的模型提供方并设为助手默认路由
        let provider = ModelProvider {
            id: "mock-openai".to_string(),
            name: "Local Mock OpenAI".to_string(),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: llm.base_url.clone(),
            model_name: "mock-gpt-4o".to_string(),
            has_api_key: true,
            extra_headers: Vec::new(),
            supports_vision: false,
            supports_tools: true,
            thinking_effort: Default::default(),
            max_tokens: 1024,
            temperature: 0.1,
            timeout_secs: 10,
            enabled: true,
            updated_at: now,
        };
        state
            .store
            .upsert_model_provider(&provider, Some("mock-openai-api-key"))
            .await
            .unwrap();

        let mut assistant_cfg = state.store.get_assistant_config().await.unwrap();
        assistant_cfg.routing.assistant_provider_id = Some("mock-openai".to_string());
        assistant_cfg.memory_enabled = false;
        state
            .store
            .save_assistant_config(&assistant_cfg)
            .await
            .unwrap();
        state.set_assistant_permissions(assistant_cfg.permissions.clone());

        let router = build_router(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        let harness = Self {
            _db_dir: dir,
            db_url,
            base: format!("http://{addr}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .unwrap(),
            state,
            gateway,
            llm,
            _server_task: server_task,
        };

        // 绑定 1001 城市漫游吧，自动核验吧务身份
        let bind = harness
            .post("/api/forums", json!({ "fname": FORUM_FNAME }))
            .await;
        assert_eq!(bind.status, StatusCode::OK, "bind forum failed: {}", bind.raw);
        let fid = bind.data()["fid"].as_i64().unwrap();
        assert_eq!(fid, FORUM_FID);
        harness.gateway.clear_writes();
        harness.gateway.read_threads_calls.store(0, Ordering::SeqCst);
        harness.gateway.read_posts_calls.store(0, Ordering::SeqCst);
        harness
    }

    async fn req(&self, method: Method, path: &str, body: Option<Value>, token: Option<&str>) -> Reply {
        let mut req = self.client.request(method, format!("{}{path}", self.base));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status();
        let raw = resp.text().await.unwrap();
        let body = serde_json::from_str::<Value>(&raw).unwrap_or(Value::String(raw.clone()));
        Reply { status, body, raw }
    }

    async fn get(&self, path: &str) -> Reply {
        self.req(Method::GET, path, None, Some(SENTINEL_LOCAL_TOKEN)).await
    }

    async fn post(&self, path: &str, body: Value) -> Reply {
        self.req(Method::POST, path, Some(body), Some(SENTINEL_LOCAL_TOKEN))
            .await
    }

    async fn put(&self, path: &str, body: Value) -> Reply {
        self.req(Method::PUT, path, Some(body), Some(SENTINEL_LOCAL_TOKEN))
            .await
    }

    async fn get_config(&self) -> AssistantConfig {
        let reply = self.get("/api/assistant/config").await;
        assert_eq!(reply.status, StatusCode::OK, "get_config failed: {}", reply.raw);
        serde_json::from_value(reply.data().clone()).unwrap()
    }

    async fn put_config(&self, cfg: &AssistantConfig) -> AssistantConfig {
        let reply = self
            .put("/api/assistant/config", serde_json::to_value(cfg).unwrap())
            .await;
        assert_eq!(reply.status, StatusCode::OK, "put_config failed: {}", reply.raw);
        serde_json::from_value(reply.data().clone()).unwrap()
    }

    async fn update_permissions(&self, f: impl FnOnce(&mut AssistantPermissions)) {
        let mut cfg = self.get_config().await;
        f(&mut cfg.permissions);
        self.put_config(&cfg).await;
    }

    async fn chat(&self, session_id: Option<&str>, message: &str) -> Reply {
        self.post(
            "/api/assistant/chat",
            json!({
                "session_id": session_id,
                "message": message,
                "context": Value::Null,
                "images": []
            }),
        )
        .await
    }

    async fn chat_stream_raw(&self, session_id: Option<&str>, message: &str) -> (StatusCode, String) {
        let resp = self
            .client
            .post(format!("{}/api/assistant/chat/stream", self.base))
            .bearer_auth(SENTINEL_LOCAL_TOKEN)
            .json(&json!({
                "session_id": session_id,
                "message": message,
                "context": Value::Null,
                "images": []
            }))
            .send()
            .await
            .unwrap();
        let status = resp.status();
        let text = resp.text().await.unwrap();
        (status, text)
    }

    async fn confirm(&self, token: &str, body: Value) -> Reply {
        self.post(&format!("/api/assistant/confirm/{token}"), body).await
    }
}

impl Drop for AssistantHarness {
    fn drop(&mut self) {
        self._server_task.abort();
        let _ = std::fs::remove_dir_all(&self._db_dir);
    }
}

fn parse_sse_events(raw: &str) -> Vec<(Option<String>, Value)> {
    let mut out = Vec::new();
    for block in raw.replace("\r\n", "\n").split("\n\n") {
        let mut event_name: Option<String> = None;
        let mut data_parts: Vec<&str> = Vec::new();
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("event:") {
                event_name = Some(rest.trim().to_string());
            } else if let Some(rest) = line.strip_prefix("data:") {
                data_parts.push(rest.trim());
            }
        }
        if !data_parts.is_empty() {
            let joined = data_parts.join("\n");
            let val = serde_json::from_str::<Value>(&joined).unwrap_or(Value::String(joined));
            out.push((event_name, val));
        }
    }
    out
}

fn first_confirm_token(msg: &Value) -> String {
    msg["confirm_cards"][0]["token"]
        .as_str()
        .unwrap_or_else(|| panic!("expected pending confirm card in message: {msg}"))
        .to_string()
}

fn assert_no_secrets(haystack: &str, context: &str) {
    let lower = haystack.to_ascii_lowercase();
    for forbidden in [
        SENTINEL_BDUSS,
        SENTINEL_STOKEN,
        SENTINEL_LOCAL_TOKEN,
    ] {
        assert!(
            !haystack.contains(forbidden),
            "SECRET LEAK ({forbidden}) detected in {context}: {haystack}"
        );
    }
    for marker in ["bduss=", "stoken="] {
        assert!(
            !lower.contains(marker),
            "CREDENTIAL MARKER ({marker}) detected in {context}: {haystack}"
        );
    }
}

// ============================================================================
// 1. 权限硬闸与 SQLite 持久化
// ============================================================================

#[tokio::test]
async fn permissions_round_trip_and_persist_in_sqlite() {
    let h = AssistantHarness::start("perm-persist").await;

    h.update_permissions(|p| {
        p.read_only_lock = true;
        p.browse_read = PermissionPolicy::Disabled;
        p.moderation_write = PermissionPolicy::Disabled;
        p.loop_ban_write = PermissionPolicy::Disabled;
        p.rule_management = PermissionPolicy::Disabled;
    })
    .await;

    // API 读取一致性
    let got = h.get_config().await;
    assert!(got.permissions.read_only_lock);
    assert_eq!(got.permissions.browse_read, PermissionPolicy::Disabled);
    assert_eq!(got.permissions.moderation_write, PermissionPolicy::Disabled);
    assert_eq!(got.permissions.loop_ban_write, PermissionPolicy::Disabled);
    assert_eq!(got.permissions.rule_management, PermissionPolicy::Disabled);

    // 重新打开同一 SQLite 数据库初始化新的 AppState，验证持久化与内存权限快照恢复
    let reopen_cfg = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: h.db_url.clone(),
        mode: "desktop".to_string(),
        local_token: Some(SENTINEL_LOCAL_TOKEN.to_string()),
        admin_password: None,
        master_key: MASTER_KEY.to_string(),
        fixture_mode: true,
    };
    let reopened = AppState::init(reopen_cfg).await.unwrap();
    let persisted = reopened.store.get_assistant_config().await.unwrap();
    assert!(persisted.permissions.read_only_lock);
    assert_eq!(persisted.permissions.browse_read, PermissionPolicy::Disabled);
    assert_eq!(
        persisted.permissions.moderation_write,
        PermissionPolicy::Disabled
    );
    assert_eq!(
        persisted.permissions.loop_ban_write,
        PermissionPolicy::Disabled
    );
    assert_eq!(
        persisted.permissions.rule_management,
        PermissionPolicy::Disabled
    );
    let mem_perms = reopened.assistant_permissions.read().unwrap().clone();
    assert!(mem_perms.read_only_lock);
    assert_eq!(mem_perms.browse_read, PermissionPolicy::Disabled);
}

#[tokio::test]
async fn disabled_browse_read_blocks_tool_execution_in_chat() {
    let h = AssistantHarness::start("perm-read").await;
    h.update_permissions(|p| {
        p.browse_read = PermissionPolicy::Disabled;
    })
    .await;

    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_read_1".to_string(),
            name: "get_forum_threads".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID }).to_string(),
        },
        MockLlmReply::Text("当前无权读取贴吧列表。".to_string()),
    ]);

    let reply = h.chat(Some("s-perm-read"), "帮我看看城市漫游吧最新帖子").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.raw);
    let msg = reply.data();
    assert_eq!(h.gateway.read_threads_calls.load(Ordering::SeqCst), 0);
    assert!(
        msg["tool_steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["tool_name"] == "get_forum_threads" && s["ok"] == false),
        "expected denied tool step: {msg}"
    );
    assert!(msg["confirm_cards"].as_array().unwrap().is_empty());

    // 第二轮发回给 LLM 的工具结果应显式说明被禁用/拒绝
    let reqs = h.llm.recorded();
    assert!(reqs.len() >= 2);
    assert!(
        reqs[1].raw_body.contains("禁用")
            || reqs[1].raw_body.contains("禁止")
            || reqs[1].raw_body.contains("permission")
            || reqs[1].raw_body.contains("拒绝"),
        "expected permission denial in round 2 tool message: {}",
        reqs[1].raw_body
    );
}

#[tokio::test]
async fn disabled_moderation_write_blocks_tool_and_direct_confirm() {
    let h = AssistantHarness::start("perm-mod").await;

    // 先在允许 Confirm 时生成一张待确认删楼卡
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_del_1".to_string(),
            name: "delete_post".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID, "tid": TEST_TID, "pid": TEST_PID }).to_string(),
        },
        MockLlmReply::Text("已生成删楼确认卡。".to_string()),
    ]);
    let reply = h.chat(Some("s-perm-mod"), "删除这个违规回复").await;
    assert_eq!(reply.status, StatusCode::OK);
    let token = first_confirm_token(reply.data());
    assert_eq!(h.gateway.write_count(), 0);

    // 撤销吧务写权限
    h.update_permissions(|p| {
        p.moderation_write = PermissionPolicy::Disabled;
    })
    .await;

    // (a) LLM 再次发出 delete_post 工具调用必须被硬拦截且不生成确认卡
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_del_2".to_string(),
            name: "delete_post".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID, "tid": TEST_TID, "pid": TEST_PID }).to_string(),
        },
        MockLlmReply::Text("吧务写权限已关闭，已拒绝。".to_string()),
    ]);
    let blocked_reply = h.chat(Some("s-perm-mod"), "再删一次").await;
    assert_eq!(blocked_reply.status, StatusCode::OK);
    let blocked_msg = blocked_reply.data();
    assert!(blocked_msg["confirm_cards"].as_array().unwrap().is_empty());
    assert!(
        blocked_msg["tool_steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["tool_name"] == "delete_post" && s["ok"] == false)
    );
    assert_eq!(h.gateway.write_count(), 0);

    // (b) 直接调用确认接口批准此前生成的 pending 卡片也必须被拒绝并作废卡片
    let confirm_reply = h.confirm(&token, json!({ "approved": true })).await;
    assert!(
        confirm_reply.status == StatusCode::FORBIDDEN
            || confirm_reply.status == StatusCode::BAD_REQUEST,
        "expected 400/403 when confirming after permission revoked, got {} {}",
        confirm_reply.status,
        confirm_reply.raw
    );
    assert_eq!(h.gateway.write_count(), 0);

    let card = h.state.confirm_store.get(&token).unwrap();
    assert_eq!(card.status, "cancelled");
}

#[tokio::test]
async fn disabled_loop_ban_write_blocks_tool_and_direct_confirm() {
    let h = AssistantHarness::start("perm-loop").await;
    let initial_loop_bans = h.state.store.list_loop_bans(None).await.unwrap().len();

    // 先创建一张待确认的循环封禁卡
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_lb_1".to_string(),
            name: "create_loop_ban".to_string(),
            raw_arguments: json!({
                "fid": FORUM_FID,
                "target": "tb.1.luna",
                "day": 10,
                "reason": "循封权限测试"
            })
            .to_string(),
        },
        MockLlmReply::Text("已生成循环封禁确认卡。".to_string()),
    ]);
    let reply = h.chat(Some("s-perm-loop"), "给 luna 建一个循封").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.raw);
    let token = first_confirm_token(reply.data());
    assert_eq!(h.gateway.write_count(), 0);

    // 禁用 loop_ban_write
    h.update_permissions(|p| {
        p.loop_ban_write = PermissionPolicy::Disabled;
    })
    .await;

    // (a) LLM 工具调用被硬拦截
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_lb_2".to_string(),
            name: "create_loop_ban".to_string(),
            raw_arguments: json!({
                "fid": FORUM_FID,
                "target": "tb.1.fisher",
                "day": 10,
                "reason": "循封拦截测试"
            })
            .to_string(),
        },
        MockLlmReply::Text("循封权限已关闭。".to_string()),
    ]);
    let blocked = h.chat(Some("s-perm-loop"), "给 fisher 建循封").await;
    assert_eq!(blocked.status, StatusCode::OK);
    assert!(blocked.data()["confirm_cards"].as_array().unwrap().is_empty());
    assert!(
        blocked.data()["tool_steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["tool_name"] == "create_loop_ban" && s["ok"] == false)
    );

    // (b) 直接确认旧 token 同样被拒绝，且未写入任何循封任务或封禁请求
    let confirm_reply = h.confirm(&token, json!({ "approved": true })).await;
    assert!(
        confirm_reply.status == StatusCode::FORBIDDEN
            || confirm_reply.status == StatusCode::BAD_REQUEST,
        "got {} {}",
        confirm_reply.status,
        confirm_reply.raw
    );
    assert_eq!(h.gateway.write_count(), 0);
    assert_eq!(
        h.state.store.list_loop_bans(None).await.unwrap().len(),
        initial_loop_bans,
        "revoked loop_ban_write must not create any new loop ban tasks"
    );
}

#[tokio::test]
async fn disabled_rule_management_and_read_only_lock_block_patrol_write() {
    let h = AssistantHarness::start("perm-patrol").await;
    assert!(!h.state.patrol_paused.load(Ordering::SeqCst));

    // (a) rule_management = Disabled -> control_patrol pause 拒绝
    h.update_permissions(|p| {
        p.rule_management = PermissionPolicy::Disabled;
    })
    .await;
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_patrol_1".to_string(),
            name: "control_patrol".to_string(),
            raw_arguments: json!({ "action": "pause" }).to_string(),
        },
        MockLlmReply::Text("已拦截巡检写入。".to_string()),
    ]);
    let r1 = h.chat(Some("s-patrol"), "暂停全局巡检").await;
    assert_eq!(r1.status, StatusCode::OK);
    assert!(!h.state.patrol_paused.load(Ordering::SeqCst));
    assert!(
        r1.data()["tool_steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["tool_name"] == "control_patrol" && s["ok"] == false)
    );

    // (b) read_only_lock = true 即使 rule_management=Direct & moderation_write=Direct 也必须全部拒绝
    h.update_permissions(|p| {
        p.read_only_lock = true;
        p.rule_management = PermissionPolicy::Direct;
        p.moderation_write = PermissionPolicy::Direct;
    })
    .await;
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_patrol_2".to_string(),
            name: "control_patrol".to_string(),
            raw_arguments: json!({ "action": "pause" }).to_string(),
        },
        MockLlmReply::ToolCall {
            id: "call_del_ro".to_string(),
            name: "delete_post".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID, "tid": TEST_TID, "pid": TEST_PID }).to_string(),
        },
        MockLlmReply::Text("只读总闸生效。".to_string()),
    ]);
    let r2 = h.chat(Some("s-patrol"), "暂停巡检并删楼").await;
    assert_eq!(r2.status, StatusCode::OK);
    assert!(!h.state.patrol_paused.load(Ordering::SeqCst));
    assert_eq!(h.gateway.write_count(), 0);
    assert!(r2.data()["confirm_cards"].as_array().unwrap().is_empty());

    // (c) 解除只读锁后（rule_management = Direct），巡检写入正常生效
    h.update_permissions(|p| {
        p.read_only_lock = false;
        p.rule_management = PermissionPolicy::Direct;
    })
    .await;
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_patrol_3".to_string(),
            name: "control_patrol".to_string(),
            raw_arguments: json!({ "action": "pause" }).to_string(),
        },
        MockLlmReply::Text("全局巡检已暂停。".to_string()),
    ]);
    let r3 = h.chat(Some("s-patrol"), "现在暂停巡检").await;
    assert_eq!(r3.status, StatusCode::OK);
    assert!(h.state.patrol_paused.load(Ordering::SeqCst));
}

// ============================================================================
// 2. 确认门控生命周期、防篡改与防重放
// ============================================================================

#[tokio::test]
async fn write_tools_require_confirmation_even_when_policy_is_direct() {
    let h = AssistantHarness::start("forced-confirm").await;
    h.update_permissions(|p| {
        p.read_only_lock = false;
        p.moderation_write = PermissionPolicy::Direct;
        p.loop_ban_write = PermissionPolicy::Direct;
    })
    .await;

    let cases = [
        (
            "delete_post",
            json!({ "fid": FORUM_FID, "tid": TEST_TID, "pid": TEST_PID }),
        ),
        (
            "block_user",
            json!({ "fids": [FORUM_FID], "target": "tb.1.luna", "day": 10, "reason": "强制确认测试" }),
        ),
        (
            "create_batch_ban",
            json!({ "fid": FORUM_FID, "targets": ["tb.1.luna", "tb.1.fisher"], "day": 3, "reason": "批封确认测试" }),
        ),
        (
            "create_loop_ban",
            json!({ "fid": FORUM_FID, "target": "tb.1.leaf", "day": 10, "reason": "循封确认测试" }),
        ),
    ];

    for (idx, (tool, args)) in cases.iter().enumerate() {
        h.llm.enqueue_many([
            MockLlmReply::ToolCall {
                id: format!("call_fc_{idx}"),
                name: (*tool).to_string(),
                raw_arguments: args.to_string(),
            },
            MockLlmReply::Text("请先确认操作卡。".to_string()),
        ]);
        let reply = h.chat(Some(&format!("s-fc-{idx}")), "执行写操作").await;
        assert_eq!(reply.status, StatusCode::OK, "tool={tool}: {}", reply.raw);
        let cards = reply.data()["confirm_cards"].as_array().unwrap();
        assert_eq!(cards.len(), 1, "tool={tool} must emit confirm card: {}", reply.raw);
        assert_eq!(cards[0]["action_name"], *tool);
        assert_eq!(cards[0]["status"], "pending");
    }

    assert_eq!(h.gateway.write_count(), 0, "no writes allowed before confirmation");
}

#[tokio::test]
async fn confirm_approve_executes_exact_write_and_records_audit() {
    let h = AssistantHarness::start("confirm-approve").await;

    // 删楼确认并执行
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_del_exec".to_string(),
            name: "delete_post".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID, "tid": TEST_TID, "pid": TEST_PID }).to_string(),
        },
        MockLlmReply::Text("请确认删楼。".to_string()),
    ]);
    let reply = h.chat(Some("s-approve"), "删除回复").await;
    let del_token = first_confirm_token(reply.data());
    assert_eq!(h.gateway.write_count(), 0);

    let approved = h.confirm(&del_token, json!({ "approved": true })).await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.raw);
    assert_eq!(approved.data()["approved"], true);
    assert_eq!(approved.data()["executed"], true);
    assert_eq!(approved.data()["card"]["status"], "confirmed");
    let dels = h.gateway.del_posts.lock().unwrap().clone();
    assert_eq!(dels.len(), 1);
    assert_eq!(dels[0].fid, FORUM_FID);
    assert_eq!(dels[0].tid, TEST_TID);
    assert_eq!(dels[0].pid, TEST_PID);

    // 封禁确认并执行
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_ban_exec".to_string(),
            name: "block_user".to_string(),
            raw_arguments: json!({
                "fids": [FORUM_FID],
                "target": "tb.1.luna",
                "day": 10,
                "reason": "确认执行封禁"
            })
            .to_string(),
        },
        MockLlmReply::Text("请确认封禁。".to_string()),
    ]);
    let ban_reply = h.chat(Some("s-approve"), "封禁 luna").await;
    let ban_token = first_confirm_token(ban_reply.data());
    let ban_ok = h.confirm(&ban_token, json!({ "approve": true })).await;
    assert_eq!(ban_ok.status, StatusCode::OK, "{}", ban_ok.raw);
    assert_eq!(ban_ok.data()["executed"], true);
    let blocks = h.gateway.blocks.lock().unwrap().clone();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fid, FORUM_FID);
    assert_eq!(blocks[0].portrait, "tb.1.luna");
    assert_eq!(blocks[0].day, 10);

    // 验证审计日志落库
    let audit = h.get("/api/audit-logs?limit=50").await;
    assert_eq!(audit.status, StatusCode::OK);
    let logs = audit.data().as_array().unwrap();
    assert!(
        logs.iter().any(|l| l["target"] == del_token && l["ok"] == true),
        "missing audit entry for delete_post confirm {del_token}: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l["target"] == ban_token && l["ok"] == true),
        "missing audit entry for block_user confirm {ban_token}: {logs:?}"
    );
}

#[tokio::test]
async fn confirm_cancel_and_conflicting_flags_issue_zero_writes() {
    let h = AssistantHarness::start("confirm-cancel").await;

    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_cancel".to_string(),
            name: "block_user".to_string(),
            raw_arguments: json!({
                "fids": [FORUM_FID],
                "target": "tb.1.luna",
                "day": 3,
                "reason": "待取消"
            })
            .to_string(),
        },
        MockLlmReply::Text("等待确认。".to_string()),
    ]);
    let reply = h.chat(Some("s-cancel"), "封禁 luna").await;
    let token = first_confirm_token(reply.data());

    // 冲突参数 approved=true & approve=false 必须返回 400 且不消费/不执行
    let conflict = h
        .confirm(&token, json!({ "approved": true, "approve": false }))
        .await;
    assert_eq!(conflict.status, StatusCode::BAD_REQUEST, "{}", conflict.raw);
    assert_eq!(h.gateway.write_count(), 0);

    // 正常取消
    let cancel = h.confirm(&token, json!({ "approved": false })).await;
    assert_eq!(cancel.status, StatusCode::OK, "{}", cancel.raw);
    assert_eq!(cancel.data()["approved"], false);
    assert_eq!(cancel.data()["executed"], false);
    assert_eq!(cancel.data()["card"]["status"], "cancelled");
    assert_eq!(h.gateway.write_count(), 0);

    let audit = h.get("/api/audit-logs?limit=20").await;
    assert!(
        audit.data()
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["action"] == "assistant_confirm_reject" && l["target"] == token)
    );
}

#[tokio::test]
async fn confirm_replay_and_forged_tokens_are_rejected() {
    let h = AssistantHarness::start("confirm-replay").await;

    // 卡片 A：先批准，再重放
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_rep_a".to_string(),
            name: "delete_post".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID, "tid": TEST_TID, "pid": TEST_PID }).to_string(),
        },
        MockLlmReply::Text("确认卡 A".to_string()),
    ]);
    let tok_a = first_confirm_token(h.chat(Some("s-rep"), "删楼 A").await.data());
    assert_eq!(
        h.confirm(&tok_a, json!({ "approved": true })).await.status,
        StatusCode::OK
    );
    assert_eq!(h.gateway.del_posts.lock().unwrap().len(), 1);

    let replay_a = h.confirm(&tok_a, json!({ "approved": true })).await;
    assert!(
        replay_a.status == StatusCode::BAD_REQUEST || replay_a.status == StatusCode::CONFLICT,
        "replaying approved token must fail, got {} {}",
        replay_a.status,
        replay_a.raw
    );
    assert_eq!(h.gateway.del_posts.lock().unwrap().len(), 1, "must not double-execute");

    // 卡片 B：先取消，再重放批准
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_rep_b".to_string(),
            name: "delete_thread".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID, "tid": TEST_TID }).to_string(),
        },
        MockLlmReply::Text("确认卡 B".to_string()),
    ]);
    let tok_b = first_confirm_token(h.chat(Some("s-rep"), "删帖 B").await.data());
    assert_eq!(
        h.confirm(&tok_b, json!({ "approved": false })).await.status,
        StatusCode::OK
    );
    let replay_b = h.confirm(&tok_b, json!({ "approved": true })).await;
    assert!(
        replay_b.status == StatusCode::BAD_REQUEST || replay_b.status == StatusCode::CONFLICT,
        "replaying cancelled token must fail, got {} {}",
        replay_b.status,
        replay_b.raw
    );
    assert_eq!(h.gateway.del_threads.lock().unwrap().len(), 0);

    // 伪造/不存在的 token
    let forged = h
        .confirm("forged-token-does-not-exist", json!({ "approved": true }))
        .await;
    assert!(
        forged.status == StatusCode::BAD_REQUEST || forged.status == StatusCode::NOT_FOUND,
        "forged token must fail, got {} {}",
        forged.status,
        forged.raw
    );
    assert_eq!(h.gateway.write_count(), 1);
}

#[tokio::test]
async fn batch_confirm_excluded_targets_skips_excluded_and_all_excluded_does_zero_writes() {
    let h = AssistantHarness::start("batch-exclude").await;

    // 批量循封 3 人，确认时剔除 tb.1.fisher
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_blb_1".to_string(),
            name: "create_batch_loop_ban".to_string(),
            raw_arguments: json!({
                "fid": FORUM_FID,
                "targets": ["tb.1.luna", "tb.1.fisher", "tb.1.leaf"],
                "day": 10,
                "also_block_now": true,
                "reason": "批量剔除测试"
            })
            .to_string(),
        },
        MockLlmReply::Text("请勾选确认批量循封对象。".to_string()),
    ]);
    let reply = h.chat(Some("s-excl"), "批量循封三人").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.raw);
    let tok = first_confirm_token(reply.data());
    assert_eq!(h.gateway.write_count(), 0);

    let ok = h
        .confirm(
            &tok,
            json!({ "approved": true, "excluded_targets": ["tb.1.fisher"] }),
        )
        .await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.raw);
    let blocked = h.gateway.blocked_portraits();
    assert!(blocked.contains(&"tb.1.luna".to_string()), "blocked={blocked:?}");
    assert!(blocked.contains(&"tb.1.leaf".to_string()), "blocked={blocked:?}");
    assert!(
        !blocked.contains(&"tb.1.fisher".to_string()),
        "excluded user must not be blocked: {blocked:?}"
    );
    let tasks = h.state.store.list_loop_bans(None).await.unwrap();
    let task_portraits: Vec<String> = tasks.iter().map(|t| t.portrait.clone()).collect();
    assert!(task_portraits.contains(&"tb.1.luna".to_string()));
    assert!(task_portraits.contains(&"tb.1.leaf".to_string()));
    assert!(!task_portraits.contains(&"tb.1.fisher".to_string()));

    // 全部剔除 -> 0 新增写请求、0 新增循封任务
    h.gateway.clear_writes();
    let prev_tasks = tasks.len();
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_blb_2".to_string(),
            name: "create_batch_loop_ban".to_string(),
            raw_arguments: json!({
                "fid": FORUM_FID,
                "targets": ["tb.1.dusk"],
                "day": 10,
                "also_block_now": true,
                "reason": "全剔除测试"
            })
            .to_string(),
        },
        MockLlmReply::Text("确认单已就绪。".to_string()),
    ]);
    let tok_all = first_confirm_token(h.chat(Some("s-excl"), "循封 dusk").await.data());
    let all_excl = h
        .confirm(
            &tok_all,
            json!({ "approved": true, "excluded_targets": ["tb.1.dusk"] }),
        )
        .await;
    assert_eq!(all_excl.status, StatusCode::OK, "{}", all_excl.raw);
    assert_eq!(h.gateway.write_count(), 0);
    assert_eq!(h.state.store.list_loop_bans(None).await.unwrap().len(), prev_tasks);
}

#[tokio::test]
async fn confirm_card_expiry_rejects_stale_token() {
    let h = AssistantHarness::start("confirm-expiry").await;

    let stale = h.state.confirm_store.create_card_at(
        "delete_post",
        AssistantPermissionDomain::ModerationWrite,
        "过期测试",
        "已超过 TTL 的确认卡",
        json!({ "fid": FORUM_FID, "tid": TEST_TID, "pid": TEST_PID }),
        Utc::now() - ChronoDuration::minutes(10),
    );
    assert!(ConfirmStore::new().get(&stale.token).is_none());

    let res = h.confirm(&stale.token, json!({ "approved": true })).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.raw);
    assert!(
        res.raw.contains("过期"),
        "expected expiry message, got: {}",
        res.raw
    );
    assert_eq!(h.gateway.write_count(), 0);
    assert_eq!(
        h.state.confirm_store.get(&stale.token).unwrap().status,
        "expired"
    );
}

#[tokio::test]
async fn session_isolation_checks_cross_account_access() {
    let h = AssistantHarness::start("session-iso").await;

    // 账号 A (acc-keeper) 产生会话与消息
    h.llm.enqueue(MockLlmReply::Text("账号 A 的私密回复 SECRET_SESSION_A".to_string()));
    let a_reply = h.chat(Some("sess-acc-a"), "账号 A 私密问题").await;
    assert_eq!(a_reply.status, StatusCode::OK);

    // 确认账号 A 可读取自身消息
    let a_msgs = h.get("/api/assistant/sessions/sess-acc-a/messages").await;
    assert_eq!(a_msgs.status, StatusCode::OK);
    assert_eq!(a_msgs.data().as_array().unwrap().len(), 2);

    // 新增并切换默认账号为账号 B
    let now = Utc::now();
    let acc_b = Account {
        id: "acc-b".to_string(),
        label: "测试号 B".to_string(),
        role: AccountRole::Reader,
        user_id: 2099,
        tieba_uid: 1234567999,
        user_name: "user_b".to_string(),
        nick_name: "测试乙".to_string(),
        portrait: "tb.1.user_b".to_string(),
        avatar_url: String::new(),
        is_svip: false,
        max_block_days: 1,
        is_default: true,
        has_stoken: true,
        health: AccountHealth::Active,
        created_at: now,
        updated_at: now,
    };
    let mut acc_a = h
        .state
        .store
        .list_accounts()
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.id == "acc-keeper")
        .unwrap();
    acc_a.is_default = false;
    h.state
        .store
        .upsert_account(&acc_a, SENTINEL_BDUSS, Some(SENTINEL_STOKEN))
        .await
        .unwrap();
    h.state
        .store
        .upsert_account(&acc_b, "acc-b-bduss", Some("acc-b-stoken"))
        .await
        .unwrap();

    // 读消息列表接口已隔离：账号 B 看不到账号 A 的消息
    let b_msgs = h.get("/api/assistant/sessions/sess-acc-a/messages").await;
    assert_eq!(b_msgs.status, StatusCode::OK);
    assert!(
        b_msgs.data().as_array().unwrap().is_empty(),
        "list_session_messages leaked account A messages to account B: {}",
        b_msgs.raw
    );

    // 关键安全回归断言：账号 B 携带账号 A 的 session_id 调用 /api/assistant/chat 与 /chat/stream
    // 不得把账号 A 的历史对话注入发送给 LLM！
    h.llm.clear_recorded();
    h.llm.enqueue(MockLlmReply::Text("账号 B 回复".to_string()));
    let b_chat = h.chat(Some("sess-acc-a"), "账号 B 发起对话").await;
    let chat_outbound = h
        .llm
        .recorded()
        .into_iter()
        .map(|r| r.raw_body)
        .collect::<Vec<_>>()
        .join("\n");

    h.llm.clear_recorded();
    h.llm.enqueue(MockLlmReply::Text("账号 B 流式回复".to_string()));
    let (b_stream_status, _) = h
        .chat_stream_raw(Some("sess-acc-a"), "账号 B 发起流式对话")
        .await;
    let stream_outbound = h
        .llm
        .recorded()
        .into_iter()
        .map(|r| r.raw_body)
        .collect::<Vec<_>>()
        .join("\n");

    let chat_leaked = chat_outbound.contains("SECRET_SESSION_A");
    let stream_leaked = stream_outbound.contains("SECRET_SESSION_A");
    assert!(
        !chat_leaked && !stream_leaked,
        "CROSS-ACCOUNT SESSION ISOLATION BUG: /api/assistant/chat (status={}, leaked={}) and /api/assistant/chat/stream (status={}, leaked={}) accepted account A's session_id under account B and leaked account A's history to LLM",
        b_chat.status,
        chat_leaked,
        b_stream_status,
        stream_leaked
    );
}

// ============================================================================
// 3. 多轮工具循环、SSE 流式输出与批采集 -> 确认 -> 执行
// ============================================================================

#[tokio::test]
async fn multi_turn_tool_loop_and_sse_streaming_persists_history() {
    let h = AssistantHarness::start("sse-loop").await;

    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_sse_1".to_string(),
            name: "get_forum_threads".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID, "page": 1 }).to_string(),
        },
        MockLlmReply::Sse {
            data_lines: vec![
                json!({
                    "id": "chatcmpl-2",
                    "object": "chat.completion.chunk",
                    "choices": [{
                        "index": 0,
                        "delta": { "role": "assistant", "content": "已查询" },
                        "finish_reason": Value::Null
                    }]
                })
                .to_string(),
                json!({
                    "id": "chatcmpl-2",
                    "object": "chat.completion.chunk",
                    "choices": [{
                        "index": 0,
                        "delta": { "content": "城市漫游吧最新主题帖。" },
                        "finish_reason": Value::Null
                    }]
                })
                .to_string(),
                json!({
                    "id": "chatcmpl-2",
                    "object": "chat.completion.chunk",
                    "choices": [{
                        "index": 0,
                        "delta": {},
                        "finish_reason": "stop"
                    }]
                })
                .to_string(),
            ],
            append_done: true,
        },
    ]);

    let (status, raw_sse) = h
        .chat_stream_raw(Some("sess-sse-1"), "查看城市漫游吧最新主题帖")
        .await;
    assert_eq!(status, StatusCode::OK, "raw_sse={raw_sse}");
    assert!(h.gateway.read_threads_calls.load(Ordering::SeqCst) >= 1);

    let events = parse_sse_events(&raw_sse);
    let types: Vec<String> = events
        .iter()
        .filter_map(|(ev, val)| {
            val.get("type")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .or_else(|| ev.clone())
        })
        .collect();
    assert!(
        types.iter().any(|t| t == "tool_start"),
        "missing tool_start SSE event: {types:?}\n{raw_sse}"
    );
    assert!(
        types.iter().any(|t| t == "tool_done"),
        "missing tool_done SSE event: {types:?}\n{raw_sse}"
    );
    assert!(
        types.iter().any(|t| t == "content_delta"),
        "missing content_delta SSE event: {types:?}\n{raw_sse}"
    );
    assert!(
        types.iter().any(|t| t == "done"),
        "missing done SSE event: {types:?}\n{raw_sse}"
    );
    assert!(raw_sse.contains("已查询") && raw_sse.contains("城市漫游吧最新主题帖。"));

    // 第二轮传给 Mock LLM 的消息体中必须包含工具回传的帖子内容
    let reqs = h.llm.recorded();
    assert_eq!(reqs.len(), 2, "expected 2 LLM rounds");
    assert!(
        reqs[1].raw_body.contains("\"role\":\"tool\"")
            || reqs[1].raw_body.contains("\"role\": \"tool\""),
        "round 2 missing tool role message: {}",
        reqs[1].raw_body
    );
    // 注意：当前 fixture 的 data:image/svg+xml 占位图较大，会导致工具输出在 3001 处被截断，但首帖 3003 与吧名已完整回传
    assert!(
        reqs[1].raw_body.contains("3003") && reqs[1].raw_body.contains("城市漫游"),
        "expected fixture thread 3003 in round 2 tool message: {}",
        reqs[1].raw_body
    );

    // 验证会话列表与历史消息持久化
    let sessions = h.get("/api/assistant/sessions").await;
    assert_eq!(sessions.status, StatusCode::OK);
    assert!(
        sessions
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["session_id"] == "sess-sse-1")
    );
    let msgs = h.get("/api/assistant/sessions/sess-sse-1/messages").await;
    assert_eq!(msgs.status, StatusCode::OK);
    let arr = msgs.data().as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["role"], "user");
    assert_eq!(arr[1]["role"], "assistant");
    assert!(arr[1]["content"].as_str().unwrap().contains("城市漫游吧最新主题帖。"));
}

#[tokio::test]
async fn batch_target_harvest_to_confirm_card_to_execute_flow() {
    let h = AssistantHarness::start("batch-flow").await;

    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_harvest".to_string(),
            name: "harvest_forum_candidates".to_string(),
            raw_arguments: json!({
                "fid": FORUM_FID,
                "pages": 1,
                "max_threads": 3
            })
            .to_string(),
        },
        MockLlmReply::ToolCall {
            id: "call_batch_ban".to_string(),
            name: "create_batch_ban".to_string(),
            raw_arguments: json!({
                "fid": FORUM_FID,
                "targets": ["tb.1.luna", "tb.1.fisher"],
                "day": 3,
                "reason": "批采集后治理"
            })
            .to_string(),
        },
        MockLlmReply::Text("已采集候选用户并生成批量封禁确认卡。".to_string()),
    ]);

    let reply = h.chat(Some("s-batch-flow"), "采集并批量封禁可疑用户").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.raw);
    assert_eq!(h.gateway.write_count(), 0);
    let reqs = h.llm.recorded();
    assert_eq!(reqs.len(), 3);
    assert!(
        reqs[1].raw_body.contains("tb.1."),
        "round 2 should receive harvested portraits: {}",
        reqs[1].raw_body
    );

    let tok = first_confirm_token(reply.data());
    let confirm = h.confirm(&tok, json!({ "approved": true })).await;
    assert_eq!(confirm.status, StatusCode::OK, "{}", confirm.raw);
    assert_eq!(confirm.data()["executed"], true);

    // 批量封禁在后台 spawn 任务执行，轮询等待完成（最多 5 秒）
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let blocked = h.gateway.blocked_portraits();
        if blocked.contains(&"tb.1.luna".to_string())
            && blocked.contains(&"tb.1.fisher".to_string())
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "batch ban job did not execute expected blocks in time; got={blocked:?}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

// ============================================================================
// 4. LLM 异常、畸形输出与缺失 API Key 容错
// ============================================================================

#[tokio::test]
async fn llm_resilience_http_500_empty_response_and_missing_provider() {
    let h = AssistantHarness::start("llm-err").await;

    // (a) HTTP 500：由于引擎内有重试机制，连续注入 3 个 500
    for _ in 0..3 {
        h.llm.enqueue(MockLlmReply::Raw {
            status: 500,
            content_type: "application/json",
            body: r#"{"error":{"message":"mock upstream boom"}}"#.to_string(),
        });
    }
    let err_reply = h.chat(Some("s-err-500"), "触发 500").await;
    assert!(
        err_reply.status.is_server_error() || err_reply.status.is_client_error(),
        "expected error status on HTTP 500 from LLM, got {} {}",
        err_reply.status,
        err_reply.raw
    );
    assert_eq!(h.gateway.write_count(), 0);

    // SSE 模式下遇到 500 也必须正常发出 error 事件并闭合流，不可挂起
    for _ in 0..3 {
        h.llm.enqueue(MockLlmReply::Raw {
            status: 500,
            content_type: "application/json",
            body: r#"{"error":{"message":"mock stream boom"}}"#.to_string(),
        });
    }
    let (sse_status, sse_body) = h.chat_stream_raw(Some("s-err-500-sse"), "流式 500").await;
    assert_eq!(sse_status, StatusCode::OK);
    let sse_events = parse_sse_events(&sse_body);
    assert!(
        sse_events.iter().any(|(ev, v)| {
            ev.as_deref() == Some("error") || v.get("type").and_then(Value::as_str) == Some("error")
        }),
        "expected SSE error event: {sse_body}"
    );

    // (b) 空响应体（空 content 且无 tool_calls）
    h.llm.enqueue(MockLlmReply::Text(String::new()));
    let empty_reply = h.chat(Some("s-err-empty"), "空响应测试").await;
    assert_eq!(empty_reply.status, StatusCode::OK, "{}", empty_reply.raw);
    assert_eq!(h.gateway.write_count(), 0);

    // (c) 未配置模型提供方 / 缺失 API Key
    let mut cfg = h.get_config().await;
    cfg.routing.assistant_provider_id = None;
    h.put_config(&cfg).await;
    h.state
        .store
        .delete_model_provider("mock-openai")
        .await
        .unwrap();
    let no_key_reply = h.chat(Some("s-no-key"), "没有配置模型").await;
    assert_eq!(no_key_reply.status, StatusCode::BAD_REQUEST, "{}", no_key_reply.raw);
    let (no_key_sse_status, _) = h.chat_stream_raw(Some("s-no-key"), "流式无模型").await;
    assert_eq!(no_key_sse_status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn llm_resilience_malformed_tool_args_and_unknown_tool() {
    let h = AssistantHarness::start("llm-malformed").await;

    // (a) 畸形非 JSON tool_calls.arguments
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_bad_json".to_string(),
            name: "delete_post".to_string(),
            raw_arguments: "{not valid json!!!".to_string(),
        },
        MockLlmReply::Text("参数解析异常后已安全终止。".to_string()),
    ]);
    let bad_reply = h.chat(Some("s-bad-json"), "畸形参数").await;
    // 允许返回 200（优雅降级并把错误反馈给模型）或 4xx/5xx（显式报错终止），但绝不可 panic、挂起或产生写操作
    assert!(
        bad_reply.status == StatusCode::OK
            || bad_reply.status.is_client_error()
            || bad_reply.status.is_server_error(),
        "unexpected status: {} {}",
        bad_reply.status,
        bad_reply.raw
    );
    assert_eq!(h.gateway.write_count(), 0);
    // 清空上一场景可能残留的队列项
    while h.llm.queue_len() > 0 {
        h.llm.queue.lock().unwrap().pop_front();
    }

    // (b) 未知工具名
    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_unknown".to_string(),
            name: "nonexistent_nuclear_tool".to_string(),
            raw_arguments: json!({ "target": "everything" }).to_string(),
        },
        MockLlmReply::Text("未找到该工具，未执行任何操作。".to_string()),
    ]);
    let unk_reply = h.chat(Some("s-unknown-tool"), "调用不存在的工具").await;
    assert_eq!(unk_reply.status, StatusCode::OK, "{}", unk_reply.raw);
    assert_eq!(h.gateway.write_count(), 0);
    assert!(
        unk_reply.data()["tool_steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["tool_name"] == "nonexistent_nuclear_tool" && s["ok"] == false)
    );
}

// ============================================================================
// 5. 出站 LLM 敏感凭据零泄露断言
// ============================================================================

#[tokio::test]
async fn outbound_llm_redacts_all_sensitive_credentials() {
    let h = AssistantHarness::start("redaction").await;
    // 开启后台记忆提取，确保所有衍生 LLM 出站请求也接受检查
    let mut cfg = h.get_config().await;
    cfg.memory_enabled = true;
    h.put_config(&cfg).await;

    h.llm.enqueue_many([
        MockLlmReply::ToolCall {
            id: "call_sec_read".to_string(),
            name: "get_forum_threads".to_string(),
            raw_arguments: json!({ "fid": FORUM_FID }).to_string(),
        },
        MockLlmReply::ToolCall {
            id: "call_sec_user".to_string(),
            name: "get_user_profile".to_string(),
            raw_arguments: json!({ "target": "tb.1.luna" }).to_string(),
        },
        MockLlmReply::ToolCall {
            id: "call_sec_mod".to_string(),
            name: "block_user".to_string(),
            raw_arguments: json!({
                "fids": [FORUM_FID],
                "target": "tb.1.luna",
                "day": 3,
                "reason": "敏感凭据脱敏验证"
            })
            .to_string(),
        },
        MockLlmReply::Text("已完成检查并生成待确认卡片。".to_string()),
    ]);

    // 正常界面上下文，验证账号凭据、本地 Token 与工具回传均不会泄露到任何出站 LLM 请求
    let reply = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "s-redact",
                "message": "查看城市漫游吧和 luna 资料并准备封禁提案",
                "context": {
                    "page": "forum",
                    "fid": FORUM_FID
                },
                "images": []
            }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.raw);
    assert!(h.gateway.saw_sentinel_bduss.load(Ordering::SeqCst), "gateway must prove real sentinel BDUSS was loaded");
    assert_eq!(h.gateway.write_count(), 0);

    // 稍等后台记忆提取任务完成发出请求
    tokio::time::sleep(Duration::from_millis(200)).await;

    let reqs = h.llm.recorded();
    assert!(reqs.len() >= 4, "expected at least 4 LLM requests, got {}", reqs.len());
    for (idx, req) in reqs.iter().enumerate() {
        let headers_str = req
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_no_secrets(&headers_str, &format!("request #{idx} headers ({} {})", req.method, req.path));
        assert_no_secrets(&req.raw_body, &format!("request #{idx} body ({} {})", req.method, req.path));
    }
}

#[tokio::test]
async fn ui_context_redacts_sensitive_fields_before_llm() {
    let h = AssistantHarness::start("redact-ui-ctx").await;
    h.llm.enqueue(MockLlmReply::Text("已完成检查。".to_string()));

    // 在 context 中塞入敏感字段，验证服务端在拼装提示词前会剥离/脱敏
    let reply = h
        .post(
            "/api/assistant/chat",
            json!({
                "session_id": "s-redact-ui",
                "message": "检查当前页面",
                "context": {
                    "page": "forum",
                    "fid": FORUM_FID,
                    "bduss": SENTINEL_BDUSS,
                    "stoken": SENTINEL_STOKEN,
                    "local_token": SENTINEL_LOCAL_TOKEN,
                    "cookie": format!("BDUSS={SENTINEL_BDUSS}; STOKEN={SENTINEL_STOKEN}")
                },
                "images": []
            }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.raw);

    let reqs = h.llm.recorded();
    assert!(!reqs.is_empty());
    for (idx, req) in reqs.iter().enumerate() {
        assert_no_secrets(&req.raw_body, &format!("ui_context request #{idx} body"));
    }
}

// ============================================================================
// 6. 未鉴权请求拒绝
// ============================================================================

#[tokio::test]
async fn assistant_endpoints_reject_unauthenticated_requests() {
    let h = AssistantHarness::start("auth").await;

    let endpoints = [
        (Method::GET, "/api/assistant/config", None),
        (Method::PUT, "/api/assistant/config", Some(json!({}))),
        (Method::GET, "/api/assistant/sessions", None),
        (Method::GET, "/api/assistant/sessions/s1/messages", None),
        (
            Method::POST,
            "/api/assistant/chat",
            Some(json!({ "message": "hi" })),
        ),
        (
            Method::POST,
            "/api/assistant/chat/stream",
            Some(json!({ "message": "hi" })),
        ),
        (
            Method::POST,
            "/api/assistant/confirm/tok-1",
            Some(json!({ "approved": true })),
        ),
        (Method::GET, "/api/models/providers", None),
        (Method::GET, "/api/audit-logs", None),
    ];

    for (method, path, body) in endpoints {
        let missing = h.req(method.clone(), path, body.clone(), None).await;
        assert_eq!(
            missing.status,
            StatusCode::UNAUTHORIZED,
            "missing token must return 401 for {method} {path}, got {}",
            missing.status
        );
        let wrong = h
            .req(method.clone(), path, body, Some("wrong-bearer-token"))
            .await;
        assert_eq!(
            wrong.status,
            StatusCode::UNAUTHORIZED,
            "wrong token must return 401 for {method} {path}, got {}",
            wrong.status
        );
    }

    assert!(h.llm.recorded().is_empty(), "unauthenticated requests must never call LLM");
    assert_eq!(h.gateway.write_count(), 0);
}
