use super::*;

#[tokio::test]
async fn wave118_block_rejects_disallowed_fid_before_resolve_user() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tieba_prime_tieba::{BawuMember, Page, QrLoginPoll, TestWriteGuard};

    struct CountingGuardGateway {
        inner: FixtureTiebaClient,
        resolve_calls: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl TiebaGateway for CountingGuardGateway {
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
        async fn get_follow_forums(&self, bduss: &str) -> tieba_prime_tieba::Result<Vec<Forum>> {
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
        async fn get_forum_detail(&self, fid: i64, bduss: &str) -> tieba_prime_tieba::Result<Forum> {
            if fid == 9900001 {
                return Ok(Forum {
                    fid,
                    fname: "示例讨论".to_string(),
                    avatar_url: String::new(),
                    slogan: String::new(),
                    member_num: 100,
                    post_num: 1000,
                    thread_num: 50,
                    nav_tabs: Vec::new(),
                    bawu_role: BawuRole::Admin,
                    mod_check_status: ModCheckStatus::Confirmed,
                    managed_by_account_id: None,
                    is_pinned: false,
                    patrol_enabled: false,
                    active_preset_id: None,
                    updated_at: Utc::now(),
                });
            }
            self.inner.get_forum_detail(fid, bduss).await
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
        async fn get_user_posts(
            &self,
            portrait: &str,
            page: u32,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<Vec<tieba_prime_domain::ContentSnapshot>> {
            self.inner.get_user_posts(portrait, page, bduss).await
        }
        async fn resolve_user(
            &self,
            query: &str,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<UserCard> {
            self.resolve_calls.fetch_add(1, Ordering::SeqCst);
            self.inner.resolve_user(query, bduss).await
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
            self.inner.unblock(bduss, stoken, fid, user_id, portrait).await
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
            is_pass: bool,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner
                .handle_unblock_appeals(bduss, stoken, fid, appeal_ids, is_pass)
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

    let gw = Arc::new(CountingGuardGateway {
        inner: FixtureTiebaClient::default(),
        resolve_calls: AtomicUsize::new(0),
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

    // 启用测试围栏：仅允许 fid=1001，请求 fid=9900003 必须在调用 resolve_user 前立即返回 403
    state.test_guard_override = Some(TestWriteGuard {
        enabled: true,
        allowed_fids: [1001].into_iter().collect(),
        allowed_targets: ["tb.1.luna".to_string()].into_iter().collect(),
    });
    let err = state
        .execute_block_request(
            &BlockRequest {
                account_id: None,
                fids: vec![9900003],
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
        .expect_err("disallowed fid must fail immediately");
    let api_err = crate::routes::ApiError::from(err);
    assert_eq!(api_err.status, axum::http::StatusCode::FORBIDDEN);
    assert_eq!(
        gw.resolve_calls.load(Ordering::SeqCst),
        0,
        "越界 fid 封禁不得触发任何远程 resolve_user 调用"
    );
}

#[tokio::test]
async fn wave118_prepare_batch_confirm_backfills_fake_tb1_and_forum_name() {
    use tieba_prime_tieba::{BawuMember, Page, QrLoginPoll};

    struct BackfillGateway {
        inner: FixtureTiebaClient,
    }

    #[async_trait::async_trait]
    impl TiebaGateway for BackfillGateway {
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
        async fn get_follow_forums(&self, bduss: &str) -> tieba_prime_tieba::Result<Vec<Forum>> {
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
        async fn get_forum_detail(&self, fid: i64, bduss: &str) -> tieba_prime_tieba::Result<Forum> {
            if fid == 9900001 {
                return Ok(Forum {
                    fid,
                    fname: "示例讨论".to_string(),
                    avatar_url: String::new(),
                    slogan: String::new(),
                    member_num: 100,
                    post_num: 1000,
                    thread_num: 50,
                    nav_tabs: Vec::new(),
                    bawu_role: BawuRole::Admin,
                    mod_check_status: ModCheckStatus::Confirmed,
                    managed_by_account_id: None,
                    is_pinned: false,
                    patrol_enabled: false,
                    active_preset_id: None,
                    updated_at: Utc::now(),
                });
            }
            self.inner.get_forum_detail(fid, bduss).await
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
        async fn get_user_posts(
            &self,
            portrait: &str,
            page: u32,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<Vec<tieba_prime_domain::ContentSnapshot>> {
            self.inner.get_user_posts(portrait, page, bduss).await
        }
        async fn resolve_user(
            &self,
            query: &str,
            bduss: &str,
        ) -> tieba_prime_tieba::Result<UserCard> {
            if query == "tb.1.DemoUserA" || query == "tb.1.unknown_fake" {
                return Err(TiebaError::Invalid("fake portrait"));
            }
            self.inner.resolve_user(query, bduss).await
        }
        async fn search_users(
            &self,
            query: &str,
            _bduss: &str,
        ) -> tieba_prime_tieba::Result<Vec<tieba_prime_domain::UserSearchItem>> {
            if query == "示例用户甲" {
                return Ok(vec![tieba_prime_domain::UserSearchItem {
                    portrait: "tb.1.deadbeef.DemoFixturePortrait00001".to_string(),
                    user_id: 998877,
                    tieba_uid: 123456,
                    user_name: "demo_user_a".to_string(),
                    nick_name: "示例用户甲".to_string(),
                    avatar_url: String::new(),
                    intro: String::new(),
                    fans_num: 10,
                    tb_age: "3.0".to_string(),
                    ip_location: String::new(),
                    match_kind: "nickname_exact".to_string(),
                    match_source: Some("nickname_exact".to_string()),
                    aliases: Vec::new(),
                    is_followed: false,
                }]);
            }
            Ok(Vec::new())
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
            self.inner.unblock(bduss, stoken, fid, user_id, portrait).await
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
            is_pass: bool,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner
                .handle_unblock_appeals(bduss, stoken, fid, appeal_ids, is_pass)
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

    let gw = Arc::new(BackfillGateway {
        inner: FixtureTiebaClient::default(),
    });
    let mut state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let cached = Arc::new(tieba_prime_tieba::CachedTiebaGateway::new(gw));
    state.read_cache = cached.clone();
    state.tieba = cached;
    state.tieba.seed_forum_name_cache(9900001, "示例讨论");

    // 1) 一条可通过 nick_name 回填真实三段式 portrait，一条完全伪造应被剔除，且自动补全贴吧名称 fname
    let prepared = state
        .prepare_batch_confirm_arguments(
            json!({
                "fid": 9900001,
                "day": 90,
                "targets": [
                    { "target": "tb.1.DemoUserA", "nick_name": "示例用户甲", "evidence": "测试" },
                    { "target": "tb.1.unknown_fake", "nick_name": "不存在的假用户" }
                ]
            }),
            true,
        )
        .await
        .expect("should backfill valid target and drop unresolvable fake");
    assert_eq!(prepared["fname"], json!("示例讨论"));
    let targets = prepared["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(
        targets[0]["target"],
        json!("tb.1.deadbeef.DemoFixturePortrait00001")
    );
    assert_eq!(targets[0]["nick_name"], json!("示例用户甲"));

    // 2) 若所有目标都是无法解析的伪造 tb.1.xxx，必须直接报错提示模型先调用检索工具
    let err = state
        .prepare_batch_confirm_arguments(
            json!({
                "fid": 9900001,
                "day": 90,
                "targets": [
                    { "target": "tb.1.unknown_fake", "nick_name": "不存在的假用户" }
                ]
            }),
            true,
        )
        .await
        .expect_err("all-fake targets must fail before building confirm card");
    assert!(err.contains("harvest_forum_candidates"));
    assert!(err.contains("search_users"));
}

#[tokio::test]
async fn wave12_anti_stealth_panel_restore_footprint_and_passive_alias_search() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    const DEMO_PORTRAIT: &str = "tb.1.deadbeef.DemoPortrait00001";
    const DEMO_UID: i64 = 88001122;
    const DEMO_TIEBA_UID: i64 = 987654321;

    struct AntiStealthGateway {
        inner: FixtureTiebaClient,
        panel_calls: Arc<AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl TiebaGateway for AntiStealthGateway {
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
        async fn get_follow_forums(&self, bduss: &str) -> tieba_prime_tieba::Result<Vec<Forum>> {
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
        async fn get_bawu_info(&self, fid: i64) -> tieba_prime_tieba::Result<Vec<BawuMember>> {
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
            _bduss: &str,
        ) -> tieba_prime_tieba::Result<UserCard> {
            if query.contains(DEMO_PORTRAIT) || query == "demo_real_user" {
                return Ok(UserCard {
                    portrait: DEMO_PORTRAIT.to_string(),
                    user_id: DEMO_UID,
                    tieba_uid: DEMO_TIEBA_UID,
                    user_name: "-".to_string(),
                    nick_name: "\u{FE01}\u{FE0F}\u{FE0E}\u{FE0F}".to_string(),
                    avatar_url: String::new(),
                    tb_age: "3.0".to_string(),
                    ip_location: "示例省".to_string(),
                    intro: String::new(),
                    post_num: 12,
                    fan_num: 5,
                    follow_num: 3,
                    like_forum_num: 1,
                    total_agree_num: 2,
                    is_followed: false,
                    sex: 0,
                    is_svip: false,
                    is_hide_posts: false,
                    local_note: None,
                    managed_forum_statuses: Vec::new(),
                    recent_posts: Vec::new(),
                    local_snapshots: Vec::new(),
                });
            }
            Err(tieba_prime_tieba::TiebaError::NotFound("用户"))
        }
        async fn get_user_posts(
            &self,
            _portrait: &str,
            _page: u32,
            _bduss: &str,
        ) -> tieba_prime_tieba::Result<Vec<ContentSnapshot>> {
            Ok(Vec::new())
        }
        async fn get_user_panel(
            &self,
            portrait: &str,
            _bduss: &str,
        ) -> tieba_prime_tieba::Result<Option<tieba_prime_tieba::UserPanelInfo>> {
            self.panel_calls.fetch_add(1, Ordering::SeqCst);
            if portrait == DEMO_PORTRAIT {
                Ok(Some(tieba_prime_tieba::UserPanelInfo {
                    portrait: DEMO_PORTRAIT.to_string(),
                    user_name: "demo_real_user".to_string(),
                    nick_name: String::new(),
                }))
            } else {
                Ok(None)
            }
        }
        async fn check_user_posts_hidden(
            &self,
            portrait_or_uid: &str,
            _bduss: &str,
        ) -> tieba_prime_tieba::Result<bool> {
            Ok(portrait_or_uid.contains(DEMO_PORTRAIT))
        }
        async fn search_user_posts_global(
            &self,
            _user_name: &str,
            _nick_name: &str,
            portrait: &str,
            _bduss: &str,
        ) -> tieba_prime_tieba::Result<Vec<ContentSnapshot>> {
            if portrait.contains(DEMO_PORTRAIT) {
                Ok(vec![ContentSnapshot {
                    id: "fp-demo-1".to_string(),
                    fid: 990001,
                    fname: "示例吧".to_string(),
                    tid: 55001,
                    pid: Some(66001),
                    cid: None,
                    floor: Some(2),
                    portrait: DEMO_PORTRAIT.to_string(),
                    author_name: "demo_real_user".to_string(),
                    title: "公开足迹标题".to_string(),
                    content: "这是一条经 portrait 核验的公开回复".to_string(),
                    images: Vec::new(),
                    source: "search_fallback".to_string(),
                    created_at: Utc::now(),
                }])
            } else {
                Ok(Vec::new())
            }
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
            self.inner
                .get_unblock_appeals(bduss, stoken, fid, page)
                .await
        }
        async fn handle_unblock_appeals(
            &self,
            bduss: &str,
            stoken: Option<&str>,
            fid: i64,
            appeal_ids: &[i64],
            is_pass: bool,
        ) -> tieba_prime_tieba::Result<()> {
            self.inner
                .handle_unblock_appeals(bduss, stoken, fid, appeal_ids, is_pass)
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

    let panel_calls = Arc::new(AtomicUsize::new(0));
    let gw = Arc::new(AntiStealthGateway {
        inner: FixtureTiebaClient::default(),
        panel_calls: Arc::clone(&panel_calls),
    });
    let mut state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .expect("init state");
    state.tieba = gw;

    // 1. build_user_card 应清洗 "-" -> 通过 panel 还原真名 -> 隐形昵称回退 -> userpost 信号置 is_hide_posts = true
    let card = state.build_user_card(DEMO_PORTRAIT).await.expect("card");
    assert_eq!(card.user_name, "demo_real_user");
    assert_eq!(card.nick_name, "demo_real_user");
    assert!(card.is_hide_posts);
    assert_eq!(panel_calls.load(Ordering::SeqCst), 1);

    // 等待后台被动建档任务完成
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;

    // 2. 清空缓存后再查一次，应直接命中本地 user_alias_history（零额外 panel 请求）
    state.user_card_cache.invalidate_user(DEMO_PORTRAIT, None);
    let card_again = state
        .build_user_card(DEMO_PORTRAIT)
        .await
        .expect("card again");
    assert_eq!(card_again.user_name, "demo_real_user");
    assert_eq!(panel_calls.load(Ordering::SeqCst), 1);

    // 3. 隐藏主页 posts 接口应触发公开足迹回退
    let posts_page = state
        .build_user_posts_page(DEMO_PORTRAIT, 1, 20)
        .await
        .expect("posts page");
    assert!(posts_page.is_hide_posts);
    assert_eq!(posts_page.items.len(), 1);
    assert_eq!(posts_page.items[0].tid, 55001);

    // 4. dossier 摘要应提示隐藏动态与公开足迹数量
    let dossier = state
        .build_user_dossier(DEMO_PORTRAIT)
        .await
        .expect("dossier");
    assert_eq!(
        dossier.privacy.summary_note.as_deref(),
        Some("该用户隐藏了主页动态，以下结合公开帖子索引检索到 1 条公开足迹")
    );

    // 5. 被动建档过滤 "-" 与视觉空白，并支持旧昵称 / 真名 / tieba_uid 本地检索命中
    state
        .store
        .record_user_aliases_batch(&[
            crate::db::ObservedUserAlias {
                portrait: DEMO_PORTRAIT.to_string(),
                user_id: DEMO_UID,
                tieba_uid: DEMO_TIEBA_UID,
                user_name: "demo_real_user".to_string(),
                nick_name: "旧示例昵称".to_string(),
            },
            crate::db::ObservedUserAlias {
                portrait: DEMO_PORTRAIT.to_string(),
                user_id: DEMO_UID,
                tieba_uid: DEMO_TIEBA_UID,
                user_name: "-".to_string(),
                nick_name: "\u{FE01}\u{FE0F}\u{FE0E}\u{FE0F}".to_string(),
            },
        ])
        .await
        .expect("batch alias write");

    let by_old_nick = state
        .store
        .search_aliases_rich("旧示例昵称")
        .await
        .expect("search old nick");
    assert!(by_old_nick.iter().any(|a| a.portrait == DEMO_PORTRAIT));

    let by_real_name = state
        .store
        .search_aliases_rich("demo_real_user")
        .await
        .expect("search real name");
    assert!(by_real_name.iter().any(|a| a.portrait == DEMO_PORTRAIT));

    let by_tieba_uid = state
        .store
        .search_aliases_rich("987654321")
        .await
        .expect("search tieba_uid");
    assert!(by_tieba_uid.iter().any(|a| a.portrait == DEMO_PORTRAIT));

    let all_aliases = state
        .store
        .list_aliases_for_portrait(DEMO_PORTRAIT)
        .await
        .expect("list aliases");
    assert!(!all_aliases.iter().any(|a| a == "-"));
    assert!(!all_aliases
        .iter()
        .any(|a| tieba_prime_tieba::is_visually_blank_name(a)));
}
