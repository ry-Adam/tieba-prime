//! 集成测试公用：可编排的贴吧网关、可计数的模型、空库真实模式服务
#![allow(dead_code)]

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use reqwest::{Client, Method, StatusCode, header::HeaderMap};
use serde_json::{Value, json};
use tieba_prime::{AppState, ServerConfig, build_router};
use tieba_prime_domain::*;
use tieba_prime_engine::{
    EngineError, LlmClient, LlmMessage, LlmResponse, LlmStreamChunk, LlmToolCall, LlmToolDef,
    LlmUsage, ResolvedProvider,
};
use tieba_prime_tieba::{
    BawuMember, CachedTiebaGateway, FixtureTiebaClient, ModeratorCheck, Page, QrLoginPoll,
    SelfInfo, TiebaError, TiebaGateway,
};

pub const TOKEN: &str = "round3-local-token";
pub const MASTER_KEY: &str = "round3-integration-master-key-0123456789";

type Res<T> = std::result::Result<T, TiebaError>;

/// 以离线样本为底，可单独打开各种故障并记录调用
#[derive(Default)]
pub struct ScriptedGateway {
    pub inner: FixtureTiebaClient,
    pub fail_role_checks: AtomicBool,
    pub fail_follow_list: AtomicBool,
    pub fail_block_portraits: Mutex<HashSet<String>>,
    pub blocked: Mutex<Vec<String>>,
    pub message_error: Mutex<Option<TiebaError>>,
    pub message_calls: Mutex<Vec<String>>,
    pub appeal_calls: AtomicUsize,
    pub bduss_seen: Mutex<HashSet<String>>,
    /// 该凭据对应的账号不在任何吧务名单中
    pub plain_bduss: Mutex<HashSet<String>>,
}

impl ScriptedGateway {
    fn message(&self, b: &str) -> Res<()> {
        self.message_calls.lock().unwrap().push(b.to_string());
        match self.message_error.lock().unwrap().clone() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
    fn saw(&self, b: &str) {
        self.bduss_seen.lock().unwrap().insert(b.to_string());
    }
    pub fn block_count(&self) -> usize {
        self.blocked.lock().unwrap().len()
    }
}

macro_rules! delegate_gateway {
    ({ $($extra:tt)* } $($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        #[async_trait]
        impl TiebaGateway for ScriptedGateway {
            $($extra)*
            $(async fn $name(&self, $($arg: $ty),*) -> Res<$ret> {
                self.inner.$name($($arg),*).await
            })*
        }
    };
}

delegate_gateway! {
    {
        async fn get_self_info(&self, b: &str, s: Option<&str>) -> Res<SelfInfo> {
            let alt = self.plain_bduss.lock().unwrap().contains(b);
            self.inner.get_self_info(if alt { "alt" } else { "fixture-bduss" }, s).await
        }
        async fn get_follow_forums(&self, b: &str) -> Res<Vec<Forum>> {
            self.saw(b);
            if self.fail_follow_list.load(Ordering::SeqCst) {
                return Err(TiebaError::Network("连接超时"));
            }
            // 与真实接口一致：关注列表本身不带吧务身份
            let mut list = self.inner.get_follow_forums(b).await?;
            for f in &mut list {
                f.bawu_role = BawuRole::None;
                f.mod_check_status = ModCheckStatus::Unknown;
            }
            Ok(list)
        }
        async fn get_bawu_info(&self, fid: i64) -> Res<Vec<BawuMember>> {
            if self.fail_role_checks.load(Ordering::SeqCst) {
                return Err(TiebaError::Network("连接超时"));
            }
            self.inner.get_bawu_info(fid).await
        }
        async fn get_unblock_appeals(
            &self,
            b: &str,
            s: Option<&str>,
            fid: i64,
            page: u32,
        ) -> Res<Vec<UnblockAppeal>> {
            self.appeal_calls.fetch_add(1, Ordering::SeqCst);
            self.inner.get_unblock_appeals(b, s, fid, page).await
        }
        async fn resolve_forum_checked(&self, n: &str, b: &str, s: Option<&str>) -> Res<(Forum, ModeratorCheck)> {
            self.saw(b);
            let mut forum = self.inner.resolve_forum(n, b, s).await?;
            let check = if b.is_empty() {
                ModeratorCheck::Confirmed(BawuRole::None)
            } else {
                let me = self.get_self_info(b, s).await?;
                self.check_moderator(forum.fid, me.user_id, &me.portrait).await
            };
            forum.bawu_role = check.confirmed_role().unwrap_or(BawuRole::None);
            Ok((forum, check))
        }
        async fn get_threads(&self, f: i64, n: &str, p: u32, s: i32, b: &str) -> Res<Page<ThreadSummary>> {
            self.saw(b);
            self.inner.get_threads(f, n, p, s, b).await
        }
        async fn get_posts(&self, t: i64, p: u32, l: bool, b: &str) -> Res<ThreadDetail> {
            self.saw(b);
            self.inner.get_posts(t, p, l, b).await
        }
        async fn block(&self, b: &str, f: i64, n: &str, p: &str, d: u32, r: &str, m: LoopBanFlagMode) -> Res<()> {
            self.blocked.lock().unwrap().push(p.to_string());
            if self.fail_block_portraits.lock().unwrap().contains(p) {
                return Err(TiebaError::Network("连接超时"));
            }
            self.inner.block(b, f, n, p, d, r, m).await
        }
        async fn get_message_unread(&self, b: &str, r: bool) -> Res<MessageUnreadSummary> {
            self.message(b)?;
            self.inner.get_message_unread("fixture-bduss", r).await
        }
        async fn get_reply_me(&self, b: &str, p: u32, r: bool) -> Res<TiebaMessagePage> {
            self.message(b)?;
            self.inner.get_reply_me("fixture-bduss", p, r).await
        }
        async fn get_at_me(&self, b: &str, p: u32, r: bool) -> Res<TiebaMessagePage> {
            self.message(b)?;
            self.inner.get_at_me("fixture-bduss", p, r).await
        }
    }
    qr_login_start() -> QrLoginSession;
    qr_login_poll(sign: &str) -> QrLoginPoll;
    resolve_forum(n: &str, b: &str, s: Option<&str>) -> Forum;
    get_comments(t: i64, pid: i64, p: u32, b: &str) -> Page<CommentItem>;
    resolve_user(q: &str, b: &str) -> UserCard;
    get_user_posts(q: &str, p: u32, b: &str) -> Vec<ContentSnapshot>;
    unblock(b: &str, s: Option<&str>, f: i64, u: i64, p: &str) -> ();
    get_blocks(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BanListEntry>;
    del_thread(b: &str, s: Option<&str>, f: i64, t: i64) -> ();
    del_post(b: &str, s: Option<&str>, f: i64, t: i64, p: i64) -> ();
    recover_thread(b: &str, s: Option<&str>, f: i64, t: i64) -> ();
    recover_post(b: &str, s: Option<&str>, f: i64, t: i64, p: i64) -> ();
    handle_unblock_appeals(b: &str, s: Option<&str>, f: i64, a: &[i64], r: bool) -> ();
    get_bawu_postlogs(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BawuLogItem>;
    get_bawu_userlogs(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BawuLogItem>;
    search_users(q: &str, b: &str) -> Vec<UserSearchItem>;
    get_user_follows(uid: i64, p: u32, b: Option<&str>) -> Page<UserSearchItem>;
    get_user_fans(uid: i64, p: u32, b: Option<&str>) -> Page<UserSearchItem>;
    follow_user(b: &str, portrait: &str, follow: bool) -> ();
    get_official_notices(b: &str, s: Option<&str>) -> OfficialNoticesPage;
}

/// 固定返回「违规」结论的模型：记录提示词、统计并发，遇到指定文字时报错
#[derive(Default)]
pub struct CountingLlm {
    pub calls: AtomicUsize,
    in_flight: AtomicUsize,
    pub peak: AtomicUsize,
    pub prompts: Mutex<Vec<String>>,
    pub fail_when_contains: Mutex<Option<String>>,
}

#[async_trait]
impl LlmClient for CountingLlm {
    async fn complete(
        &self,
        _: &ResolvedProvider,
        messages: &[LlmMessage],
        _: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(15)).await;
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        let prompt = messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let fail = self
            .fail_when_contains
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|needle| prompt.contains(needle));
        self.prompts.lock().unwrap().push(prompt);
        if fail {
            return Err(EngineError::Llm("测试故障".to_string()));
        }
        Ok(text_response(
            r#"{"violated":true,"category":"spam_ad","confidence":0.97,"suggested_action":"delete","reason":"测试结论"}"#,
        ))
    }
    async fn stream_complete(
        &self,
        _: &ResolvedProvider,
        _: &[LlmMessage],
        _: &[LlmToolDef],
    ) -> Result<
        futures_util::stream::BoxStream<'static, Result<LlmStreamChunk, EngineError>>,
        EngineError,
    > {
        Err(EngineError::Llm("测试不使用流式".to_string()))
    }
}

pub fn text_response(content: &str) -> LlmResponse {
    LlmResponse {
        content: content.to_string(),
        thinking: None,
        thinking_signature: None,
        tool_calls: Vec::new(),
        usage: LlmUsage {
            prompt_tokens: 80,
            completion_tokens: 20,
            total_tokens: 100,
            cached_input_tokens: 0,
            cache_creation_tokens: 0,
        },
        finish_reason: Some("stop".to_string()),
    }
}

/// 首轮发起一次工具调用，之后只做文字收尾；`reset` 后可再次触发
pub struct ToolCallLlm {
    pub armed: AtomicBool,
    pub name: Mutex<String>,
    pub args: Mutex<Value>,
}

#[async_trait]
impl LlmClient for ToolCallLlm {
    async fn complete(
        &self,
        _: &ResolvedProvider,
        _: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        let mut resp = text_response("已处理。");
        // 对话后的后台记忆提取不带工具，不能让它抢走预设的工具调用
        if !tools.is_empty() && self.armed.swap(false, Ordering::SeqCst) {
            resp.content.clear();
            resp.finish_reason = Some("tool_calls".to_string());
            resp.tool_calls = vec![LlmToolCall {
                id: uuid::Uuid::new_v4().to_string(),
                name: self.name.lock().unwrap().clone(),
                arguments: self.args.lock().unwrap().clone(),
            }];
        }
        Ok(resp)
    }
    async fn stream_complete(
        &self,
        _: &ResolvedProvider,
        _: &[LlmMessage],
        _: &[LlmToolDef],
    ) -> Result<
        futures_util::stream::BoxStream<'static, Result<LlmStreamChunk, EngineError>>,
        EngineError,
    > {
        Err(EngineError::Llm("测试不使用流式".to_string()))
    }
}

pub fn config(database_url: &str, fixture_mode: bool, token: Option<&str>) -> ServerConfig {
    ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: database_url.to_string(),
        mode: "desktop".to_string(),
        local_token: token.map(str::to_string),
        admin_password: None,
        master_key: MASTER_KEY.to_string(),
        fixture_mode,
    }
}

pub fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tp-{tag}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Reply {
    #[track_caller]
    pub fn data(&self) -> &Value {
        assert_eq!(self.status, StatusCode::OK, "{}", self.body);
        assert_eq!(self.body["ok"], true, "{}", self.body);
        &self.body["data"]
    }
}

pub struct TestApp {
    pub base: String,
    pub state: AppState,
    pub gateway: Arc<ScriptedGateway>,
    client: Client,
    token: Option<String>,
}

impl TestApp {
    /// 真实模式 + 空库：不含任何演示数据，贴吧请求全部落到可编排网关
    pub async fn empty() -> Self {
        Self::start(config("sqlite::memory:", false, Some(TOKEN)), |_| {}).await
    }

    pub async fn start(cfg: ServerConfig, tweak: impl FnOnce(&mut AppState)) -> Self {
        let token = cfg.local_token.clone();
        let mut state = AppState::init(cfg).await.unwrap();
        let gateway = Arc::new(ScriptedGateway::default());
        let cached = Arc::new(CachedTiebaGateway::new(gateway.clone()));
        state.read_cache = cached.clone();
        state.tieba = cached;
        tweak(&mut state);
        let app = build_router(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            base,
            state,
            gateway,
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .unwrap(),
            token,
        }
    }

    pub async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Reply {
        self.send_as(method, path, body, self.token.as_deref()).await
    }

    pub async fn send_as(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
    ) -> Reply {
        let mut req = self.client.request(method, format!("{}{path}", self.base));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let (status, headers) = (resp.status(), resp.headers().clone());
        let text = resp.text().await.unwrap();
        Reply {
            status,
            headers,
            body: serde_json::from_str(&text).unwrap_or(Value::String(text)),
        }
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.send(Method::GET, path, None).await
    }
    pub async fn post(&self, path: &str, body: Value) -> Reply {
        self.send(Method::POST, path, Some(body)).await
    }
    pub async fn login(&self, bduss: &str) -> String {
        let id = self
            .post("/api/accounts", json!({ "bduss": bduss }))
            .await
            .data()["id"]
            .as_str()
            .unwrap()
            .to_string();
        // Round 7 登录立即返回，后台异步同步贴吧；测试辅助函数在此等待本次后台同步完成。
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while !self.state.sync_in_flight.is_idle(&id) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        id
    }
    pub async fn forum(&self, fid: i64) -> Value {
        self.get("/api/forums")
            .await
            .data()
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["fid"] == fid)
            .cloned()
            .unwrap_or(Value::Null)
    }
}

pub async fn add_model(state: &AppState) {
    let provider = ModelProvider {
        id: "mock-llm".to_string(),
        name: "测试模型".to_string(),
        protocol: ModelProtocol::OpenAiCompat,
        base_url: "http://127.0.0.1:9/v1".to_string(),
        model_name: "mock-1".to_string(),
        has_api_key: true,
        extra_headers: Vec::new(),
        supports_vision: false,
        supports_tools: true,
        thinking_effort: Default::default(),
        max_tokens: 1024,
        temperature: 0.2,
        timeout_secs: 5,
        enabled: true,
        updated_at: chrono::Utc::now(),
    };
    state
        .store
        .upsert_model_provider(&provider, Some("test-only"))
        .await
        .unwrap();
}
