use super::*;

#[tokio::test]
async fn wave10h_tool_catalog_and_executor_dispatch_100_percent_aligned() {
    let state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let executor = ServerAssistantExecutor::new(state);
    let catalog = tieba_prime_engine::tool_catalog();
    assert_eq!(catalog.len(), 113);
    assert!(catalog.iter().any(|spec| spec.name == "web_search"));
    assert!(catalog.iter().any(|spec| spec.name == "fetch_web_page"));

    for spec in &catalog {
        let res = executor.execute(&spec.name, json!({})).await;
        if let Err(err) = res {
            let msg = err.to_string();
            assert!(
                !msg.contains("未识别的工具动作"),
                "工具 `{}` 在 tool_catalog 中已注册但 ServerAssistantExecutor::dispatch 未实现：{msg}",
                spec.name
            );
        }
    }

    // 抽样验证几个新增只读工具在测试态下的真实闭环返回
    let packs = executor
        .execute("list_knowledge_packs", json!({}))
        .await
        .expect("list_knowledge_packs should succeed");
    assert_eq!(
        packs.output.get("packs").and_then(Value::as_array).map(Vec::len),
        Some(6)
    );

    let patrol = executor
        .execute("get_patrol_status", json!({}))
        .await
        .expect("get_patrol_status should succeed");
    assert!(patrol.output.get("paused").is_some());

    let draft = executor
        .execute(
            "teach_knowledge",
            json!({ "instruction": "在本吧说「老哥稳」是日常夸奖不算违规别误杀" }),
        )
        .await
        .expect("teach_knowledge should draft without writing");
    assert!(
        draft
            .output
            .get("drafts")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty())
    );
}

#[tokio::test]
async fn invoke_app_api_enforces_read_passthrough_write_confirm_readonly_lock_and_denylist() {
    let state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let executor = ServerAssistantExecutor::new(state.clone());

    // 1. discover_capabilities 正常检索
    let disc = executor
        .execute(
            "discover_capabilities",
            json!({ "query": "knowledge/sync", "limit": 10 }),
        )
        .await
        .expect("discover_capabilities should succeed");
    assert!(
        disc.output
            .get("returned")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            >= 4
    );

    // 2. 进程内 oneshot 真实调用只读接口
    let read_res = executor
        .execute(
            "invoke_app_api",
            json!({ "method": "GET", "path": "/api/knowledge/sync/status" }),
        )
        .await
        .expect("oneshot GET /api/knowledge/sync/status should succeed");
    assert_eq!(
        read_res.output.get("status").and_then(Value::as_u64),
        Some(200)
    );
    assert_eq!(
        read_res
            .output
            .pointer("/response/ok")
            .and_then(Value::as_bool),
        Some(true)
    );

    // 3. 黑名单接口执行层与策略层双拒绝
    let deny_policy = executor
        .resolve_dynamic_tool_policy(
            "invoke_app_api",
            &json!({ "method": "GET", "path": "/api/accounts" }),
        )
        .expect("should return policy");
    assert!(deny_policy.denied_reason.is_some());
    assert!(
        executor
            .execute(
                "invoke_app_api",
                json!({ "method": "GET", "path": "/api/accounts" }),
            )
            .await
            .is_err()
    );

    // 4. 通过编排器验证：写路由触发确认卡，只读总闸拦截写路由，黑名单被安全拒绝
    let orch = AssistantOrchestrator::new(state.confirm_store.clone());
    let config = AssistantConfig::default();

    // 4a. 写路由（force_confirm = true）即使 ModerationWrite = Direct 也必须弹确认卡
    let perms_direct = AssistantPermissions {
        moderation_write: PermissionPolicy::Direct,
        ..Default::default()
    };
    let llm_write = ScriptedLlm {
        responses: std::sync::Mutex::new(std::collections::VecDeque::from([
            LlmResponse {
                content: String::new(),
                thinking: None,
                thinking_signature: None,
                tool_calls: vec![tieba_prime_engine::LlmToolCall {
                    id: "tc-1".to_string(),
                    name: "invoke_app_api".to_string(),
                    arguments: json!({
                        "method": "POST",
                        "path": "/api/moderation/block",
                        "body": { "fid": 1, "target": "u1", "day": 1 }
                    }),
                }],
                usage: tieba_prime_engine::LlmUsage::default(),
                finish_reason: None,
            },
            LlmResponse {
                content: "已生成封禁确认卡".to_string(),
                thinking: None,
                thinking_signature: None,
                tool_calls: vec![],
                usage: tieba_prime_engine::LlmUsage::default(),
                finish_reason: None,
            },
        ])),
    };
    let req_write = AssistantChatRequest {
        session_id: Some("sess-write".to_string()),
        message: "封禁 u1".to_string(),
        context: None,
        images: vec![],
    };
    let resp_write = orch
        .chat_with_permissions_provider(
            &req_write,
            &config,
            &[],
            &[],
            &llm_write,
            &test_provider(),
            &executor,
            || perms_direct.clone(),
        )
        .await
        .expect("chat should succeed");
    assert_eq!(resp_write.confirm_cards.len(), 1);
    assert_eq!(resp_write.confirm_cards[0].action_name, "invoke_app_api");

    // 4b. 只读总闸开启时：写路由被禁用拦截，只读路由依然直通，黑名单直接拒绝
    let perms_ro = AssistantPermissions {
        read_only_lock: true,
        ..Default::default()
    };
    let llm_ro = ScriptedLlm {
        responses: std::sync::Mutex::new(std::collections::VecDeque::from([
            LlmResponse {
                content: String::new(),
                thinking: None,
                thinking_signature: None,
                tool_calls: vec![
                    tieba_prime_engine::LlmToolCall {
                        id: "tc-read".to_string(),
                        name: "invoke_app_api".to_string(),
                        arguments: json!({
                            "method": "GET",
                            "path": "/api/knowledge/sync/status"
                        }),
                    },
                    tieba_prime_engine::LlmToolCall {
                        id: "tc-write".to_string(),
                        name: "invoke_app_api".to_string(),
                        arguments: json!({
                            "method": "POST",
                            "path": "/api/moderation/block",
                            "body": { "fid": 1, "target": "u1", "day": 1 }
                        }),
                    },
                    tieba_prime_engine::LlmToolCall {
                        id: "tc-deny".to_string(),
                        name: "invoke_app_api".to_string(),
                        arguments: json!({
                            "method": "POST",
                            "path": "/api/assistant/chat",
                            "body": { "message": "递归" }
                        }),
                    },
                ],
                usage: tieba_prime_engine::LlmUsage::default(),
                finish_reason: None,
            },
            LlmResponse {
                content: "已查询状态并拦截写操作与黑名单路由".to_string(),
                thinking: None,
                thinking_signature: None,
                tool_calls: vec![],
                usage: tieba_prime_engine::LlmUsage::default(),
                finish_reason: None,
            },
        ])),
    };
    let req_ro = AssistantChatRequest {
        session_id: Some("sess-ro".to_string()),
        message: "查同步状态并封禁".to_string(),
        context: None,
        images: vec![],
    };
    let resp_ro = orch
        .chat_with_permissions_provider(
            &req_ro,
            &config,
            &[],
            &[],
            &llm_ro,
            &test_provider(),
            &executor,
            || perms_ro.clone(),
        )
        .await
        .expect("chat under read_only_lock should succeed");
    assert!(resp_ro.confirm_cards.is_empty());
    assert_eq!(resp_ro.tool_steps.len(), 3);
    assert!(resp_ro.tool_steps[0].ok, "只读接口在只读模式下应直通执行");
    assert!(!resp_ro.tool_steps[1].ok, "写接口在只读模式下必须被拦截");
    assert!(!resp_ro.tool_steps[2].ok, "黑名单接口必须被安全拒绝");
}

#[tokio::test]
async fn wave115_block_all_denied_by_test_guard_returns_403_and_posts_dossier_share_cache() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tieba_prime_tieba::{FixtureTiebaClient, TestWriteGuard, TiebaError, TiebaGateway};

    struct Wave115ServerGateway {
        inner: FixtureTiebaClient,
        user_posts_calls: AtomicUsize,
        guard_reject_block: bool,
    }

    #[async_trait::async_trait]
    impl TiebaGateway for Wave115ServerGateway {
        async fn qr_login_start(&self) -> tieba_prime_tieba::Result<QrLoginSession> {
            self.inner.qr_login_start().await
        }
        async fn qr_login_poll(&self, sign: &str) -> tieba_prime_tieba::Result<QrLoginPoll> {
            self.inner.qr_login_poll(sign).await
        }
        async fn get_self_info(
            &self,
            bduss: &str,
            stoken: Option<&str>,
        ) -> tieba_prime_tieba::Result<tieba_prime_tieba::SelfInfo> {
            self.inner.get_self_info(bduss, stoken).await
        }
        async fn get_follow_forums(
            &self,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<Vec<Forum>> {
            self.inner.get_follow_forums(bduss).await
        }
        async fn resolve_forum(
            &self,
            fname: &str,
            bduss: &str,
            stoken: Option<&str>,
        ) -> tieba_prime_tieba::Result<Forum> {
            self.inner.resolve_forum(fname, bduss, stoken).await
        }
        async fn get_forum_detail(
            &self,
            fid: i64,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<Forum> {
            self.inner.get_forum_detail(fid, bduss).await
        }
        async fn get_bawu_info(
            &self,
            fid: i64,
        ) -> tieba_prime_tieba::Result<Vec<tieba_prime_tieba::BawuMember>> {
            self.inner.get_bawu_info(fid).await
        }
        async fn get_threads(
            &self,
            fid: i64,
            fname: &str,
            page: u32,
            sort: i32,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<Page<ThreadSummary>> {
            self.inner.get_threads(fid, fname, page, sort, bduss).await
        }
        async fn get_posts(
            &self,
            tid: i64,
            page: u32,
            lz_only: bool,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<ThreadDetail> {
            self.inner.get_posts(tid, page, lz_only, bduss).await
        }
        async fn get_comments(
            &self,
            tid: i64,
            pid: i64,
            page: u32,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<Page<CommentItem>> {
            self.inner.get_comments(tid, pid, page, bduss).await
        }
        async fn resolve_user(
            &self,
            query: &str,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<UserCard> {
            self.inner.resolve_user(query, bduss).await
        }
        async fn get_user_posts(
            &self,
            portrait_or_uid: &str,
            page: u32,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<Vec<ContentSnapshot>> {
            self.user_posts_calls.fetch_add(1, Ordering::SeqCst);
            self.inner.get_user_posts(portrait_or_uid, page, bduss).await
        }
        async fn block(
            &self,
            bduss: &str,
            fid: i64,
            fname: &str,
            portrait: &str,
            day: u32,
            reason: &str,
            flag_mode: LoopBanFlagMode,
        ) -> tieba_prime_tieba::Result<()> {
            if self.guard_reject_block {
                return Err(TiebaError::Guard(
                    tieba_prime_tieba::TestGuardError::ForumNotAllowed(fid),
                ));
            }
            self.inner
                .block(bduss, fid, fname, portrait, day, reason, flag_mode)
                .await
        }
        async fn unblock(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            user_id: i64,
            portrait: &str,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner
                .unblock(bduss, stoken, fid, user_id, portrait)
                .await
        }
        async fn get_blocks(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            page: u32,
        ) -> tieba_prime_tieba::Result<Vec<BanListEntry>> {
            self.inner.get_blocks(bduss, stoken, fid, page).await
        }
        async fn del_thread(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            tid: i64,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner.del_thread(bduss, stoken, fid, tid).await
        }
        async fn del_post(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            tid: i64,
            pid: i64,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner.del_post(bduss, stoken, fid, tid, pid).await
        }
        async fn recover_thread(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            tid: i64,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner.recover_thread(bduss, stoken, fid, tid).await
        }
        async fn recover_post(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            tid: i64,
            pid: i64,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner.recover_post(bduss, stoken, fid, tid, pid).await
        }
        async fn get_unblock_appeals(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            page: u32,
        ) -> tieba_prime_tieba::Result<Vec<UnblockAppeal>> {
            self.inner.get_unblock_appeals(bduss, stoken, fid, page).await
        }
        async fn handle_unblock_appeals(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            appeal_ids: &[i64],
            refuse: bool,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner
                .handle_unblock_appeals(bduss, stoken, fid, appeal_ids, refuse)
                .await
        }
        async fn get_bawu_postlogs(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            page: u32,
        ) -> tieba_prime_tieba::Result<Vec<BawuLogItem>> {
            self.inner.get_bawu_postlogs(bduss, stoken, fid, page).await
        }
        async fn get_bawu_userlogs(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            page: u32,
        ) -> tieba_prime_tieba::Result<Vec<BawuLogItem>> {
            self.inner.get_bawu_userlogs(bduss, stoken, fid, page).await
        }
    }

    let gw = Arc::new(Wave115ServerGateway {
        inner: FixtureTiebaClient::with_guard(TestWriteGuard::default()),
        user_posts_calls: AtomicUsize::new(0),
        guard_reject_block: true,
    });
    let mut state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let cached = Arc::new(tieba_prime_tieba::CachedTiebaGateway::new(gw.clone()));
    state.read_cache = cached.clone();
    state.tieba = cached;

    // 1) 当所有目标/贴吧均被测试护栏拒绝时，execute_block_request 必须返回可映射为 HTTP 403 的错误
    let err = state
        .execute_block_request(
            &BlockRequest {
                account_id: None,
                fids: vec![1001],
                target: "tb.1.luna".into(),
                day: 1,
                reason: "test".into(),
                also_add_loop_ban: Some(false),
                loop_interval_hours: None,
                flag_mode: None,
            },
            "user",
        )
        .await
        .expect_err("all-denied TestWriteGuard block must error instead of 200");
    let api_err = crate::routes::ApiError::from(err);
    assert_eq!(api_err.status, axum::http::StatusCode::FORBIDDEN);

    // 2) user_posts(page=1) 与 user_dossier 共用同一份 60s TTL 发言缓存（按不同入口标识仍只发一次上游请求）
    let _ = state
        .build_user_posts_page("tb.1.luna?t=12345", 1, 20)
        .await
        .unwrap();
    assert_eq!(gw.user_posts_calls.load(Ordering::SeqCst), 1);
    let _ = state.build_user_dossier("tb.1.luna").await.unwrap();
    assert_eq!(
        gw.user_posts_calls.load(Ordering::SeqCst),
        1,
        "打开主页动态后再点查成分必须复用同一份第 1 页历史发言缓存，不得发两次请求"
    );
    // 复开查成分直接命中 60s user_dossier_cache
    let _ = state.build_user_dossier("tb.1.luna").await.unwrap();
    assert_eq!(gw.user_posts_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn get_forum_threads_resolves_unfollowed_fid_instead_of_sending_empty_kw() {
    let mut state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .expect("init fixture state");
    let gw = Arc::new(DetailOnlyGateway {
        inner: FixtureTiebaClient::default(),
        detail_calls: AtomicUsize::new(0),
        follow_calls: AtomicUsize::new(0),
        detail_name: "马克思主义理论研究",
    });
    state.tieba = gw.clone();
    let exec = ServerAssistantExecutor::new(state);
    let res = exec
        .execute("get_forum_threads", json!({ "fid": 28188684, "page": 1 }))
        .await
        .expect("unfollowed forum fid should resolve fname via get_forum_detail");
    assert!(
        res.summary.contains("马克思主义理论研究吧"),
        "expected resolved forum name in summary, got: {}",
        res.summary
    );
    assert_eq!(
        res.output["items"][0]["fname"].as_str(),
        Some("马克思主义理论研究")
    );
    assert!(gw.detail_calls.load(Ordering::SeqCst) >= 1);
}
