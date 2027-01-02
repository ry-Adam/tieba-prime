use super::*;
use async_trait::async_trait;
use std::sync::atomic::{AtomicUsize, Ordering};
use tieba_prime_tieba::{BawuMember, Page, QrLoginPoll, SelfInfo};

struct DetailOnlyGateway {
    inner: FixtureTiebaClient,
    detail_calls: AtomicUsize,
    follow_calls: AtomicUsize,
    detail_name: &'static str,
}

#[async_trait]
impl TiebaGateway for DetailOnlyGateway {
    async fn get_self_info(
        &self,
        b: &str,
        s: Option<&str>,
    ) -> tieba_prime_tieba::Result<SelfInfo> {
        self.inner.get_self_info(b, s).await
    }
    async fn qr_login_start(&self) -> tieba_prime_tieba::Result<QrLoginSession> {
        self.inner.qr_login_start().await
    }
    async fn qr_login_poll(&self, sign: &str) -> tieba_prime_tieba::Result<QrLoginPoll> {
        self.inner.qr_login_poll(sign).await
    }
    async fn resolve_forum(
        &self,
        fname: &str,
        b: &str,
        s: Option<&str>,
    ) -> tieba_prime_tieba::Result<Forum> {
        self.inner.resolve_forum(fname, b, s).await
    }
    async fn get_forum_detail(
        &self,
        fid: i64,
        _bduss: &str,
    ) -> tieba_prime_tieba::Result<Forum> {
        self.detail_calls.fetch_add(1, Ordering::SeqCst);
        Ok(Forum {
            fid,
            fname: self.detail_name.to_string(),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 3,
            post_num: 5,
            thread_num: 0,
            nav_tabs: Vec::new(),
            bawu_role: BawuRole::None,
            mod_check_status: ModCheckStatus::Unknown,
            managed_by_account_id: None,
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: Utc::now(),
        })
    }
    async fn get_follow_forums(&self, _b: &str) -> tieba_prime_tieba::Result<Vec<Forum>> {
        self.follow_calls.fetch_add(1, Ordering::SeqCst);
        Ok(vec![])
    }
    async fn get_bawu_info(&self, fid: i64) -> tieba_prime_tieba::Result<Vec<BawuMember>> {
        self.inner.get_bawu_info(fid).await
    }
    async fn get_threads(
        &self,
        fid: i64,
        fname: &str,
        page: u32,
        sort: i32,
        b: &str,
    ) -> tieba_prime_tieba::Result<Page<ThreadSummary>> {
        let _ = (page, sort, b);
        // 模拟百度行为：占位名 fid_xxx 返回空列表，真实吧名返回帖子
        if fname.starts_with("fid_") {
            return Ok(Page {
                items: Vec::new(),
                has_more: false,
            });
        }
        Ok(Page {
            items: vec![ThreadSummary {
                tid: 9001,
                fid,
                fname: fname.to_string(),
                title: "未关注吧帖子".to_string(),
                snippet: String::new(),
                author: AuthorBrief {
                    portrait: "tb.1.u".to_string(),
                    user_id: 1,
                    tieba_uid: 10,
                    user_name: "u".to_string(),
                    nick_name: "u".to_string(),
                    avatar_url: String::new(),
                    level: 1,
                    ip_location: String::new(),
                    is_bawu: false,
                    local_note: None,
                },
                reply_num: 0,
                view_num: 0,
                agree_num: 0,
                create_time: 0,
                last_time: 0,
                is_top: false,
                is_good: false,
                is_ad: false,
                images: Vec::new(),
                badges: Vec::new(),
                display_mode: DisplayMode::Normal,
            }],
            has_more: false,
        })
    }
    async fn get_posts(
        &self,
        tid: i64,
        page: u32,
        lz: bool,
        b: &str,
    ) -> tieba_prime_tieba::Result<ThreadDetail> {
        self.inner.get_posts(tid, page, lz, b).await
    }
    async fn get_comments(
        &self,
        tid: i64,
        pid: i64,
        page: u32,
        b: &str,
    ) -> tieba_prime_tieba::Result<Page<CommentItem>> {
        self.inner.get_comments(tid, pid, page, b).await
    }
    async fn resolve_user(
        &self,
        query: &str,
        b: &str,
    ) -> tieba_prime_tieba::Result<UserCard> {
        self.inner.resolve_user(query, b).await
    }
    async fn get_user_posts(
        &self,
        portrait: &str,
        page: u32,
        b: &str,
    ) -> tieba_prime_tieba::Result<Vec<ContentSnapshot>> {
        self.inner.get_user_posts(portrait, page, b).await
    }
    async fn block(
        &self,
        b: &str,
        fid: i64,
        fname: &str,
        portrait: &str,
        day: u32,
        reason: &str,
        flag: LoopBanFlagMode,
    ) -> tieba_prime_tieba::Result<()> {
        self.inner
            .block(b, fid, fname, portrait, day, reason, flag)
            .await
    }
    async fn unblock(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        uid: i64,
        portrait: &str,
    ) -> tieba_prime_tieba::Result<()> {
        self.inner.unblock(b, s, fid, uid, portrait).await
    }
    async fn get_blocks(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        page: u32,
    ) -> tieba_prime_tieba::Result<Vec<BanListEntry>> {
        self.inner.get_blocks(b, s, fid, page).await
    }
    async fn del_thread(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> tieba_prime_tieba::Result<()> {
        self.inner.del_thread(b, s, fid, tid).await
    }
    async fn del_post(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> tieba_prime_tieba::Result<()> {
        self.inner.del_post(b, s, fid, tid, pid).await
    }
    async fn recover_thread(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> tieba_prime_tieba::Result<()> {
        self.inner.recover_thread(b, s, fid, tid).await
    }
    async fn recover_post(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> tieba_prime_tieba::Result<()> {
        self.inner.recover_post(b, s, fid, tid, pid).await
    }
    async fn get_unblock_appeals(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        page: u32,
    ) -> tieba_prime_tieba::Result<Vec<UnblockAppeal>> {
        self.inner.get_unblock_appeals(b, s, fid, page).await
    }
    async fn handle_unblock_appeals(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        ids: &[i64],
        refuse: bool,
    ) -> tieba_prime_tieba::Result<()> {
        self.inner
            .handle_unblock_appeals(b, s, fid, ids, refuse)
            .await
    }
    async fn get_bawu_postlogs(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        page: u32,
    ) -> tieba_prime_tieba::Result<Vec<BawuLogItem>> {
        self.inner.get_bawu_postlogs(b, s, fid, page).await
    }
    async fn get_bawu_userlogs(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        page: u32,
    ) -> tieba_prime_tieba::Result<Vec<BawuLogItem>> {
        self.inner.get_bawu_userlogs(b, s, fid, page).await
    }
}

#[tokio::test]
async fn unobserved_forum_resolves_real_fname_via_detail_and_fetches_threads() {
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
        detail_name: "城市漫游",
    });
    state.tieba = gw.clone();

    // 本地库无该吧、关注列表为空，仅 fid 也能通过 getforumdetail 解析真实吧名
    let forum = state.resolve_forum_by_fid(424242, "real-bduss", None).await;
    assert_eq!(forum.fname, "城市漫游");
    assert_eq!(gw.detail_calls.load(Ordering::SeqCst), 1);
    assert_eq!(gw.follow_calls.load(Ordering::SeqCst), 0);

    let page = state
        .tieba
        .get_threads(424242, &forum.fname, 1, 0, "real-bduss")
        .await
        .expect("threads of unobserved forum");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].fname, "城市漫游");
}

pub(super) struct ScriptedLlm {
    pub(super) responses: std::sync::Mutex<std::collections::VecDeque<LlmResponse>>,
}

#[async_trait]
impl LlmClient for ScriptedLlm {
    async fn complete(
        &self,
        _provider: &ResolvedProvider,
        _messages: &[LlmMessage],
        _tools: &[LlmToolDef],
    ) -> std::result::Result<LlmResponse, EngineError> {
        let next = self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(LlmResponse {
                content: "完成".to_string(),
                thinking: None,
                thinking_signature: None,
                tool_calls: vec![],
                usage: tieba_prime_engine::LlmUsage::default(),
                finish_reason: None,
            });
        Ok(next)
    }

    async fn stream_complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> std::result::Result<
        std::pin::Pin<
            Box<
                dyn futures_util::Stream<
                        Item = std::result::Result<LlmStreamChunk, EngineError>,
                    > + Send,
            >,
        >,
        EngineError,
    > {
        let resp = self.complete(provider, messages, tools).await?;
        Ok(Box::pin(futures_util::stream::once(async move {
            Ok(LlmStreamChunk {
                delta_content: Some(resp.content),
                delta_thinking: None,
                thinking_signature: None,
                tool_calls: resp.tool_calls,
                done: true,
                usage: Some(resp.usage),
            })
        })))
    }
}

pub(super) fn test_provider() -> ResolvedProvider {
    ResolvedProvider {
        provider: ModelProvider {
            id: "test-p".to_string(),
            name: "测试模型".to_string(),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: "https://example.invalid/v1".to_string(),
            model_name: "test-model".to_string(),
            has_api_key: true,
            extra_headers: vec![],
            supports_vision: false,
            supports_tools: true,
            thinking_effort: ThinkingEffort::default(),
            max_tokens: 1024,
            temperature: 0.2,
            timeout_secs: 30,
            enabled: true,
            updated_at: Utc::now(),
        },
        secret_key: Some("sk-test".to_string()),
        sampling_overrides: None,
    }
}

#[test]
fn looks_like_truncated_snippet_detects_ellipsis_and_long_text() {
    assert!(!looks_like_truncated_snippet(""));
    assert!(!looks_like_truncated_snippet("   "));
    assert!(!looks_like_truncated_snippet("简短测试标题内容"));
    assert!(looks_like_truncated_snippet("前文摘要被截断..."));
    assert!(looks_like_truncated_snippet("前文摘要被截断…"));
    assert!(looks_like_truncated_snippet(&"字".repeat(45)));
    assert!(!looks_like_truncated_snippet(&"字".repeat(44)));
}

#[test]
fn get_user_profile_tool_payload_isolates_operator_role_sorts_follows_and_formats_cst_time() {
    let utc_ts = chrono::DateTime::parse_from_rfc3339("2026-12-30T04:21:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let card = UserCard {
        portrait: "tb.1.target".to_string(),
        user_id: 42,
        tieba_uid: 100042,
        user_name: "target_user".to_string(),
        nick_name: "目标路人".to_string(),
        avatar_url: String::new(),
        tb_age: "5.2".to_string(),
        ip_location: "日本".to_string(),
        intro: String::new(),
        post_num: 120,
        fan_num: 5,
        follow_num: 10,
        like_forum_num: 3,
        total_agree_num: 80,
        is_followed: false,
        sex: 0,
        is_svip: false,
        is_hide_posts: false,
        managed_forum_statuses: vec![UserForumStatus {
            fid: 9001,
            fname: "小王避难所".to_string(),
            bawu_account_id: "op_acc".to_string(),
            bawu_role: BawuRole::Admin,
            max_block_days: 10,
            is_target_bawu: false,
            is_blocked: false,
            block_days_left: None,
            block_total_days: None,
            block_end_time: None,
            block_remaining_secs: None,
            loop_ban_task_id: None,
            is_whitelisted: false,
        }],
        local_note: None,
        recent_posts: vec![ContentSnapshot {
            id: "snap_1".to_string(),
            fid: 10,
            fname: "摄影".to_string(),
            tid: 100,
            pid: Some(200),
            cid: None,
            floor: Some(2),
            portrait: "tb.1.target".to_string(),
            author_name: "目标路人".to_string(),
            title: "午饭晒图".to_string(),
            content: "中午好".to_string(),
            images: vec![],
            source: "live".to_string(),
            created_at: utc_ts,
        }],
        local_snapshots: vec![],
    };
    let follows = vec![
        UserForumFootprint {
            fid: 1,
            fname: "a_潜水吧".to_string(),
            avatar_url: String::new(),
            is_follow: Some(true),
            level: 2,
            level_name: "路过".to_string(),
            post_count: 1,
            sign_days: Some(3),
            bawu_role: BawuRole::None,
            sources: vec![FootprintSource::PublicFollow],
            last_active_at: None,
        },
        UserForumFootprint {
            fid: 2,
            fname: "z_核心常驻吧".to_string(),
            avatar_url: String::new(),
            is_follow: Some(true),
            level: 12,
            level_name: "资深".to_string(),
            post_count: 200,
            sign_days: Some(500),
            bawu_role: BawuRole::None,
            sources: vec![FootprintSource::PublicFollow],
            last_active_at: None,
        },
        UserForumFootprint {
            fid: 3,
            fname: "m_中级活跃吧".to_string(),
            avatar_url: String::new(),
            is_follow: Some(true),
            level: 12,
            level_name: "资深".to_string(),
            post_count: 50,
            sign_days: Some(120),
            bawu_role: BawuRole::Manager,
            sources: vec![FootprintSource::PublicFollow],
            last_active_at: None,
        },
    ];

    let payload = build_user_profile_tool_payload(&card, &follows);
    let serialized = payload.to_string();
    assert!(
        !serialized.contains("\"bawu_role\""),
        "LLM payload must not expose ambiguous bawu_role key: {serialized}"
    );
    assert!(
        !serialized.contains("04:21:00Z"),
        "LLM payload must not expose raw UTC Z timestamps: {serialized}"
    );

    let target_bawu = payload["target_user"]["target_user_bawu_forums"]
        .as_array()
        .unwrap();
    assert_eq!(target_bawu.len(), 1);
    assert_eq!(target_bawu[0]["fname"], "m_中级活跃吧");

    let op_check = &payload["operator_managed_forum_checks"];
    assert!(op_check["note"].as_str().unwrap().contains("当前登录操作者"));
    assert_eq!(op_check["forums"][0]["operator_role"], "admin");
    assert_eq!(op_check["forums"][0]["target_is_bawu_in_this_forum"], false);

    let liked = payload["target_user"]["liked_forums"].as_array().unwrap();
    assert_eq!(payload["target_user"]["liked_forums_total"], 3);
    assert_eq!(liked[0]["fname"], "z_核心常驻吧");
    assert_eq!(liked[1]["fname"], "m_中级活跃吧");
    assert_eq!(liked[2]["fname"], "a_潜水吧");

    let recent_post = &payload["target_user"]["recent_posts"][0];
    assert_eq!(recent_post["created_at"], "2026-12-30 12:21 (UTC+8)");
    assert_eq!(
        recent_post["estimated_local_time"],
        "估算日本当地 2026-12-30 13:21 (UTC+9)"
    );
}

#[test]
fn normalize_portrait_and_whitelist_and_ban_bounds_and_timestamp() {
    use chrono::Datelike;
    assert_eq!(
        normalize_portrait("  tb.1.abc?t=123456  "),
        "tb.1.abc"
    );
    let note_by_tag = UserLocalNote {
        portrait: "tb.1.abc".to_string(),
        alias: String::new(),
        tags: vec!["白名单".to_string()],
        color: String::new(),
        is_whitelisted: false,
        memo: String::new(),
        violation_count: 0,
        updated_at: Utc::now(),
    };
    assert!(is_whitelisted_note(&note_by_tag));
    let note_by_flag = UserLocalNote {
        is_whitelisted: true,
        tags: vec![],
        ..note_by_tag
    };
    assert!(is_whitelisted_note(&note_by_flag));

    // 时间戳 0 与负数不应落库 1970-01-01
    assert!(timestamp_or_now(0).year() >= 2024);
    assert!(timestamp_or_now(-10).year() >= 2024);
    assert_eq!(timestamp_or_now(1_700_000_000).timestamp(), 1_700_000_000);

    // 循封/批封参数边界与 checked_add_signed
    assert!(validate_ban_schedule_params(Some(0), None, None, 10, 24).is_err());
    assert!(validate_ban_schedule_params(Some(91), None, None, 10, 24).is_err());
    assert!(validate_ban_schedule_params(Some(-1), None, None, 10, 24).is_err());
    assert!(validate_ban_schedule_params(Some(10), Some(0), None, 10, 24).is_err());
    assert!(validate_ban_schedule_params(Some(10), Some(8761), None, 10, 24).is_err());
    assert!(validate_ban_schedule_params(Some(10), Some(24), Some(0), 10, 24).is_err());
    assert!(validate_ban_schedule_params(Some(10), Some(24), Some(1001), 10, 24).is_err());
    assert_eq!(
        validate_ban_schedule_params(Some(10), Some(24), Some(3), 10, 24).unwrap(),
        (10, 24, Some(3))
    );
    let now = Utc::now();
    assert!(checked_next_run_at(now, 0).is_err());
    assert!(checked_next_run_at(now, 8761).is_err());
    assert!(checked_next_run_at(now, 24).unwrap() > now);
}

mod assistant_api;
mod batch_and_stealth;
mod harvest_loop;
