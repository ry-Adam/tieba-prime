//! 全量 AI 功能端到端集成与隐私安全验收测试
//!
//! 覆盖范围（零外部网络请求，全部使用本地 `TcpListener` Mock OpenAI Server + `RecordingTiebaGateway`）：
//! 1. 模型提供方 CRUD、密钥脱敏、目录与模型发现、连通性测试（200 / 401 / 500）
//! 2. 模型角色路由、主备自动故障转移（HTTP 500 / HTTP 429）、Token 用量统计 (`GET /api/system/cache-stats`)
//! 3. AI 助手会话生命周期（多会话列表、消息时序、重命名、空白标题校验、级联删除）
//! 4. 长期记忆 CRUD、敏感词拦截、侧写读写与 AI 重建侧写
//! 5. 自动记忆提取与跨会话注入（`memory_enabled = true` vs `false`）
//! 6. 107 工具目录结构不变量与关联表完整性校验
//! 7. 查成分 / 用户画像与帖子检索类工具（`get_user_profile` / `get_user_posts` / `analyze_user_history_quick` / `search_threads` / `get_thread_posts`）
//! 8. 私信类工具与高危外发强制确认（`list_private_message_contacts` / `get_private_message_history` / `send_private_message` / `analyze_user_history_deep`）
//! 9. 吧务处置多样化工具确认卡与执行（`delete_thread` / `unblock_user` / `set_thread_good` / `set_thread_top` / `process_review_item` / `recover_recycle_bin`）
//! 10. 规则 / 知识库 / 巡检工具权限矩阵（`RuleManagement` 的 `Disabled` / `Confirm` / `Direct` 三态 + `list_rules` / `teach_knowledge` / `replay_forum_rules`）
//! 11. 白名单与循环封禁任务全生命周期工具（`toggle_whitelist` / `pause_loop_ban` / `resume_loop_ban` / `delete_loop_ban`）
//! 12. 内置浏览器工具权限策略（`EmbeddedBrowser` 的 `Disabled` / `Confirm` / `Direct` + `read_only_lock`）
//! 13. AI 查成分分析全链路（分析口径 AI 起草 & CRUD、L1 快筛、L2 深析缓存命中与 `force_refresh`）
//! 14. AI「教 AI 一句」与知识词库包 / 规则命中验证（含 LLM 失败自动降级提取）
//! 15. 其余 AI 接口全覆盖（AI 拟稿回复、规则测试 `run_model`、就地透视 `inspect-item`、回放 `replay-forum`、规则模板、巡检状态/熔断复位）
//! 16. 跨功能出站 LLM 请求零凭据泄漏总验收（`BDUSS` / `STOKEN` / `local_token`）

use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tieba_prime::state::AppState;
use tieba_prime::{ServerConfig, build_router};
use tieba_prime_domain::*;
use tieba_prime_engine::assistant::{
    effective_policy_for_tool, requires_forced_confirm, tool_catalog, tool_label_zh,
};
use tieba_prime_tieba::{
    BawuMember, CachedTiebaGateway, FixtureTiebaClient, Page, QrLoginPoll, Result as TiebaRes,
    SelfInfo, TiebaGateway,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use uuid::Uuid;

const MASTER_KEY: &str = "0123456789abcdef0123456789abcdef";

const FORUM_FID: i64 = 1001;
const FORUM_FNAME: &str = "城市漫游";
const THREAD_TID_NORMAL: i64 = 3001;
const THREAD_TID_SPAM: i64 = 3002;
const LUNA_PORTRAIT: &str = "tb.1.luna";
const FISHER_PORTRAIT: &str = "tb.1.fisher";
const SENTINEL_BDUSS: &str = "SENTINEL_BDUSS_ALL_FEATURES_DO_NOT_LEAK_112233";
const SENTINEL_STOKEN: &str = "SENTINEL_STOKEN_ALL_FEATURES_DO_NOT_LEAK_445566";
const SENTINEL_LOCAL_TOKEN: &str = "SENTINEL_LOCAL_TOKEN_ALL_FEATURES_998877";
const SENTINEL_API_KEY: &str = "sk-sentinel-provider-secret-9999";

// ---------------------------------------------------------------------------
// 1. 本地 Mock OpenAI-compatible HTTP Server
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct RecordedLlmRequest {
    #[allow(dead_code)]
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    raw_body: String,
    json_body: Option<Value>,
}

impl RecordedLlmRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone)]
enum MockLlmReply {
    Text {
        content: String,
        prompt_tokens: u64,
        completion_tokens: u64,
    },
    ToolCall {
        id: String,
        name: String,
        raw_arguments: String,
    },
    HttpError {
        status: u16,
        body: String,
    },
}

impl MockLlmReply {
    fn text(content: impl Into<String>) -> Self {
        Self::Text {
            content: content.into(),
            prompt_tokens: 40,
            completion_tokens: 20,
        }
    }

    fn text_with_usage(content: impl Into<String>, prompt_tokens: u64, completion_tokens: u64) -> Self {
        Self::Text {
            content: content.into(),
            prompt_tokens,
            completion_tokens,
        }
    }

    fn tool_call(name: impl Into<String>, args: Value) -> Self {
        Self::ToolCall {
            id: format!("call_{}", Uuid::new_v4().simple()),
            name: name.into(),
            raw_arguments: args.to_string(),
        }
    }

    fn error(status: u16, msg: impl Into<String>) -> Self {
        Self::HttpError {
            status,
            body: json!({
                "error": {
                    "message": msg.into(),
                    "type": "mock_error",
                    "code": status
                }
            })
            .to_string(),
        }
    }
}

struct MockOpenAiServer {
    base_url: String,
    queue: Arc<Mutex<VecDeque<MockLlmReply>>>,
    default_reply: Arc<Mutex<Option<MockLlmReply>>>,
    models_reply: Arc<Mutex<(u16, String)>>,
    memory_extract_reply: Arc<Mutex<Option<String>>>,
    requests: Arc<Mutex<Vec<RecordedLlmRequest>>>,
    _task: JoinHandle<()>,
}

impl MockOpenAiServer {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let queue: Arc<Mutex<VecDeque<MockLlmReply>>> = Arc::new(Mutex::new(VecDeque::new()));
        let default_reply: Arc<Mutex<Option<MockLlmReply>>> = Arc::new(Mutex::new(None));
        let models_reply = Arc::new(Mutex::new((
            200u16,
            json!({
                "object": "list",
                "data": [
                    { "id": "mock-gpt-4o", "object": "model", "owned_by": "mock" },
                    { "id": "mock-gpt-4o-mini", "object": "model", "owned_by": "mock" }
                ]
            })
            .to_string(),
        )));
        let memory_extract_reply: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let requests: Arc<Mutex<Vec<RecordedLlmRequest>>> = Arc::new(Mutex::new(Vec::new()));

        let q = queue.clone();
        let def = default_reply.clone();
        let mr = models_reply.clone();
        let mem = memory_extract_reply.clone();
        let reqs = requests.clone();

        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let q = q.clone();
                let def = def.clone();
                let mr = mr.clone();
                let mem = mem.clone();
                let reqs = reqs.clone();
                tokio::spawn(async move {
                    let Some(parsed) = read_http_request(&mut stream).await else {
                        return;
                    };
                    reqs.lock().unwrap().push(parsed.clone());

                    if parsed.path.ends_with("/models") {
                        let (status, body) = mr.lock().unwrap().clone();
                        let _ = write_http_response(&mut stream, status, "application/json", &body).await;
                        return;
                    }

                    // 后台记忆提取请求按提示词特征精准路由，避免抢占主队列
                    let is_memory_extract = parsed
                        .json_body
                        .as_ref()
                        .and_then(|v| v.get("messages"))
                        .and_then(Value::as_array)
                        .map(|msgs| {
                            msgs.iter().any(|m| {
                                m.get("content")
                                    .and_then(Value::as_str)
                                    .map(|s| s.contains("值得长期记住的信息") && s.contains("JSON 数组"))
                                    .unwrap_or(false)
                            })
                        })
                        .unwrap_or(false);

                    if is_memory_extract {
                        let mem_json_opt = mem.lock().unwrap().clone();
                        if let Some(mem_json) = mem_json_opt {
                            let body = build_json_text_response(&mem_json, 25, 15);
                            let _ = write_http_response(&mut stream, 200, "application/json", &body).await;
                            return;
                        }
                    }

                    let is_stream = parsed
                        .json_body
                        .as_ref()
                        .and_then(|v| v.get("stream"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);

                    let reply = q
                        .lock()
                        .unwrap()
                        .pop_front()
                        .or_else(|| def.lock().unwrap().clone())
                        .unwrap_or_else(|| MockLlmReply::text("默认 Mock 回复"));

                    match reply {
                        MockLlmReply::HttpError { status, body } => {
                            let _ = write_http_response(&mut stream, status, "application/json", &body).await;
                        }
                        MockLlmReply::Text {
                            content,
                            prompt_tokens,
                            completion_tokens,
                        } => {
                            if is_stream {
                                let sse = build_sse_text_response(&content, prompt_tokens, completion_tokens);
                                let _ = write_http_response(&mut stream, 200, "text/event-stream", &sse).await;
                            } else {
                                let body = build_json_text_response(&content, prompt_tokens, completion_tokens);
                                let _ = write_http_response(&mut stream, 200, "application/json", &body).await;
                            }
                        }
                        MockLlmReply::ToolCall {
                            id,
                            name,
                            raw_arguments,
                        } => {
                            if is_stream {
                                let sse = build_sse_tool_call_response(&id, &name, &raw_arguments);
                                let _ = write_http_response(&mut stream, 200, "text/event-stream", &sse).await;
                            } else {
                                let body = build_json_tool_call_response(&id, &name, &raw_arguments);
                                let _ = write_http_response(&mut stream, 200, "application/json", &body).await;
                            }
                        }
                    }
                });
            }
        });

        Self {
            base_url: format!("http://{addr}/v1"),
            queue,
            default_reply,
            models_reply,
            memory_extract_reply,
            requests,
            _task: task,
        }
    }

    fn push(&self, reply: MockLlmReply) {
        self.queue.lock().unwrap().push_back(reply);
    }

    fn set_default(&self, reply: MockLlmReply) {
        *self.default_reply.lock().unwrap() = Some(reply);
    }

    fn set_memory_extract_reply(&self, json_array: impl Into<String>) {
        *self.memory_extract_reply.lock().unwrap() = Some(json_array.into());
    }

    fn set_models_reply(&self, status: u16, body: Value) {
        *self.models_reply.lock().unwrap() = (status, body.to_string());
    }

    fn requests(&self) -> Vec<RecordedLlmRequest> {
        self.requests.lock().unwrap().clone()
    }

    fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }

    fn chat_request_count(&self) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.path.contains("/chat/completions"))
            .count()
    }
}

async fn read_http_request(stream: &mut TcpStream) -> Option<RecordedLlmRequest> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut tmp))
            .await
            .ok()?
            .ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = header_text.split("\r\n");
    let req_line = lines.next()?;
    let mut req_parts = req_line.split_whitespace();
    let method = req_parts.next()?.to_string();
    let path = req_parts.next()?.to_string();

    let mut headers = Vec::new();
    let mut content_len: Option<usize> = None;
    let mut is_chunked = false;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_string();
            let v = v.trim().to_string();
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.parse().ok();
            } else if k.eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            }
            headers.push((k, v));
        }
    }

    let mut body_bytes = buf[header_end..].to_vec();
    if is_chunked {
        while !body_bytes.windows(5).any(|w| w == b"0\r\n\r\n") {
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut tmp))
                .await
                .ok()?
                .ok()?;
            if n == 0 {
                break;
            }
            body_bytes.extend_from_slice(&tmp[..n]);
        }
        body_bytes = decode_chunked(&body_bytes);
    } else if let Some(len) = content_len {
        while body_bytes.len() < len {
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut tmp))
                .await
                .ok()?
                .ok()?;
            if n == 0 {
                break;
            }
            body_bytes.extend_from_slice(&tmp[..n]);
        }
        body_bytes.truncate(len);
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

fn decode_chunked(mut input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(pos) = input.windows(2).position(|w| w == b"\r\n") {
        let size_str = String::from_utf8_lossy(&input[..pos]);
        let size_hex = size_str.split(';').next().unwrap_or("").trim();
        let Ok(size) = usize::from_str_radix(size_hex, 16) else {
            break;
        };
        input = &input[pos + 2..];
        if size == 0 || input.len() < size {
            break;
        }
        out.extend_from_slice(&input[..size]);
        input = &input[size..];
        if input.starts_with(b"\r\n") {
            input = &input[2..];
        }
    }
    out
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Response",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await
}

fn build_json_text_response(content: &str, prompt_tokens: u64, completion_tokens: u64) -> String {
    json!({
        "id": format!("chatcmpl-{}", Uuid::new_v4().simple()),
        "object": "chat.completion",
        "created": Utc::now().timestamp(),
        "model": "mock-gpt-4o",
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": content },
            "finish_reason": "stop"
        }],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens + completion_tokens
        }
    })
    .to_string()
}

fn build_json_tool_call_response(id: &str, name: &str, raw_arguments: &str) -> String {
    json!({
        "id": format!("chatcmpl-{}", Uuid::new_v4().simple()),
        "object": "chat.completion",
        "created": Utc::now().timestamp(),
        "model": "mock-gpt-4o",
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
        }],
        "usage": { "prompt_tokens": 50, "completion_tokens": 25, "total_tokens": 75 }
    })
    .to_string()
}

fn build_sse_text_response(content: &str, prompt_tokens: u64, completion_tokens: u64) -> String {
    let chunk1 = json!({
        "id": "chatcmpl-sse",
        "object": "chat.completion.chunk",
        "model": "mock-gpt-4o",
        "choices": [{ "index": 0, "delta": { "role": "assistant", "content": content }, "finish_reason": Value::Null }]
    });
    let chunk2 = json!({
        "id": "chatcmpl-sse",
        "object": "chat.completion.chunk",
        "model": "mock-gpt-4o",
        "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens + completion_tokens
        }
    });
    format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n")
}

fn build_sse_tool_call_response(id: &str, name: &str, raw_arguments: &str) -> String {
    let chunk1 = json!({
        "id": "chatcmpl-sse-tool",
        "object": "chat.completion.chunk",
        "model": "mock-gpt-4o",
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
    let chunk2 = json!({
        "id": "chatcmpl-sse-tool",
        "object": "chat.completion.chunk",
        "model": "mock-gpt-4o",
        "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }]
    });
    format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n")
}

// ---------------------------------------------------------------------------
// 2. 记录型 TiebaGateway（包装 FixtureTiebaClient，记录全部写操作）
// ---------------------------------------------------------------------------

struct RecordingTiebaGateway {
    inner: FixtureTiebaClient,
    saw_bad_cred: AtomicBool,
    blocks: Mutex<Vec<(i64, String, u32)>>,
    unblocks: Mutex<Vec<(i64, String)>>,
    del_posts: Mutex<Vec<(i64, i64, i64)>>,
    del_threads: Mutex<Vec<(i64, i64)>>,
    good_ops: Mutex<Vec<(i64, i64, bool)>>,
    top_ops: Mutex<Vec<(i64, i64, bool)>>,
    pm_sends: Mutex<Vec<(i64, String)>>,
    recovers: Mutex<Vec<(i64, i64, Option<i64>)>>,
    other_writes: AtomicUsize,
}

impl RecordingTiebaGateway {
    fn new() -> Self {
        Self {
            inner: FixtureTiebaClient::new(),
            saw_bad_cred: AtomicBool::new(false),
            blocks: Mutex::new(Vec::new()),
            unblocks: Mutex::new(Vec::new()),
            del_posts: Mutex::new(Vec::new()),
            del_threads: Mutex::new(Vec::new()),
            good_ops: Mutex::new(Vec::new()),
            top_ops: Mutex::new(Vec::new()),
            pm_sends: Mutex::new(Vec::new()),
            recovers: Mutex::new(Vec::new()),
            other_writes: AtomicUsize::new(0),
        }
    }

    fn note_creds(&self, b: &str, s: Option<&str>) {
        if b.trim().is_empty() && s.is_none() {
            self.saw_bad_cred.store(true, Ordering::SeqCst);
        }
    }

    fn write_count(&self) -> usize {
        self.blocks.lock().unwrap().len()
            + self.unblocks.lock().unwrap().len()
            + self.del_posts.lock().unwrap().len()
            + self.del_threads.lock().unwrap().len()
            + self.good_ops.lock().unwrap().len()
            + self.top_ops.lock().unwrap().len()
            + self.pm_sends.lock().unwrap().len()
            + self.recovers.lock().unwrap().len()
            + self.other_writes.load(Ordering::SeqCst)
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
            self.inner.get_posts(t, p, l, "fixture-bduss").await
        }
        async fn get_private_contacts(
            &self,
            b: &str,
            s: Option<&str>,
            offset: u32,
        ) -> TiebaRes<PrivateMessageContactsResponse> {
            self.note_creds(b, s);
            self.inner.get_private_contacts("fixture-bduss", s, offset).await
        }
        async fn get_private_messages(
            &self,
            b: &str,
            s: Option<&str>,
            self_uid: i64,
            chat_uid: i64,
            cursor: i64,
        ) -> TiebaRes<PrivateMessageHistoryResponse> {
            self.note_creds(b, s);
            self.inner
                .get_private_messages("fixture-bduss", s, self_uid, chat_uid, cursor)
                .await
        }
        async fn send_private_message(
            &self,
            b: &str,
            s: Option<&str>,
            chat_uid: i64,
            content: &str,
        ) -> TiebaRes<SendPrivateMessageResponse> {
            self.note_creds(b, s);
            self.pm_sends.lock().unwrap().push((chat_uid, content.to_string()));
            self.inner
                .send_private_message("fixture-bduss", s, chat_uid, content)
                .await
        }
        async fn set_thread_good(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            fname: &str,
            tid: i64,
            cancel: bool,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.good_ops.lock().unwrap().push((fid, tid, cancel));
            self.inner
                .set_thread_good("fixture-bduss", s, fid, fname, tid, cancel)
                .await
        }
        async fn set_thread_top(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            fname: &str,
            tid: i64,
            cancel: bool,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.top_ops.lock().unwrap().push((fid, tid, cancel));
            self.inner
                .set_thread_top("fixture-bduss", s, fid, fname, tid, cancel)
                .await
        }
        async fn get_recycle_bin(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            p: u32,
        ) -> TiebaRes<Page<RecycleBinItem>> {
            self.note_creds(b, s);
            self.inner.get_recycle_bin("fixture-bduss", s, fid, p).await
        }
        async fn search_threads(
            &self,
            query: &str,
            fid: Option<i64>,
            fname: Option<&str>,
            sort: ThreadSearchSort,
            p: u32,
            only_thread: bool,
            b: &str,
        ) -> TiebaRes<Page<ThreadSearchResultItem>> {
            self.note_creds(b, None);
            self.inner
                .search_threads(query, fid, fname, sort, p, only_thread, "fixture-bduss")
                .await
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
            self.blocks.lock().unwrap().push((fid, portrait.to_string(), day));
            self.inner
                .block("fixture-bduss", fid, fname, portrait, day, reason, m)
                .await
        }
        async fn unblock(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            user_id: i64,
            portrait: &str,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.unblocks.lock().unwrap().push((fid, portrait.to_string()));
            self.inner
                .unblock("fixture-bduss", s, fid, user_id, portrait)
                .await
        }
        async fn del_thread(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            tid: i64,
        ) -> TiebaRes<()> {
            self.note_creds(b, s);
            self.del_threads.lock().unwrap().push((fid, tid));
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
            self.del_posts.lock().unwrap().push((fid, tid, pid));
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
            self.recovers.lock().unwrap().push((fid, tid, None));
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
            self.recovers.lock().unwrap().push((fid, tid, Some(pid)));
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

// ---------------------------------------------------------------------------
// 3. 测试 Harness
// ---------------------------------------------------------------------------

struct Reply {
    status: StatusCode,
    body: Value,
    raw: String,
}

impl Reply {
    fn data(&self) -> &Value {
        assert_eq!(
            self.body["ok"], true,
            "expected ok=true, status={}, body={}",
            self.status, self.raw
        );
        &self.body["data"]
    }
}

struct AllFeaturesHarness {
    _db_dir: std::path::PathBuf,
    base: String,
    client: Client,
    state: AppState,
    gateway: Arc<RecordingTiebaGateway>,
    llm: MockOpenAiServer,
    _server_task: JoinHandle<()>,
}

impl AllFeaturesHarness {
    async fn start(tag: &str, memory_enabled: bool) -> Self {
        let llm = MockOpenAiServer::start().await;
        let dir = std::env::temp_dir().join(format!(
            "tieba-prime-ai-all-{tag}-{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.sqlite");
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

        let cfg = ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            database_url: db_url,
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

        // 注入含哨兵密钥的演示账号（用于出站 LLM 零凭据泄漏验证）
        let now = Utc::now();
        let acc = Account {
            id: "acc-sentinel".to_string(),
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

        let provider = ModelProvider {
            id: "mock-primary".to_string(),
            name: "Local Mock Primary".to_string(),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: llm.base_url.clone(),
            model_name: "mock-gpt-4o".to_string(),
            has_api_key: true,
            extra_headers: Vec::new(),
            supports_vision: false,
            supports_tools: true,
            thinking_effort: Default::default(),
            max_tokens: 1024,
            temperature: 0.2,
            timeout_secs: 30,
            enabled: true,
            updated_at: now,
        };
        state
            .store
            .upsert_model_provider(&provider, Some(SENTINEL_API_KEY))
            .await
            .unwrap();

        let mut assistant_cfg = state.store.get_assistant_config().await.unwrap();
        assistant_cfg.routing.assistant_provider_id = Some("mock-primary".to_string());
        assistant_cfg.routing.fast_filter_provider_id = Some("mock-primary".to_string());
        assistant_cfg.routing.deep_review_provider_id = Some("mock-primary".to_string());
        assistant_cfg.routing.daily_token_budget = Some(500_000);
        assistant_cfg.memory_enabled = memory_enabled;
        assistant_cfg.cross_chat_recall_enabled = memory_enabled;
        state
            .store
            .save_assistant_config(&assistant_cfg)
            .await
            .unwrap();
        state.set_assistant_permissions(assistant_cfg.permissions.clone());

        let app = build_router(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let h = Self {
            _db_dir: dir,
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
        let bind = h.post("/api/forums", json!({ "fname": FORUM_FNAME })).await;
        assert_eq!(bind.status, StatusCode::OK, "bind forum failed: {}", bind.raw);
        h
    }

    async fn req(&self, method: Method, path: &str, body: Option<Value>) -> Reply {
        let mut req = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(SENTINEL_LOCAL_TOKEN);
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
        self.req(Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> Reply {
        self.req(Method::POST, path, Some(body)).await
    }

    async fn put(&self, path: &str, body: Value) -> Reply {
        self.req(Method::PUT, path, Some(body)).await
    }

    async fn patch(&self, path: &str, body: Value) -> Reply {
        self.req(Method::PATCH, path, Some(body)).await
    }

    async fn del(&self, path: &str) -> Reply {
        self.req(Method::DELETE, path, None).await
    }

    async fn get_config(&self) -> AssistantConfig {
        serde_json::from_value(self.get("/api/assistant/config").await.data().clone()).unwrap()
    }

    async fn put_config(&self, cfg: &AssistantConfig) -> AssistantConfig {
        let r = self
            .put("/api/assistant/config", serde_json::to_value(cfg).unwrap())
            .await;
        serde_json::from_value(r.data().clone()).unwrap()
    }

    async fn chat(&self, session_id: Option<&str>, message: &str) -> Reply {
        self.post(
            "/api/assistant/chat",
            json!({
                "session_id": session_id,
                "message": message,
                "context": { "fid": FORUM_FID, "fname": FORUM_FNAME },
                "images": []
            }),
        )
        .await
    }

    async fn confirm(&self, token: &str, approved: bool) -> Reply {
        self.post(
            &format!("/api/assistant/confirm/{token}"),
            json!({ "approved": approved }),
        )
        .await
    }

    fn assert_no_secrets_leaked(&self) {
        for (idx, req) in self.llm.requests().iter().enumerate() {
            for secret in [SENTINEL_BDUSS, SENTINEL_STOKEN, SENTINEL_LOCAL_TOKEN] {
                assert!(
                    !req.raw_body.contains(secret),
                    "LLM request #{idx} ({}) body leaked secret!",
                    req.path
                );
                assert!(
                    !req.path.contains(secret),
                    "LLM request #{idx} path leaked secret!"
                );
                for (hk, hv) in &req.headers {
                    assert!(
                        !hv.contains(secret),
                        "LLM request #{idx} header {hk} leaked secret!"
                    );
                }
            }
            // 模型提供方 API key 允许出现在 Authorization 头中，绝不允许出现在请求体或其他头中
            assert!(
                !req.raw_body.contains(SENTINEL_API_KEY),
                "LLM request #{idx} body leaked provider API key!"
            );
            for (hk, hv) in &req.headers {
                if !hk.eq_ignore_ascii_case("authorization") {
                    assert!(
                        !hv.contains(SENTINEL_API_KEY),
                        "LLM request #{idx} non-auth header {hk} leaked provider API key!"
                    );
                }
            }
        }
    }
}

impl Drop for AllFeaturesHarness {
    fn drop(&mut self) {
        self._server_task.abort();
        let _ = std::fs::remove_dir_all(&self._db_dir);
    }
}

// ---------------------------------------------------------------------------
// Test 1: 模型提供方 CRUD、密钥脱敏、模型目录与发现、连通性测试（200/401/500）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn model_providers_crud_secret_masking_connectivity_and_discovery() {
    let h = AllFeaturesHarness::start("providers", false).await;

    // 1. 创建提供方并校验密钥脱敏
    let created = h
        .post(
            "/api/models/providers",
            json!({
                "name": "Test Secret Provider",
                "protocol": "open_ai_compat",
                "base_url": h.llm.base_url,
                "model_name": "mock-gpt-4o",
                "api_key": SENTINEL_API_KEY,
                "enabled": true
            }),
        )
        .await;
    assert!(!created.raw.contains(SENTINEL_API_KEY), "create echoed raw api_key");
    let pid = created.data()["id"].as_str().unwrap().to_string();
    assert_eq!(created.data()["has_api_key"], true);

    // 2. 列表校验脱敏
    let listed = h.get("/api/models/providers").await;
    assert!(!listed.raw.contains(SENTINEL_API_KEY), "list echoed raw api_key");
    assert!(listed.data().as_array().unwrap().iter().any(|p| p["id"] == pid));

    // 3. 更新（不传 api_key）必须保留已有密钥且仍脱敏
    let updated = h
        .put(
            &format!("/api/models/providers/{pid}"),
            json!({
                "name": "Test Secret Provider Renamed",
                "protocol": "open_ai_compat",
                "base_url": h.llm.base_url,
                "model_name": "mock-gpt-4o-mini",
                "enabled": true
            }),
        )
        .await;
    assert!(!updated.raw.contains(SENTINEL_API_KEY), "update echoed raw api_key");
    assert_eq!(updated.data()["name"], "Test Secret Provider Renamed");
    assert_eq!(updated.data()["has_api_key"], true);

    // 4. 模型目录接口
    let catalog = h.get("/api/models/catalog").await;
    assert!(
        !catalog.data()["vendors"].as_array().unwrap().is_empty(),
        "catalog vendors should be non-empty"
    );

    // 5. 模型发现（携带已有 id 复用存储密钥，绝不回显密钥）
    h.llm.set_models_reply(
        200,
        json!({
            "object": "list",
            "data": [
                { "id": "mock-discovered-a", "object": "model" },
                { "id": "mock-discovered-b", "object": "model" }
            ]
        }),
    );
    let disc = h
        .post(
            "/api/providers/discover-models",
            json!({
                "id": pid,
                "protocol": "open_ai_compat",
                "base_url": h.llm.base_url
            }),
        )
        .await;
    assert!(!disc.raw.contains(SENTINEL_API_KEY), "discover echoed api_key");
    let model_ids: Vec<&str> = disc.data()["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(
        model_ids.contains(&"mock-discovered-a"),
        "expected mock-discovered-a in {model_ids:?}"
    );
    let models_req = h
        .llm
        .requests()
        .into_iter()
        .find(|r| r.path.ends_with("/models"))
        .expect("discover should call GET /v1/models");
    assert_eq!(
        models_req.header("authorization"),
        Some(format!("Bearer {SENTINEL_API_KEY}").as_str()),
        "discover should authenticate with stored provider key"
    );

    // 6. 连通性测试：成功 (200)
    h.llm.push(MockLlmReply::text("PING_OK"));
    let ok_res = h
        .post(&format!("/api/models/providers/{pid}/test"), json!({}))
        .await;
    assert_eq!(ok_res.data()["ok"], true, "test 200 should pass: {}", ok_res.raw);
    assert!(!ok_res.raw.contains(SENTINEL_API_KEY));

    // 7. 连通性测试：401 鉴权失败
    h.llm.set_models_reply(401, json!({ "error": { "message": "invalid api key" } }));
    h.llm.push(MockLlmReply::error(401, "invalid api key"));
    let fail_401 = h
        .post(&format!("/api/models/providers/{pid}/test"), json!({}))
        .await;
    assert_eq!(fail_401.data()["ok"], false, "test 401 should fail: {}", fail_401.raw);
    assert!(!fail_401.raw.contains(SENTINEL_API_KEY));

    // 8. 连通性测试：500 服务端错误
    h.llm.set_models_reply(500, json!({ "error": { "message": "upstream boom" } }));
    h.llm.push(MockLlmReply::error(500, "upstream boom"));
    let fail_500 = h
        .post(&format!("/api/models/providers/{pid}/test"), json!({}))
        .await;
    assert_eq!(fail_500.data()["ok"], false, "test 500 should fail: {}", fail_500.raw);

    // 9. 删除提供方
    let del = h.del(&format!("/api/models/providers/{pid}")).await;
    assert_eq!(del.data()["deleted"], true);
    let listed_after = h.get("/api/models/providers").await;
    assert!(
        !listed_after
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == pid)
    );
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 2: 角色路由配置、HTTP 500/429 自动故障转移与 Token 用量统计
// ---------------------------------------------------------------------------

#[tokio::test]
async fn model_role_routing_fallback_and_token_usage_stats() {
    let h = AllFeaturesHarness::start("routing", false).await;
    let secondary_llm = MockOpenAiServer::start().await;

    // 绑定副提供方到独立 Mock Server
    let secondary = h
        .post(
            "/api/models/providers",
            json!({
                "name": "Local Secondary Fallback",
                "protocol": "open_ai_compat",
                "base_url": secondary_llm.base_url,
                "model_name": "mock-secondary-model",
                "api_key": "sk-secondary-mock-key",
                "enabled": true
            }),
        )
        .await;
    let sec_id = secondary.data()["id"].as_str().unwrap().to_string();

    // 写入多角色路由并回读验证
    let routing_put = h
        .put(
            "/api/models/routing",
            json!({
                "assistant_provider_id": "mock-primary",
                "fast_filter_provider_id": "mock-primary",
                "deep_review_provider_id": sec_id,
                "vision_provider_id": sec_id,
                "fallback_provider_id": sec_id,
                "daily_token_budget": 100000
            }),
        )
        .await;
    assert_eq!(routing_put.data()["fallback_provider_id"], sec_id);
    let routing_get = h.get("/api/models/routing").await;
    assert_eq!(routing_get.data()["assistant_provider_id"], "mock-primary");
    assert_eq!(routing_get.data()["deep_review_provider_id"], sec_id);
    assert_eq!(routing_get.data()["vision_provider_id"], sec_id);
    assert_eq!(routing_get.data()["fallback_provider_id"], sec_id);

    // 场景 A：主提供方持续返回 HTTP 500 -> 超过重试后自动故障转移到副提供方
    h.llm.set_default(MockLlmReply::error(500, "primary down 500"));
    secondary_llm.push(MockLlmReply::text_with_usage("来自备用模型的恢复回复-500", 120, 45));
    let chat_500 = h.chat(None, "你好，测试500故障转移").await;
    let msg_500 = chat_500.data()["content"]
        .as_str()
        .unwrap();
    assert!(
        msg_500.contains("来自备用模型的恢复回复-500"),
        "expected fallback reply on 500, got: {msg_500}"
    );
    assert!(h.llm.chat_request_count() >= 1, "primary should have been attempted");
    assert_eq!(
        secondary_llm.chat_request_count(),
        1,
        "secondary should handle fallback on 500"
    );

    // 校验 Token 统计 (/api/system/cache-stats) 已真实入账
    let stats = h.get("/api/system/cache-stats").await;
    let daily_used = stats.data()["daily_used_tokens"].as_u64().unwrap_or(0);
    assert!(
        daily_used >= 165,
        "expected daily_used_tokens >= 165, got: {}",
        stats.raw
    );
    assert!(
        stats.data()["prompt_tokens"].as_u64().unwrap_or(0) >= 120,
        "expected prompt_tokens >= 120, got: {}",
        stats.raw
    );
    assert!(
        stats.data()["completion_tokens"].as_u64().unwrap_or(0) >= 45,
        "expected completion_tokens >= 45, got: {}",
        stats.raw
    );

    // 场景 B：全新实例验证 HTTP 429 限流同样自动故障转移到备用提供方
    let h2 = AllFeaturesHarness::start("routing-429", false).await;
    let sec2_llm = MockOpenAiServer::start().await;
    let sec2 = h2
        .post(
            "/api/models/providers",
            json!({
                "name": "Fallback 429",
                "protocol": "open_ai_compat",
                "base_url": sec2_llm.base_url,
                "model_name": "mock-fallback-429",
                "api_key": "sk-secondary-429-key",
                "enabled": true
            }),
        )
        .await;
    let sec2_id = sec2.data()["id"].as_str().unwrap().to_string();
    h2.put(
        "/api/models/routing",
        json!({
            "assistant_provider_id": "mock-primary",
            "fallback_provider_id": sec2_id,
            "daily_token_budget": 100000
        }),
    )
    .await;
    h2.llm.set_default(MockLlmReply::error(429, "rate limited"));
    sec2_llm.push(MockLlmReply::text_with_usage("来自备用模型的恢复回复-429", 80, 20));
    let chat_429 = h2.chat(None, "你好，测试429故障转移").await;
    assert!(
        chat_429.data()["content"]
            .as_str()
            .unwrap()
            .contains("来自备用模型的恢复回复-429"),
        "expected fallback reply on 429, got: {}",
        chat_429.raw
    );
    assert_eq!(sec2_llm.chat_request_count(), 1);
    h.assert_no_secrets_leaked();
    h2.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 3: 会话列表、消息时序、重命名、校验与级联删除
// ---------------------------------------------------------------------------

#[tokio::test]
async fn assistant_sessions_lifecycle_ordering_and_cascade_delete() {
    let h = AllFeaturesHarness::start("sessions", false).await;

    h.llm.push(MockLlmReply::text("默认会话回复"));
    let r_default = h.chat(None, "不传 session_id 默认走 default").await;
    assert_eq!(r_default.data()["session_id"], "default");

    h.llm.push(MockLlmReply::text("会话一的第一条回复"));
    let r1 = h.chat(Some("sess-1"), "你好，这是会话一首轮问题").await;
    let s1 = r1.data()["session_id"].as_str().unwrap().to_string();

    h.llm.push(MockLlmReply::text("会话一的第二条回复"));
    h.chat(Some(&s1), "继续追问会话一").await;

    h.llm.push(MockLlmReply::text("会话二的回复"));
    let r2 = h.chat(Some("sess-2"), "这是独立会话二").await;
    let s2 = r2.data()["session_id"].as_str().unwrap().to_string();
    assert_ne!(s1, s2);

    // 列表包含两个会话
    let sessions = h.get("/api/assistant/sessions").await;
    let list = sessions.data().as_array().unwrap();
    assert!(list.iter().any(|s| s["session_id"] == s1));
    assert!(list.iter().any(|s| s["session_id"] == s2));

    // 消息按时间升序排列（user -> assistant -> user -> assistant）
    let msgs = h
        .get(&format!("/api/assistant/sessions/{s1}/messages"))
        .await;
    let arr = msgs.data().as_array().unwrap();
    assert_eq!(arr.len(), 4, "expected 4 messages in s1, got: {arr:?}");
    let roles: Vec<&str> = arr
        .iter()
        .filter_map(|m| m["role"].as_str())
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "user", "assistant"]);

    // 空白标题校验返回 400
    let bad_rename = h
        .patch(&format!("/api/assistant/sessions/{s1}"), json!({ "title": "   " }))
        .await;
    assert_eq!(bad_rename.status, StatusCode::BAD_REQUEST);

    // 重命名成功
    let renamed = h
        .patch(
            &format!("/api/assistant/sessions/{s1}"),
            json!({ "title": "城市漫游值班记录" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK);
    let sessions_after_rename = h.get("/api/assistant/sessions").await;
    assert!(
        sessions_after_rename
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["session_id"] == s1 && s["title"] == "城市漫游值班记录")
    );

    // 删除 s1 必须级联清空其消息，且不影响 s2
    let del = h.del(&format!("/api/assistant/sessions/{s1}")).await;
    assert_eq!(del.status, StatusCode::OK);
    let sessions_after_del = h.get("/api/assistant/sessions").await;
    assert!(
        !sessions_after_del
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["session_id"] == s1)
    );
    let s1_msgs = h
        .get(&format!("/api/assistant/sessions/{s1}/messages"))
        .await;
    assert!(
        s1_msgs.data().as_array().unwrap().is_empty(),
        "deleting session must cascade its messages"
    );
    let s2_msgs = h
        .get(&format!("/api/assistant/sessions/{s2}/messages"))
        .await;
    assert_eq!(s2_msgs.data().as_array().unwrap().len(), 2);
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 4: 长期记忆手动 CRUD、敏感拦截与用户侧写重建
// ---------------------------------------------------------------------------

#[tokio::test]
async fn assistant_long_term_memory_crud_and_profile_rebuild() {
    let h = AllFeaturesHarness::start("memory-crud", true).await;

    // 1. 新增记忆
    let created = h
        .post(
            "/api/assistant/memories",
            json!({
                "category": "preference",
                "content": "处理广告帖前优先保留主帖截图证据"
            }),
        )
        .await;
    let mem_id = created.data()["id"].as_str().unwrap().to_string();

    // 2. 列表校验
    let listed = h.get("/api/assistant/memories").await;
    assert!(listed.data().as_array().unwrap().iter().any(|m| m["id"] == mem_id));

    // 3. 更新记忆（路由为 PATCH）
    let updated = h
        .patch(
            &format!("/api/assistant/memories/{mem_id}"),
            json!({
                "category": "workflow",
                "content": "处理广告帖前先核验等级再保留证据"
            }),
        )
        .await;
    assert_eq!(updated.data()["content"], "处理广告帖前先核验等级再保留证据");

    // 4. 含敏感凭据的记忆与侧写必须被拦截
    let bad_mem = h
        .post(
            "/api/assistant/memories",
            json!({
                "category": "fact",
                "content": format!("我的 BDUSS={SENTINEL_BDUSS}")
            }),
        )
        .await;
    assert_eq!(bad_mem.status, StatusCode::BAD_REQUEST);

    // 5. 侧写手动更新与 AI 重建
    let put_prof = h
        .put(
            "/api/assistant/profile",
            json!({ "summary": "负责城市漫游吧日常巡检的吧务" }),
        )
        .await;
    assert!(
        put_prof.data()["summary"]
            .as_str()
            .unwrap()
            .contains("城市漫游吧")
    );
    let get_prof = h.get("/api/assistant/profile").await;
    assert!(
        get_prof.data()["summary"]
            .as_str()
            .unwrap()
            .contains("城市漫游吧")
    );

    h.llm.push(MockLlmReply::text("你偏好先核验用户等级并保留证据，再谨慎处理广告帖。"));
    let rebuilt = h.post("/api/assistant/profile/rebuild", json!({})).await;
    assert!(
        rebuilt.data()["summary"]
            .as_str()
            .unwrap()
            .contains("核验用户等级"),
        "rebuild profile failed: {}",
        rebuilt.raw
    );

    // 6. 删除记忆
    let del = h.del(&format!("/api/assistant/memories/{mem_id}")).await;
    assert_eq!(del.data()["deleted"], true);
    let after_del = h.get("/api/assistant/memories").await;
    assert!(after_del.data().as_array().unwrap().is_empty());
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 5: 自动记忆提取与跨会话系统提示词注入（memory_enabled 开关隔离）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn assistant_auto_memory_extraction_and_injection_respects_toggle() {
    // Part A: memory_enabled = true -> 自动提取 + 跨会话注入
    let h_on = AllFeaturesHarness::start("mem-auto-on", true).await;
    let extracted_fact = "偏好在删帖前先弹操作确认卡复核";
    h_on.llm.set_memory_extract_reply(
        json!([{ "category": "preference", "content": extracted_fact }]).to_string(),
    );
    h_on.llm.push(MockLlmReply::text("好的，我已了解你的管理偏好。"));
    h_on.chat(None, "记住我以后删帖前都习惯先弹操作确认卡复核再动手。").await;

    // 轮询等待异步后台提取落库
    let mut persisted = false;
    for _ in 0..40 {
        let mems = h_on.get("/api/assistant/memories").await;
        if mems
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["content"].as_str().unwrap_or("").contains(extracted_fact))
        {
            persisted = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(persisted, "auto-extracted memory should persist in SQLite");

    // 开启全新会话，验证出站 LLM system prompt 注入了刚才提取的记忆
    h_on.llm.clear_requests();
    h_on.llm.push(MockLlmReply::text("新会话已读取你的偏好。"));
    h_on.chat(Some("mem-session-2"), "你好，今天开始巡检。").await;
    let second_chat_req = h_on
        .llm
        .requests()
        .into_iter()
        .find(|r| r.path.contains("/chat/completions"))
        .expect("second session should call LLM");
    assert!(
        second_chat_req.raw_body.contains(extracted_fact),
        "new session system prompt should inject persisted memory, got body: {}",
        second_chat_req.raw_body
    );
    h_on.assert_no_secrets_leaked();

    // Part B: memory_enabled = false -> 既不提取也不注入
    let h_off = AllFeaturesHarness::start("mem-auto-off", false).await;
    let manual_secret_pref = "关闭记忆时不该注入的偏好标记XYZ";
    h_off
        .post(
            "/api/assistant/memories",
            json!({ "category": "preference", "content": manual_secret_pref }),
        )
        .await;
    h_off.llm.set_memory_extract_reply(
        json!([{ "category": "fact", "content": "绝不应被提取的新记忆ABC" }]).to_string(),
    );
    h_off.llm.push(MockLlmReply::text("记忆已关闭。"));
    h_off.chat(None, "记住我每天下午三点定时巡检本吧，这是测试语句。").await;
    tokio::time::sleep(Duration::from_millis(400)).await;

    let reqs = h_off.llm.requests();
    let chat_reqs: Vec<_> = reqs
        .iter()
        .filter(|r| r.path.contains("/chat/completions"))
        .collect();
    assert_eq!(
        chat_reqs.len(),
        1,
        "memory_enabled=false must NOT trigger background memory extraction"
    );
    assert!(
        !chat_reqs[0].raw_body.contains(manual_secret_pref),
        "memory_enabled=false must NOT inject stored memories into system prompt"
    );
    let mems_off = h_off.get("/api/assistant/memories").await;
    assert!(
        !mems_off
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["content"].as_str().unwrap_or("").contains("绝不应被提取")),
        "memory_enabled=false must NOT persist extracted memories"
    );
    h_off.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 6: 全量 111 工具目录结构不变量与权限/标签覆盖验证
// ---------------------------------------------------------------------------

#[test]
fn tool_catalog_structural_invariants_and_policy_coverage() {
    let catalog = tool_catalog();
    assert_eq!(
        catalog.len(),
        111,
        "expected exactly 111 registered tools in tool_catalog()"
    );

    let mut seen = std::collections::HashSet::new();
    let mut domain_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();

    for spec in &catalog {
        assert!(!spec.name.trim().is_empty(), "tool name must not be empty");
        assert!(
            spec.name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "tool name must be snake_case: {}",
            spec.name
        );
        assert!(
            seen.insert(spec.name.clone()),
            "duplicate tool name in catalog: {}",
            spec.name
        );
        assert!(
            !spec.description.trim().is_empty(),
            "tool {} missing description",
            spec.name
        );

        let label = tool_label_zh(&spec.name)
            .unwrap_or_else(|| panic!("tool {} missing Chinese label in tool_labels.rs", spec.name));
        assert!(
            !label.trim().is_empty(),
            "tool {} has empty Chinese label",
            spec.name
        );

        // JSON Schema 合法性：必须为 object，含 properties 对象，且所有 required 均出现在 properties 中
        assert_eq!(
            spec.parameters.get("type").and_then(Value::as_str),
            Some("object"),
            "tool {} parameter schema type must be 'object'",
            spec.name
        );
        let props = spec
            .parameters
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or_else(|| panic!("tool {} missing properties object", spec.name));
        if let Some(required) = spec.parameters.get("required").and_then(Value::as_array) {
            for r in required {
                let req_key = r
                    .as_str()
                    .unwrap_or_else(|| panic!("tool {} has non-string required entry", spec.name));
                assert!(
                    props.contains_key(req_key),
                    "tool {} required field '{req_key}' missing from properties",
                    spec.name
                );
            }
        }

        let dom_key = format!("{:?}", spec.domain);
        *domain_counts.entry(dom_key).or_insert(0) += 1;
    }

    assert!(domain_counts.len() >= 5, "expected all permission domains represented: {domain_counts:?}");

    // 关键只读总闸不变量：read_only_lock=true 时，所有写域（除 EmbeddedBrowser 外）必须被强制禁用
    let all_direct_locked = AssistantPermissions {
        read_only_lock: true,
        moderation_write: PermissionPolicy::Direct,
        loop_ban_write: PermissionPolicy::Direct,
        rule_management: PermissionPolicy::Direct,
        local_annotation: PermissionPolicy::Direct,
        embedded_browser: PermissionPolicy::Direct,
        ..Default::default()
    };
    for spec in &catalog {
        let policy = effective_policy_for_tool(&all_direct_locked, spec.domain, &spec.name);
        match spec.domain {
            AssistantPermissionDomain::BrowseRead | AssistantPermissionDomain::EmbeddedBrowser => {}
            _ => assert_eq!(
                policy,
                PermissionPolicy::Disabled,
                "read_only_lock must disable write tool {} ({:?})",
                spec.name,
                spec.domain
            ),
        }
    }

    // 强制确认工具验证：send_private_message / analyze_user_history_deep 必须在强制确认名单中
    assert!(requires_forced_confirm("send_private_message"));
    assert!(requires_forced_confirm("analyze_user_history_deep"));
    assert!(requires_forced_confirm("pause_loop_ban"));
    assert!(requires_forced_confirm("delete_loop_ban"));
}

// ---------------------------------------------------------------------------
// Test 7: 查成分 / 用户画像 / 帖子检索只读工具真实多轮执行
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tool_category_user_dossier_and_thread_read_e2e() {
    let h = AllFeaturesHarness::start("dossier-tools", false).await;

    h.llm.push(MockLlmReply::tool_call(
        "get_user_profile",
        json!({ "target": LUNA_PORTRAIT }),
    ));
    h.llm.push(MockLlmReply::tool_call(
        "get_user_posts",
        json!({ "target": LUNA_PORTRAIT, "page": 1 }),
    ));
    h.llm.push(MockLlmReply::tool_call(
        "analyze_user_history_quick",
        json!({ "portrait": LUNA_PORTRAIT, "fid": FORUM_FID }),
    ));
    h.llm.push(MockLlmReply::tool_call(
        "search_threads",
        json!({ "query": "夜景", "fid": FORUM_FID }),
    ));
    h.llm.push(MockLlmReply::tool_call(
        "get_thread_posts",
        json!({ "tid": THREAD_TID_NORMAL, "page": 1 }),
    ));
    h.llm.push(MockLlmReply::text("已完成用户信息、发帖、快筛及主题帖检索。"));

    let res = h.chat(None, "帮我查一下月光晒台的资料、发帖、快筛并搜索夜景帖").await;
    assert_eq!(res.status, StatusCode::OK, "chat failed: {}", res.raw);

    let reqs = h.llm.requests();
    let all_bodies: String = reqs.iter().map(|r| r.raw_body.as_str()).collect::<Vec<_>>().join("\n");
    assert!(all_bodies.contains("月光晒台"), "get_user_profile result should reach LLM");
    assert!(all_bodies.contains("夜景"), "search_threads / get_thread_posts result should reach LLM");
    assert_eq!(h.gateway.write_count(), 0);
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 8: 私信读写与高危外发强制确认（含 analyze_user_history_deep）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tool_category_private_messages_and_forced_confirm_e2e() {
    let h = AllFeaturesHarness::start("pm-tools", false).await;

    // 1. 只读拉取私信联系人与记录
    h.llm.push(MockLlmReply::tool_call("list_private_message_contacts", json!({})));
    h.llm.push(MockLlmReply::tool_call(
        "get_private_message_history",
        json!({ "chat_uid": 2003 }),
    ));
    h.llm.push(MockLlmReply::text("已查看私信联系人与记录。"));
    let read_res = h.chat(None, "查看我的私信列表和和2003的聊天记录").await;
    assert_eq!(read_res.status, StatusCode::OK, "{}", read_res.raw);
    assert_eq!(h.gateway.pm_sends.lock().unwrap().len(), 0);

    // 2. ModerationWrite = Direct 时，send_private_message 仍必须强制弹确认卡
    let mut cfg = h.get_config().await;
    cfg.permissions.read_only_lock = false;
    cfg.permissions.moderation_write = PermissionPolicy::Direct;
    h.put_config(&cfg).await;

    h.llm.push(MockLlmReply::tool_call(
        "send_private_message",
        json!({ "chat_uid": 2003, "content": "您好，请查收吧规提醒" }),
    ));
    h.llm.push(MockLlmReply::text("已生成私信发送确认卡。"));
    let send_res = h.chat(None, "给 2003 发一条私信提醒吧规").await;
    let pending = send_res.data()["confirm_cards"].as_array().unwrap();
    assert_eq!(pending.len(), 1, "send_private_message must require forced confirm: {}", send_res.raw);
    assert_eq!(h.gateway.pm_sends.lock().unwrap().len(), 0, "PM must NOT be sent before confirm");

    let token = pending[0]["token"].as_str().unwrap();
    let approved = h.confirm(token, true).await;
    assert_eq!(approved.status, StatusCode::OK, "confirm PM failed: {}", approved.raw);
    assert_eq!(h.gateway.pm_sends.lock().unwrap().len(), 1);
    assert_eq!(h.gateway.pm_sends.lock().unwrap()[0].0, 2003);

    // 3. ModerationWrite = Disabled 时，send_private_message 必须被拦截
    cfg.permissions.moderation_write = PermissionPolicy::Disabled;
    h.put_config(&cfg).await;
    h.llm.push(MockLlmReply::tool_call(
        "send_private_message",
        json!({ "chat_uid": 2003, "content": "不应发送" }),
    ));
    h.llm.push(MockLlmReply::text("权限已禁用。"));
    let disabled_res = h.chat(None, "再发一条私信").await;
    assert!(
        disabled_res.data()["confirm_cards"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(h.gateway.pm_sends.lock().unwrap().len(), 1, "disabled PM must not send");

    // 4. analyze_user_history_deep 同样受强制确认保护
    cfg.permissions.moderation_write = PermissionPolicy::Direct;
    h.put_config(&cfg).await;
    h.llm.push(MockLlmReply::tool_call(
        "analyze_user_history_deep",
        json!({ "portrait": LUNA_PORTRAIT, "fid": FORUM_FID }),
    ));
    h.llm.push(MockLlmReply::text("已申请深度查成分确认。"));
    let deep_res = h.chat(None, "深度分析月光晒台的历史发言").await;
    assert_eq!(
        deep_res.data()["confirm_cards"].as_array().unwrap().len(),
        1,
        "analyze_user_history_deep must require forced confirm"
    );
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 9: 吧务处置多样化工具（删帖/解封/加精/置顶/复核/回收站恢复）确认与执行
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tool_category_moderation_variety_confirm_and_execute_e2e() {
    let h = AllFeaturesHarness::start("moderation-variety", false).await;
    let mut cfg = h.get_config().await;
    cfg.permissions.read_only_lock = false;
    cfg.permissions.moderation_write = PermissionPolicy::Direct;
    h.put_config(&cfg).await;

    // 预置一条待复核记录
    let review_item = ReviewQueueItem {
        id: "rev-e2e-1".to_string(),
        fid: FORUM_FID,
        fname: FORUM_FNAME.to_string(),
        tid: THREAD_TID_SPAM,
        pid: Some(4002),
        cid: None,
        floor: Some(1),
        portrait: "tb.1.test_alt".to_string(),
        author_name: "test_alt".to_string(),
        author_level: 1,
        thread_title: "兼职带路，日结，进群领资料".to_string(),
        content: "日结兼职进群领取".to_string(),
        preset_name: "默认巡检策略".to_string(),
        matched_lore_titles: vec![],
        category: "spam_ad".to_string(),
        confidence: 0.92,
        reason: "疑似引流兼职广告".to_string(),
        suggested_action: "delete_and_block".to_string(),
        suggested_block_days: Some(3),
        status: ReviewItemStatus::Pending,
        account_id: Some("acc-sentinel".to_string()),
        created_at: Utc::now(),
    };
    h.state.store.upsert_review(&review_item).await.unwrap();

    let ops = vec![
        ("delete_thread", json!({ "fid": FORUM_FID, "tid": THREAD_TID_SPAM })),
        ("unblock_user", json!({ "fid": FORUM_FID, "target": FISHER_PORTRAIT })),
        ("set_thread_good", json!({ "fid": FORUM_FID, "tid": THREAD_TID_NORMAL, "cancel": false })),
        ("set_thread_top", json!({ "fid": FORUM_FID, "tid": THREAD_TID_NORMAL, "cancel": false })),
        ("process_review_item", json!({ "item_id": "rev-e2e-1", "decision": "dismiss" })),
    ];

    let mut tokens = Vec::new();
    for (tool_name, args) in &ops {
        h.llm.push(MockLlmReply::tool_call(*tool_name, args.clone()));
        h.llm.push(MockLlmReply::text(format!("已为 {tool_name} 生成确认卡")));
        let r = h.chat(None, &format!("请执行 {tool_name}")).await;
        let pending = r.data()["confirm_cards"].as_array().unwrap();
        assert_eq!(
            pending.len(),
            1,
            "{tool_name} must emit confirm card, got: {}",
            r.raw
        );
        tokens.push((tool_name.to_string(), pending[0]["token"].as_str().unwrap().to_string()));
    }

    assert_eq!(h.gateway.write_count(), 0, "no gateway writes allowed before confirmation");

    for (tool_name, token) in tokens {
        let c = h.confirm(&token, true).await;
        assert_eq!(c.status, StatusCode::OK, "confirm failed for {tool_name}: {}", c.raw);
    }

    assert!(
        !h.gateway.del_threads.lock().unwrap().is_empty(),
        "delete_thread should record del_thread gateway op"
    );
    assert!(
        h.gateway.unblocks.lock().unwrap().iter().any(|(fid, p)| *fid == FORUM_FID && p == FISHER_PORTRAIT),
        "unblock_user should record unblock gateway op"
    );
    assert!(
        h.gateway.good_ops.lock().unwrap().iter().any(|(fid, tid, cancel)| *fid == FORUM_FID && *tid == THREAD_TID_NORMAL && !cancel),
        "set_thread_good should record good_thread op"
    );
    assert!(
        h.gateway.top_ops.lock().unwrap().iter().any(|(fid, tid, cancel)| *fid == FORUM_FID && *tid == THREAD_TID_NORMAL && !cancel),
        "set_thread_top should record top_thread op"
    );

    let updated_review = h.state.store.get_review("rev-e2e-1").await.unwrap().unwrap();
    assert_eq!(updated_review.status, ReviewItemStatus::Dismissed);

    // 删帖后回收站已存在 THREAD_TID_SPAM，校验 recover_recycle_bin 确认卡与恢复执行
    h.llm.push(MockLlmReply::tool_call(
        "recover_recycle_bin",
        json!({ "fid": FORUM_FID, "items": [{ "tid": THREAD_TID_SPAM, "pid": null }] }),
    ));
    h.llm.push(MockLlmReply::text("已生成回收站恢复确认卡。"));
    let rec_res = h.chat(None, "从回收站恢复 3002").await;
    let rec_pending = rec_res.data()["confirm_cards"].as_array().unwrap();
    assert_eq!(rec_pending.len(), 1, "recover_recycle_bin should emit confirm card: {}", rec_res.raw);
    let rec_token = rec_pending[0]["token"].as_str().unwrap();
    let rec_ok = h.confirm(rec_token, true).await;
    assert_eq!(rec_ok.status, StatusCode::OK, "confirm recover failed: {}", rec_ok.raw);
    assert!(
        h.gateway.recovers.lock().unwrap().iter().any(|(fid, tid, _)| *fid == FORUM_FID && *tid == THREAD_TID_SPAM),
        "recover_recycle_bin should record recover_thread/post op"
    );
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 10: 规则 / 知识库 / 巡检工具权限矩阵（Disabled / Confirm / Direct）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tool_category_rule_knowledge_patrol_policy_matrix_e2e() {
    let h = AllFeaturesHarness::start("rule-policy", false).await;

    // 1. 只读工具：list_rules / teach_knowledge / replay_forum_rules 直接执行
    h.llm.push(MockLlmReply::tool_call("list_rules", json!({})));
    h.llm.push(MockLlmReply::tool_call(
        "teach_knowledge",
        json!({ "fid": FORUM_FID, "instruction": "遇到『私信领兼职表』视为引流广告" }),
    ));
    h.llm.push(MockLlmReply::text(
        json!({
            "drafts": [{
                "title": "兼职引流黑话",
                "category": "slang",
                "always_active": false,
                "primary_keywords": ["私信领兼职表"],
                "secondary_keywords": ["日结"],
                "content": "常见兼职引流暗语，通常引导站外加群。",
                "positive_examples": ["私信领兼职表，日结300"],
                "negative_examples": ["今天去老街散步"],
                "rationale": "用户教学新增"
            }]
        })
        .to_string(),
    ));
    h.llm.push(MockLlmReply::tool_call(
        "replay_forum_rules",
        json!({ "fid": FORUM_FID, "limit": 5 }),
    ));
    h.llm.push(MockLlmReply::text("已完成规则查看、教 AI 起草及回放演练。"));
    let ro = h.chat(None, "查看规则、教 AI 一句并回放本吧").await;
    assert_eq!(ro.status, StatusCode::OK, "{}", ro.raw);
    assert_eq!(h.gateway.write_count(), 0);

    // 2. RuleManagement = Disabled -> upsert_rule_preset & control_patrol 必须被拦截
    let mut cfg = h.get_config().await;
    cfg.permissions.read_only_lock = false;
    cfg.permissions.rule_management = PermissionPolicy::Disabled;
    h.put_config(&cfg).await;

    let mut base_preset = h.get("/api/rules/presets").await.data()[0].clone();
    base_preset["id"] = json!("preset-disabled-e2e");
    base_preset["name"] = json!("被禁用的策略");
    base_preset["enabled"] = json!(true);
    h.llm.push(MockLlmReply::tool_call(
        "upsert_rule_preset",
        json!({ "preset": base_preset }),
    ));
    h.llm.push(MockLlmReply::tool_call(
        "control_patrol",
        json!({ "action": "pause" }),
    ));
    h.llm.push(MockLlmReply::text("规则管理权限已禁用。"));
    let dis = h.chat(None, "新增策略并暂停巡检").await;
    assert!(dis.data()["confirm_cards"].as_array().unwrap().is_empty());
    let presets_after_dis = h.get("/api/rules/presets").await;
    assert!(
        !presets_after_dis
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "被禁用的策略")
    );
    let patrol_state_dis = h.get("/api/patrol/state").await;
    assert_eq!(patrol_state_dis.data()["paused"], false);

    // 3. RuleManagement = Confirm -> 发确认卡 -> 同意后落库与暂停
    cfg.permissions.rule_management = PermissionPolicy::Confirm;
    h.put_config(&cfg).await;

    let mut conf_preset_body = h.get("/api/rules/presets").await.data()[0].clone();
    conf_preset_body["id"] = json!("preset-confirm-e2e");
    conf_preset_body["name"] = json!("确认卡新建策略");
    conf_preset_body["enabled"] = json!(true);
    h.llm.push(MockLlmReply::tool_call(
        "upsert_rule_preset",
        json!({ "preset": conf_preset_body }),
    ));
    h.llm.push(MockLlmReply::text("请确认新建策略。"));
    let conf_preset = h.chat(None, "新增一个巡检策略").await;
    let tok_preset = conf_preset.data()["confirm_cards"][0]["token"]
        .as_str()
        .expect("Confirm mode must emit confirm card")
        .to_string();
    let conf_preset_res = h.confirm(&tok_preset, true).await;
    assert_eq!(conf_preset_res.status, StatusCode::OK, "confirm upsert_rule_preset failed: {}", conf_preset_res.raw);
    let presets_after_conf = h.get("/api/rules/presets").await;
    assert!(
        presets_after_conf
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "确认卡新建策略")
    );

    h.llm.push(MockLlmReply::tool_call("control_patrol", json!({ "action": "pause" })));
    h.llm.push(MockLlmReply::text("请确认暂停巡检。"));
    let conf_patrol = h.chat(None, "暂停全局巡检").await;
    let tok_patrol = conf_patrol.data()["confirm_cards"][0]["token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(h.confirm(&tok_patrol, true).await.status, StatusCode::OK);
    assert_eq!(h.get("/api/patrol/state").await.data()["paused"], true);

    // 4. RuleManagement = Direct -> 直接执行无需确认卡
    cfg.permissions.rule_management = PermissionPolicy::Direct;
    h.put_config(&cfg).await;

    let mut dir_preset_body = h.get("/api/rules/presets").await.data()[0].clone();
    dir_preset_body["id"] = json!("preset-direct-e2e");
    dir_preset_body["name"] = json!("直通新建策略");
    dir_preset_body["scope"] = json!("interest_radar");
    dir_preset_body["enabled"] = json!(true);
    h.llm.push(MockLlmReply::tool_call(
        "upsert_rule_preset",
        json!({ "preset": dir_preset_body }),
    ));
    h.llm.push(MockLlmReply::tool_call("control_patrol", json!({ "action": "resume" })));
    h.llm.push(MockLlmReply::text("已直接创建策略并恢复巡检。"));
    let direct = h.chat(None, "直接新建雷达策略并恢复巡检").await;
    assert!(direct.data()["confirm_cards"].as_array().unwrap().is_empty());
    let presets_after_dir = h.get("/api/rules/presets").await;
    assert!(
        presets_after_dir
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "直通新建策略")
    );
    assert_eq!(h.get("/api/patrol/state").await.data()["paused"], false);
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 11: 白名单与循环封禁任务管理（pause / resume / delete）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tool_category_whitelist_and_loop_ban_lifecycle_e2e() {
    let h = AllFeaturesHarness::start("whitelist-loopban", false).await;

    // 1. toggle_whitelist 在 LocalAnnotation = Direct 时立即生效
    let mut cfg = h.get_config().await;
    cfg.permissions.read_only_lock = false;
    cfg.permissions.local_annotation = PermissionPolicy::Direct;
    cfg.permissions.loop_ban_write = PermissionPolicy::Direct;
    h.put_config(&cfg).await;

    h.llm.push(MockLlmReply::tool_call(
        "toggle_whitelist",
        json!({ "portrait": LUNA_PORTRAIT, "is_whitelisted": true }),
    ));
    h.llm.push(MockLlmReply::text("已将月光晒台加入白名单。"));
    let wl = h.chat(None, "把月光晒台加入白名单").await;
    assert!(wl.data()["confirm_cards"].as_array().unwrap().is_empty());
    let note = h.state.store.get_user_note(LUNA_PORTRAIT).await.unwrap().unwrap();
    assert!(note.is_whitelisted, "user should be whitelisted in SQLite");

    // 2. 预置循环封禁任务，验证 pause -> resume -> delete 均需确认并真实改库
    let task = LoopBanTask {
        id: "lb-e2e-1".to_string(),
        account_id: "acc-sentinel".to_string(),
        fid: FORUM_FID,
        fname: FORUM_FNAME.to_string(),
        portrait: FISHER_PORTRAIT.to_string(),
        user_id: 2004,
        nick_name: "fisher".to_string(),
        day: 3,
        interval_hours: 24,
        reason: "测试循环封禁".to_string(),
        total_rounds: Some(3),
        executed_rounds: 0,
        status: LoopBanStatus::Active,
        last_run_at: None,
        next_run_at: Utc::now(),
        last_error: None,
        consecutive_failures: 0,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    h.state.store.upsert_loop_ban(&task).await.unwrap();

    // pause
    h.llm.push(MockLlmReply::tool_call("pause_loop_ban", json!({ "id": "lb-e2e-1" })));
    h.llm.push(MockLlmReply::text("请确认暂停循环封禁。"));
    let p_res = h.chat(None, "暂停循环封禁 lb-e2e-1").await;
    let p_tok = p_res.data()["confirm_cards"][0]["token"].as_str().unwrap().to_string();
    assert_eq!(h.confirm(&p_tok, true).await.status, StatusCode::OK);
    assert_eq!(
        h.state.store.get_loop_ban("lb-e2e-1").await.unwrap().unwrap().status,
        LoopBanStatus::Paused
    );

    // resume
    h.llm.push(MockLlmReply::tool_call("resume_loop_ban", json!({ "id": "lb-e2e-1" })));
    h.llm.push(MockLlmReply::text("请确认恢复循环封禁。"));
    let r_res = h.chat(None, "恢复循环封禁 lb-e2e-1").await;
    let r_tok = r_res.data()["confirm_cards"][0]["token"].as_str().unwrap().to_string();
    assert_eq!(h.confirm(&r_tok, true).await.status, StatusCode::OK);
    assert_eq!(
        h.state.store.get_loop_ban("lb-e2e-1").await.unwrap().unwrap().status,
        LoopBanStatus::Active
    );

    // delete
    h.llm.push(MockLlmReply::tool_call("delete_loop_ban", json!({ "id": "lb-e2e-1" })));
    h.llm.push(MockLlmReply::text("请确认删除循环封禁。"));
    let d_res = h.chat(None, "删除循环封禁 lb-e2e-1").await;
    let d_tok = d_res.data()["confirm_cards"][0]["token"].as_str().unwrap().to_string();
    assert_eq!(h.confirm(&d_tok, true).await.status, StatusCode::OK);
    assert!(
        h.state.store.get_loop_ban("lb-e2e-1").await.unwrap().is_none(),
        "loop ban task should be deleted"
    );
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 12: 内置浏览器工具策略（Disabled / Confirm / Direct）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tool_category_embedded_browser_policy_e2e() {
    let h = AllFeaturesHarness::start("embedded-browser", false).await;

    // 1. Disabled -> 不弹确认卡，拦截执行
    let mut cfg = h.get_config().await;
    cfg.permissions.read_only_lock = true;
    cfg.permissions.embedded_browser = PermissionPolicy::Disabled;
    h.put_config(&cfg).await;

    h.llm.push(MockLlmReply::tool_call(
        "open_embedded_url",
        json!({ "url": "https://tieba.baidu.com/f?kw=城市漫游" }),
    ));
    h.llm.push(MockLlmReply::text("浏览器工具已禁用。"));
    let dis = h.chat(None, "打开内置浏览器查看城市漫游吧").await;
    assert!(dis.data()["confirm_cards"].as_array().unwrap().is_empty());

    // 2. Confirm -> 即使 read_only_lock=true 也按 EmbeddedBrowser 独立策略弹出确认卡
    cfg.permissions.embedded_browser = PermissionPolicy::Confirm;
    h.put_config(&cfg).await;

    h.llm.push(MockLlmReply::tool_call(
        "open_embedded_url",
        json!({ "url": "https://tieba.baidu.com/f?kw=城市漫游" }),
    ));
    h.llm.push(MockLlmReply::text("请确认打开内置浏览器。"));
    let conf = h.chat(None, "打开内置浏览器").await;
    let tok = conf.data()["confirm_cards"][0]["token"]
        .as_str()
        .expect("Confirm mode must emit confirm card")
        .to_string();
    assert_eq!(h.confirm(&tok, true).await.status, StatusCode::OK);

    // 3. Direct -> 直接下发浏览器动作无需确认卡
    cfg.permissions.embedded_browser = PermissionPolicy::Direct;
    h.put_config(&cfg).await;

    h.llm.push(MockLlmReply::tool_call("read_embedded_page_summary", json!({})));
    h.llm.push(MockLlmReply::text("已读取内置浏览器页面摘要。"));
    let dir = h.chat(None, "读取当前内置浏览器页面").await;
    assert!(dir.data()["confirm_cards"].as_array().unwrap().is_empty());
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 13: AI 查成分分析全链路（AI 起草分析口径 + CRUD + L1 快筛 + L2 缓存与 force_refresh）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_user_dossier_quick_deep_cache_and_force_refresh_e2e() {
    let h = AllFeaturesHarness::start("dossier-analysis", false).await;

    // 1. AI 从自然语言起草本吧分析口径
    h.llm.push(MockLlmReply::text(
        json!({
            "role_summary": "关注城市夜景摄影交流，重点甄别兼职引流广告",
            "dimensions": [{ "key": "ad_risk", "label": "引流风险", "description": "是否频繁留联系方式或诱导加群", "enabled": true }],
            "forum_rules": [{ "title": "严禁兼职引流", "summary": "禁止日结兼职加群链接", "hint_level": "high" }],
            "exemptions": [{ "condition": "摄影器材求助", "note": "正常提问不计为广告" }],
            "rationale": "依据吧务说明提取"
        })
        .to_string(),
    ));
    let draft = h
        .post(
            &format!("/api/analysis/profiles/{FORUM_FID}/draft"),
            json!({
                "instruction": "重点看是不是引流兼职广告，正常交流夜景摄影和器材求助要豁免。"
            }),
        )
        .await;
    assert_eq!(draft.status, StatusCode::OK, "draft profile failed: {}", draft.raw);
    assert!(draft.data()["draft"]["fname"].is_string(), "draft missing fname: {}", draft.raw);

    // 2. 分析口径保存 / 查询 / 删除 CRUD
    let saved_profile = draft.data()["draft"].clone();
    let put_p = h
        .put(&format!("/api/analysis/profiles/{FORUM_FID}"), saved_profile)
        .await;
    assert_eq!(put_p.status, StatusCode::OK, "put profile failed: {}", put_p.raw);
    let get_p = h.get(&format!("/api/analysis/profiles/{FORUM_FID}")).await;
    assert_eq!(get_p.status, StatusCode::OK);

    // 3. L1 快速分析：纯本地规则，绝不调用 LLM
    let llm_before_quick = h.llm.chat_request_count();
    let quick = h
        .post(
            &format!("/api/analysis/users/{LUNA_PORTRAIT}/quick"),
            json!({ "fid": FORUM_FID, "force_refresh": false }),
        )
        .await;
    assert_eq!(quick.status, StatusCode::OK, "quick analysis failed: {}", quick.raw);
    assert_eq!(
        h.llm.chat_request_count(),
        llm_before_quick,
        "L1 quick analysis must not call LLM"
    );

    // 4. L2 深度语义分析：首次触发 LLM 并入库缓存
    h.llm.clear_requests();
    h.llm.push(MockLlmReply::text(
        json!({
            "overall_hint": "low",
            "summary": "历史发言集中于城市夜景摄影分享，未见明显引流或恶意广告特征。",
            "dimension_scores": [{ "key": "ad_risk", "label": "引流风险", "score": 12, "reason": "均为正常讨论" }],
            "evidences": [],
            "exempted_notes": ["夜景摄影分享属本吧正常交流内容"]
        })
        .to_string(),
    ));
    let deep1 = h
        .post(
            &format!("/api/analysis/users/{LUNA_PORTRAIT}/deep"),
            json!({ "fid": FORUM_FID, "force_refresh": false }),
        )
        .await;
    assert_eq!(deep1.status, StatusCode::OK, "deep analysis 1 failed: {}", deep1.raw);
    assert_eq!(h.llm.chat_request_count(), 1, "first deep analysis must invoke LLM");
    assert!(
        deep1.data()["summary"]
            .as_str()
            .unwrap()
            .contains("城市夜景摄影")
    );
    // 校验结构化用户足迹已传给模型且零密钥泄漏
    let deep_req = h.llm.requests()[0].raw_body.clone();
    assert!(deep_req.contains(FORUM_FNAME) || deep_req.contains("月光晒台"));

    // 5. 重复请求（force_refresh=false）：命中 SQLite 缓存，不再调用 LLM
    let deep_cached = h
        .post(
            &format!("/api/analysis/users/{LUNA_PORTRAIT}/deep"),
            json!({ "fid": FORUM_FID, "force_refresh": false }),
        )
        .await;
    assert_eq!(deep_cached.status, StatusCode::OK);
    assert_eq!(
        h.llm.chat_request_count(),
        1,
        "repeat deep analysis must hit SQLite cache without calling LLM"
    );

    // 6. force_refresh=true：强制绕过缓存重新调用 LLM
    h.llm.push(MockLlmReply::text(
        json!({
            "overall_hint": "low",
            "summary": "强制刷新后的复核结论：依然属于正常活跃吧友。",
            "dimension_scores": [{ "key": "ad_risk", "label": "引流风险", "score": 10, "reason": "刷新后核验无风险" }],
            "evidences": [],
            "exempted_notes": []
        })
        .to_string(),
    ));
    let deep_refreshed = h
        .post(
            &format!("/api/analysis/users/{LUNA_PORTRAIT}/deep"),
            json!({ "fid": FORUM_FID, "force_refresh": true }),
        )
        .await;
    assert_eq!(deep_refreshed.status, StatusCode::OK);
    assert_eq!(
        h.llm.chat_request_count(),
        2,
        "force_refresh=true must re-invoke LLM"
    );
    assert!(
        deep_refreshed.data()["summary"]
            .as_str()
            .unwrap()
            .contains("强制刷新后的复核结论")
    );

    // 7. 删除分析口径
    let del_p = h.del(&format!("/api/analysis/profiles/{FORUM_FID}")).await;
    assert_eq!(del_p.data()["deleted"], true);
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 14: AI「教 AI 一句」、知识词库包管理与规则命中 / 不误伤验证
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_teach_knowledge_and_lore_rule_matching_e2e() {
    let h = AllFeaturesHarness::start("teach-knowledge", false).await;

    // 1. 「教 AI 一句」调用 Mock LLM 生成草稿（绝不静默写库）
    h.llm.push(MockLlmReply::text(
        json!({
            "drafts": [{
                "title": "兼职暗号拦截",
                "category": "slang",
                "always_active": false,
                "primary_keywords": ["日结代发"],
                "secondary_keywords": ["私聊领任务"],
                "content": "『日结代发』配合『私聊领任务』是常见兼职引流暗语。",
                "positive_examples": ["日结代发，私聊领任务"],
                "negative_examples": ["周末去老街拍照喝咖啡"],
                "rationale": "来自吧务教学纠偏"
            }]
        })
        .to_string(),
    ));
    let taught = h
        .post(
            "/api/knowledge/teach",
            json!({
                "fid": FORUM_FID,
                "instruction": "以后看到『日结代发』加上『私聊领任务』就是兼职广告引流",
                "sample_text": "日结代发，私聊领任务赚外快"
            }),
        )
        .await;
    assert_eq!(taught.status, StatusCode::OK, "teach failed: {}", taught.raw);
    assert_eq!(taught.data()["used_llm"], true);
    let draft = taught.data()["drafts"][0].clone();
    assert_eq!(draft["title"], "兼职暗号拦截");

    // 确认草稿未静默写入数据库
    let lore_before = h.get("/api/rules/lore").await;
    assert!(
        !lore_before
            .data()
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["title"] == "兼职暗号拦截"),
        "teach_knowledge must not silently persist draft"
    );

    // 2. 应用保存该词条 + 创建匹配规则，然后测试违规样本命中、正常样本放行
    let saved_lore = h.post("/api/rules/lore", draft).await;
    assert_eq!(saved_lore.status, StatusCode::OK, "save lore failed: {}", saved_lore.raw);

    let mut custom_preset = h.get("/api/rules/presets").await.data()[0].clone();
    custom_preset["id"] = json!("preset-teach-e2e");
    custom_preset["name"] = json!("兼职暗号测试方案");
    custom_preset["enabled"] = json!(true);
    custom_preset["quick_condition"]["keywords"] = json!(["日结代发"]);
    let preset_resp = h.post("/api/rules/presets", custom_preset).await;
    assert_eq!(preset_resp.status, StatusCode::OK, "save preset failed: {}", preset_resp.raw);
    let preset = preset_resp.data().clone();

    // 先验证传了 fid 的 /api/rules/inspect-item 能正确命中贴吧级教学词条
    let inspect_hit = h
        .post(
            "/api/rules/inspect-item",
            json!({
                "preset_id": preset["id"],
                "preset_override": preset,
                "fid": FORUM_FID,
                "forum_name": FORUM_FNAME,
                "tid": THREAD_TID_SPAM,
                "pid": null,
                "thread_title": "高薪机会",
                "parent_content": null,
                "content": "日结代发，私聊领任务",
                "content_type": "thread",
                "author_name": "test_alt",
                "author_level": 1,
                "author_ip": "上海",
                "run_model": false,
                "force_refresh": true
            }),
        )
        .await;
    assert_eq!(inspect_hit.status, StatusCode::OK, "inspect hit failed: {}", inspect_hit.raw);
    assert!(
        inspect_hit.data()["matched_lore_titles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "兼职暗号拦截"),
        "inspect-item with fid={FORUM_FID} must match forum-scoped taught lore, got: {}",
        inspect_hit.raw
    );

    // 违规样本命中（真实缺陷暴露：RuleTestRequest 缺少 fid，evaluator.rs:439 硬编码 fid: None，
    // 导致通过「教 AI 一句」写入本吧的贴吧级词条在 /api/rules/test 演练台无法命中！）
    let hit = h
        .post(
            "/api/rules/test",
            json!({
                "preset_id": preset["id"],
                "preset_override": preset,
                "forum_name": FORUM_FNAME,
                "thread_title": "高薪机会",
                "parent_content": null,
                "content": "日结代发，私聊领任务",
                "author_name": "test_alt",
                "author_level": 1,
                "author_ip": "上海",
                "run_model": false
            }),
        )
        .await;
    assert_eq!(hit.status, StatusCode::OK, "rule test hit failed: {}", hit.raw);
    assert_eq!(
        hit.data()["quick_filter_matched"],
        true,
        "violating sample should match local rule: {}",
        hit.raw
    );
    assert!(
        hit.data()["matched_lore_titles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "兼职暗号拦截"),
        "expected lore entry to match in /api/rules/test (known bug: RuleTestRequest lacks fid and evaluator.rs hardcodes fid=None), got: {}",
        hit.raw
    );

    // 正常样本不误伤
    let benign = h
        .post(
            "/api/rules/test",
            json!({
                "preset_id": preset["id"],
                "preset_override": preset,
                "forum_name": FORUM_FNAME,
                "thread_title": "雨后的老街",
                "parent_content": null,
                "content": "周末去老街拍照喝咖啡，分享几张夜景图",
                "author_name": "luna",
                "author_level": 8,
                "author_ip": "上海",
                "run_model": false
            }),
        )
        .await;
    assert_eq!(benign.status, StatusCode::OK, "rule test benign failed: {}", benign.raw);
    assert_eq!(
        benign.data()["quick_filter_matched"],
        false,
        "benign sample must NOT match: {}",
        benign.raw
    );

    // 3. LLM 故障时自动降级确定性提取（used_llm: false）
    h.llm.set_default(MockLlmReply::error(500, "llm unavailable"));
    let fallback_teach = h
        .post(
            "/api/knowledge/teach",
            json!({
                "fid": FORUM_FID,
                "instruction": "『代练刷单』是违规广告黑话"
            }),
        )
        .await;
    assert_eq!(fallback_teach.status, StatusCode::OK);
    assert_eq!(fallback_teach.data()["used_llm"], false);
    assert!(!fallback_teach.data()["drafts"].as_array().unwrap().is_empty());

    // 4. 知识词库包列表 / 开关 / 同步状态 / 重置接口
    let packs = h.get("/api/knowledge/packs").await;
    let pack_arr = packs.data()["packs"].as_array().unwrap();
    assert!(!pack_arr.is_empty(), "should expose built-in knowledge packs");
    let first_pack_id = pack_arr[0]["id"].as_str().unwrap();
    let toggled = h
        .put(
            &format!("/api/knowledge/packs/{first_pack_id}/toggle"),
            json!({ "fid": FORUM_FID, "enabled": false }),
        )
        .await;
    assert_eq!(toggled.status, StatusCode::OK);
    assert_eq!(h.get("/api/knowledge/sync/status").await.status, StatusCode::OK);
    assert_eq!(h.post("/api/knowledge/sync/reset", json!({})).await.status, StatusCode::OK);
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 15: 其余全部 AI 端点（AI 拟稿回复 / 规则测试 LLM / 就地透视 / 回放 / 模板 / 巡检状态与熔断）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_remaining_endpoints_draft_reply_rule_test_inspect_replay_and_patrol_e2e() {
    let h = AllFeaturesHarness::start("remaining-ai", false).await;

    // 1. AI 拟稿回复 (/api/assistant/draft-reply) — 不得直接发帖
    h.llm.push(MockLlmReply::text("这组雨后老街夜景的构图很通透，感谢分享！"));
    let draft_reply = h
        .post(
            "/api/assistant/draft-reply",
            json!({
                "tid": THREAD_TID_NORMAL,
                "fid": FORUM_FID,
                "fname": FORUM_FNAME,
                "style": "helpful"
            }),
        )
        .await;
    assert_eq!(draft_reply.status, StatusCode::OK, "draft-reply failed: {}", draft_reply.raw);
    assert!(
        draft_reply.data()["draft"]
            .as_str()
            .unwrap()
            .contains("夜景")
    );
    assert_eq!(h.gateway.write_count(), 0, "draft-reply must never post directly");

    // 2. 规则模板列表 (/api/rules/templates)
    let templates = h.get("/api/rules/templates").await;
    assert!(!templates.data().as_array().unwrap().is_empty());

    let presets = h.get("/api/rules/presets").await;
    let first_preset = presets.data()[0].clone();

    // 3. 规则测试（run_model = true 触发真实 Mock LLM 复核）
    h.llm.push(MockLlmReply::text(
        json!({
            "violated": true,
            "category": "spam_ad",
            "confidence": 0.87,
            "suggested_action": "review",
            "reason": "内容存在兼职引流风险，建议人工复核"
        })
        .to_string(),
    ));
    let rule_test_llm = h
        .post(
            "/api/rules/test",
            json!({
                "preset_id": first_preset["id"],
                "preset_override": first_preset,
                "forum_name": FORUM_FNAME,
                "thread_title": "找帮手",
                "parent_content": null,
                "content": "加我领兼职任务表，日结",
                "author_name": "test_alt",
                "author_level": 1,
                "author_ip": "上海",
                "run_model": true
            }),
        )
        .await;
    assert_eq!(rule_test_llm.status, StatusCode::OK, "rule test llm failed: {}", rule_test_llm.raw);
    assert!(
        rule_test_llm.data()["verdict"].is_object(),
        "expected verdict object: {}",
        rule_test_llm.raw
    );

    // 4. 单条内容「验一下」就地透视 (/api/rules/inspect-item)
    h.llm.push(MockLlmReply::text(
        json!({
            "violated": false,
            "category": "clean",
            "confidence": 0.91,
            "suggested_action": "none",
            "reason": "属于正常摄影交流"
        })
        .to_string(),
    ));
    let inspect = h
        .post(
            "/api/rules/inspect-item",
            json!({
                "preset_id": first_preset["id"],
                "fid": FORUM_FID,
                "forum_name": FORUM_FNAME,
                "tid": THREAD_TID_NORMAL,
                "pid": null,
                "thread_title": "雨后的老街",
                "parent_content": null,
                "content": "试试这组三张夜景，参数在二楼",
                "content_type": "thread",
                "author_name": "luna",
                "author_level": 8,
                "author_ip": "上海",
                "run_model": true,
                "force_refresh": true
            }),
        )
        .await;
    assert_eq!(inspect.status, StatusCode::OK, "inspect-item failed: {}", inspect.raw);

    // 5. 策略回放 (/api/rules/replay-forum)
    h.llm.set_default(MockLlmReply::text(
        json!({
            "violated": false,
            "category": "clean",
            "confidence": 0.85,
            "suggested_action": "none",
            "reason": "回放验证正常"
        })
        .to_string(),
    ));
    let replay = h
        .post(
            "/api/rules/replay-forum",
            json!({
                "fid": FORUM_FID,
                "forum_name": FORUM_FNAME,
                "preset_override": first_preset,
                "baseline_preset_override": first_preset,
                "limit": 4,
                "run_model_for_changed": true,
                "items": []
            }),
        )
        .await;
    assert_eq!(replay.status, StatusCode::OK, "replay-forum failed: {}", replay.raw);
    assert_eq!(h.gateway.write_count(), 0, "replay-forum must be strictly read-only");

    // 6. 巡检状态 / 暂停 / 恢复 / 熔断复位
    assert_eq!(h.get("/api/patrol/status").await.status, StatusCode::OK);
    assert_eq!(h.post("/api/patrol/pause", json!({})).await.status, StatusCode::OK);
    assert_eq!(h.get("/api/patrol/state").await.data()["paused"], true);
    assert_eq!(h.post("/api/patrol/resume", json!({})).await.status, StatusCode::OK);
    assert_eq!(h.get("/api/patrol/state").await.data()["paused"], false);
    assert_eq!(
        h.post(&format!("/api/patrol/circuit-breaker/{FORUM_FID}/reset"), json!({}))
            .await
            .status,
        StatusCode::OK
    );
    h.assert_no_secrets_leaked();
}

// ---------------------------------------------------------------------------
// Test 16: 跨功能出站 LLM 隐私总验收（全链路零哨兵密钥泄漏）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn cross_feature_outbound_llm_privacy_zero_secret_leak_e2e() {
    let h = AllFeaturesHarness::start("privacy-sweep", true).await;
    h.llm.set_default(MockLlmReply::text(
        json!({
            "overall_hint": "low",
            "summary": "隐私总验收回复",
            "dimension_scores": [],
            "evidences": [],
            "exempted_notes": [],
            "drafts": [{
                "title": "隐私词条",
                "category": "slang",
                "primary_keywords": ["暗号测试"],
                "content": "说明",
                "rationale": "测试"
            }],
            "hit": false,
            "action": "pass",
            "confidence": 0.8,
            "reason": "隐私测试通过",
            "ai_summary": "正常"
        })
        .to_string(),
    ));
    h.llm.set_memory_extract_reply(
        json!([{ "category": "fact", "content": "用户在城市漫游吧担任值班吧务" }]).to_string(),
    );

    // 1. 聊天 + 自动记忆提取
    h.chat(None, "帮我检查一下本吧近期情况，我是城市漫游吧的值班吧务。").await;
    // 2. 侧写重建
    h.post("/api/assistant/profile/rebuild", json!({})).await;
    // 3. AI 起草分析口径
    h.post(
        &format!("/api/analysis/profiles/{FORUM_FID}/draft"),
        json!({ "instruction": "重点关注站外引流广告，保护正常讨论。" }),
    )
    .await;
    // 4. L2 深度查成分
    h.post(
        &format!("/api/analysis/users/{LUNA_PORTRAIT}/deep"),
        json!({ "fid": FORUM_FID, "force_refresh": true }),
    )
    .await;
    // 5. 教 AI 一句
    h.post(
        "/api/knowledge/teach",
        json!({ "fid": FORUM_FID, "instruction": "遇到暗号测试按广告提醒处理" }),
    )
    .await;
    // 6. AI 拟稿回复
    h.post(
        "/api/assistant/draft-reply",
        json!({ "tid": THREAD_TID_NORMAL, "fid": FORUM_FID, "fname": FORUM_FNAME, "style": "helpful" }),
    )
    .await;
    // 7. 规则测试 (run_model=true)
    let preset = h.get("/api/rules/presets").await.data()[0].clone();
    h.post(
        "/api/rules/test",
        json!({
            "preset_id": preset["id"],
            "preset_override": preset,
            "forum_name": FORUM_FNAME,
            "thread_title": "隐私测试",
            "parent_content": null,
            "content": "这是一条测试正文",
            "author_name": "luna",
            "author_level": 5,
            "author_ip": "上海",
            "run_model": true
        }),
    )
    .await;
    // 8. 就地透视 (run_model=true)
    h.post(
        "/api/rules/inspect-item",
        json!({
            "preset_id": preset["id"],
            "fid": FORUM_FID,
            "forum_name": FORUM_FNAME,
            "tid": THREAD_TID_NORMAL,
            "pid": null,
            "thread_title": "隐私测试",
            "parent_content": null,
            "content": "这是一条正常内容",
            "content_type": "thread",
            "author_name": "luna",
            "author_level": 5,
            "author_ip": "上海",
            "run_model": true,
            "force_refresh": true
        }),
    )
    .await;

    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        h.llm.chat_request_count() >= 7,
        "expected >= 7 outbound LLM calls across all AI features, got {}",
        h.llm.chat_request_count()
    );
    h.assert_no_secrets_leaked();
}
