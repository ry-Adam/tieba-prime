use super::threads::{fetch_threads_with_backfill, normalize_thread_sort};
use tieba_prime_tieba::fixture::FixtureTiebaClient;
use tieba_prime_tieba::gateway::ForumThreadsQuery;

#[test]
fn normalizes_only_sort_five_to_zero() {
    assert_eq!(normalize_thread_sort(5), 0);
    assert_eq!(normalize_thread_sort(0), 0);
    assert_eq!(normalize_thread_sort(1), 1);
    assert_eq!(normalize_thread_sort(2), 2);
    assert_eq!(normalize_thread_sort(3), 3);
}

#[tokio::test]
async fn fixture_gallery_and_good_classify_and_native_tab_return_non_empty() {
    let client = FixtureTiebaClient::new();
    let all = fetch_threads_with_backfill(
        &client,
        1001,
        "城市漫游",
        1,
        0,
        &ForumThreadsQuery::default(),
        false,
        "",
    )
    .await
    .unwrap();
    assert!(!all.items.is_empty());
    let meta = all.meta.expect("fixture should return ForumFeedMeta");
    assert!(!meta.good_classifies.is_empty());
    assert!(meta.nav_tabs.iter().any(|t| t.tab_id == 101 && t.is_general_tab));
    assert!(meta.user_level.is_some());

    let good = fetch_threads_with_backfill(
        &client,
        1001,
        "城市漫游",
        1,
        0,
        &ForumThreadsQuery {
            is_good: true,
            cid: Some(1),
            ..Default::default()
        },
        false,
        "",
    )
    .await
    .unwrap();
    assert!(!good.items.is_empty());
    assert!(good.items.iter().all(|t| t.is_good));

    let tab = fetch_threads_with_backfill(
        &client,
        1001,
        "城市漫游",
        1,
        0,
        &ForumThreadsQuery {
            tab_id: Some(101),
            tab_type: Some(20),
            tab_name: Some("补档计划".into()),
            is_general_tab: Some(true),
            ..Default::default()
        },
        false,
        "",
    )
    .await
    .unwrap();
    assert!(!tab.items.is_empty());

    let gallery = fetch_threads_with_backfill(
        &client,
        1001,
        "城市漫游",
        1,
        0,
        &ForumThreadsQuery::default(),
        true,
        "",
    )
    .await
    .unwrap();
    assert!(!gallery.items.is_empty());
    assert!(gallery.items.iter().all(|t| !t.images.is_empty()));
    assert!(gallery.next_page >= 2);
}

#[test]
fn reverse_target_page_walks_backwards_from_last_page() {
    use super::reverse_target_page;
    // 单页帖：零额外 RTT
    assert_eq!(reverse_target_page(1, 1), (1, false));
    // 5 页帖倒序翻页
    assert_eq!(reverse_target_page(5, 1), (5, true));
    assert_eq!(reverse_target_page(5, 2), (4, true));
    assert_eq!(reverse_target_page(5, 4), (2, true));
    assert_eq!(reverse_target_page(5, 5), (1, false));
    // 越界页码安全钳位到第 1 页
    assert_eq!(reverse_target_page(5, 99), (1, false));
    assert_eq!(reverse_target_page(0, 0), (1, false));
}

#[tokio::test]
async fn verify_forum_mod_falls_back_to_bawu_info_when_resolve_fails() {
    use std::sync::Arc;
    use async_trait::async_trait;
    use axum::extract::{Path, State};
    use tieba_prime_domain::{BawuRole, Forum, ModCheckStatus};
    use tieba_prime_tieba::{
        BawuMember, CachedTiebaGateway, FixtureTiebaClient, Result as TiebaResult, TiebaError,
        TiebaGateway,
    };

    struct FailingResolveGateway {
        inner: FixtureTiebaClient,
        owner: BawuMember,
    }

    #[async_trait]
    impl TiebaGateway for FailingResolveGateway {
        async fn get_self_info(&self, bduss: &str, stoken: Option<&str>) -> TiebaResult<tieba_prime_tieba::SelfInfo> { self.inner.get_self_info(bduss, stoken).await }
        async fn qr_login_start(&self) -> TiebaResult<tieba_prime_domain::QrLoginSession> { self.inner.qr_login_start().await }
        async fn qr_login_poll(&self, sign: &str) -> TiebaResult<tieba_prime_tieba::QrLoginPoll> { self.inner.qr_login_poll(sign).await }
        async fn resolve_forum(&self, fname: &str, bduss: &str, stoken: Option<&str>) -> TiebaResult<Forum> { self.inner.resolve_forum(fname, bduss, stoken).await }
        async fn get_follow_forums(&self, bduss: &str) -> TiebaResult<Vec<Forum>> { self.inner.get_follow_forums(bduss).await }
        async fn get_threads(&self, fid: i64, fname: &str, page: u32, sort: i32, bduss: &str) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::ThreadSummary>> { self.inner.get_threads(fid, fname, page, sort, bduss).await }
        async fn get_posts(&self, tid: i64, page: u32, lz_only: bool, bduss: &str) -> TiebaResult<tieba_prime_domain::ThreadDetail> { self.inner.get_posts(tid, page, lz_only, bduss).await }
        async fn get_comments(&self, tid: i64, pid: i64, page: u32, bduss: &str) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::CommentItem>> { self.inner.get_comments(tid, pid, page, bduss).await }
        async fn resolve_user(&self, query: &str, bduss: &str) -> TiebaResult<tieba_prime_domain::UserCard> { self.inner.resolve_user(query, bduss).await }
        async fn get_user_posts(&self, portrait_or_uid: &str, page: u32, bduss: &str) -> TiebaResult<Vec<tieba_prime_domain::ContentSnapshot>> { self.inner.get_user_posts(portrait_or_uid, page, bduss).await }
        async fn block(&self, bduss: &str, fid: i64, fname: &str, portrait: &str, day: u32, reason: &str, flag_mode: tieba_prime_domain::LoopBanFlagMode) -> TiebaResult<()> { self.inner.block(bduss, fid, fname, portrait, day, reason, flag_mode).await }
        async fn unblock(&self, bduss: &str, stoken: Option<&str>, fid: i64, user_id: i64, portrait: &str) -> TiebaResult<()> { self.inner.unblock(bduss, stoken, fid, user_id, portrait).await }
        async fn get_blocks(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BanListEntry>> { self.inner.get_blocks(bduss, stoken, fid, page).await }
        async fn del_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> TiebaResult<()> { self.inner.del_thread(bduss, stoken, fid, tid).await }
        async fn del_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> TiebaResult<()> { self.inner.del_post(bduss, stoken, fid, tid, pid).await }
        async fn recover_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> TiebaResult<()> { self.inner.recover_thread(bduss, stoken, fid, tid).await }
        async fn recover_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> TiebaResult<()> { self.inner.recover_post(bduss, stoken, fid, tid, pid).await }
        async fn get_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::UnblockAppeal>> { self.inner.get_unblock_appeals(bduss, stoken, fid, page).await }
        async fn handle_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, appeal_ids: &[i64], refuse: bool) -> TiebaResult<()> { self.inner.handle_unblock_appeals(bduss, stoken, fid, appeal_ids, refuse).await }
        async fn get_bawu_postlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> { self.inner.get_bawu_postlogs(bduss, stoken, fid, page).await }
        async fn get_bawu_userlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> { self.inner.get_bawu_userlogs(bduss, stoken, fid, page).await }

        async fn get_forum_detail(&self, fid: i64, _bduss: &str) -> TiebaResult<Forum> {
            Ok(Forum {
                fid,
                fname: "小王避难所".into(),
                avatar_url: "https://imgsrc.baidu.com/forum/pic/item/real.jpg".into(),
                slogan: "真实简介".into(),
                member_num: 12345,
                post_num: 67890,
                thread_num: 4321,
                nav_tabs: Vec::new(),
                bawu_role: BawuRole::None,
                mod_check_status: ModCheckStatus::Unknown,
                managed_by_account_id: None,
                is_pinned: false,
                patrol_enabled: false,
                active_preset_id: None,
                updated_at: chrono::Utc::now(),
            })
        }

        async fn resolve_forum_checked(
            &self,
            _fname: &str,
            _bduss: &str,
            _stoken: Option<&str>,
        ) -> TiebaResult<(Forum, tieba_prime_tieba::ModeratorCheck)> {
            Err(TiebaError::Protocol("remote error 3"))
        }

        async fn get_bawu_info(&self, _fid: i64) -> TiebaResult<Vec<BawuMember>> {
            Ok(vec![self.owner.clone()])
        }
    }

    let cfg = crate::ServerConfig {
        host: "127.0.0.1".to_string(),
        local_token: None,
        fixture_mode: true,
        database_url: "sqlite::memory:".to_string(),
        ..Default::default()
    };
    let mut state = crate::state::AppState::init(cfg).await.expect("init state");
    let acc = state
        .store
        .list_accounts()
        .await
        .unwrap()
        .into_iter()
        .next()
        .expect("fixture account");
    let gw = Arc::new(CachedTiebaGateway::new(Arc::new(FailingResolveGateway {
        inner: FixtureTiebaClient::default(),
        owner: BawuMember {
            user_id: acc.user_id,
            portrait: acc.portrait.clone(),
            user_name: acc.user_name.clone(),
            nick_name: acc.nick_name.clone(),
            role: BawuRole::Admin,
        },
    })));
    state.read_cache = gw.clone();
    state.tieba = gw;

    let resp = super::forum_crud::verify_forum_mod(State(state.clone()), Path(28239424))
        .await
        .expect("verify_forum_mod must fall back instead of returning 400");
    let forum = resp.0.data;
    assert_eq!(forum.fid, 28239424);
    assert_eq!(forum.fname, "小王避难所");
    assert_eq!(forum.avatar_url, "https://imgsrc.baidu.com/forum/pic/item/real.jpg");
    assert_eq!(forum.slogan, "真实简介");
    assert_eq!(forum.member_num, 12345);
    assert_eq!(forum.post_num, 67890);
    assert_eq!(forum.thread_num, 4321);
    assert_eq!(forum.bawu_role, BawuRole::Admin);
    assert_eq!(forum.mod_check_status, ModCheckStatus::Confirmed);
    let stored = state.store.get_forum(28239424).await.unwrap().unwrap();
    assert_eq!(stored.mod_check_status, ModCheckStatus::Confirmed);
    assert_eq!(stored.avatar_url, "https://imgsrc.baidu.com/forum/pic/item/real.jpg");
}

#[tokio::test]
async fn enrich_forum_feed_meta_replaces_placeholder_stats_and_fills_avatar() {
    use std::sync::Arc;
    use async_trait::async_trait;
    use tieba_prime_domain::{BawuRole, Forum, ForumFeedMeta, ModCheckStatus};
    use tieba_prime_tieba::{
        CachedTiebaGateway, FixtureTiebaClient, Result as TiebaResult, TiebaGateway,
    };

    struct DetailGateway {
        inner: FixtureTiebaClient,
    }
    #[async_trait]
    impl TiebaGateway for DetailGateway {
        async fn get_self_info(&self, bduss: &str, stoken: Option<&str>) -> TiebaResult<tieba_prime_tieba::SelfInfo> { self.inner.get_self_info(bduss, stoken).await }
        async fn qr_login_start(&self) -> TiebaResult<tieba_prime_domain::QrLoginSession> { self.inner.qr_login_start().await }
        async fn qr_login_poll(&self, sign: &str) -> TiebaResult<tieba_prime_tieba::QrLoginPoll> { self.inner.qr_login_poll(sign).await }
        async fn resolve_forum(&self, fname: &str, bduss: &str, stoken: Option<&str>) -> TiebaResult<Forum> { self.inner.resolve_forum(fname, bduss, stoken).await }
        async fn get_follow_forums(&self, bduss: &str) -> TiebaResult<Vec<Forum>> { self.inner.get_follow_forums(bduss).await }
        async fn get_bawu_info(&self, fid: i64) -> TiebaResult<Vec<tieba_prime_tieba::BawuMember>> { self.inner.get_bawu_info(fid).await }
        async fn get_threads(&self, fid: i64, fname: &str, page: u32, sort: i32, bduss: &str) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::ThreadSummary>> { self.inner.get_threads(fid, fname, page, sort, bduss).await }
        async fn get_posts(&self, tid: i64, page: u32, lz_only: bool, bduss: &str) -> TiebaResult<tieba_prime_domain::ThreadDetail> { self.inner.get_posts(tid, page, lz_only, bduss).await }
        async fn get_comments(&self, tid: i64, pid: i64, page: u32, bduss: &str) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::CommentItem>> { self.inner.get_comments(tid, pid, page, bduss).await }
        async fn resolve_user(&self, query: &str, bduss: &str) -> TiebaResult<tieba_prime_domain::UserCard> { self.inner.resolve_user(query, bduss).await }
        async fn get_user_posts(&self, portrait_or_uid: &str, page: u32, bduss: &str) -> TiebaResult<Vec<tieba_prime_domain::ContentSnapshot>> { self.inner.get_user_posts(portrait_or_uid, page, bduss).await }
        async fn block(&self, bduss: &str, fid: i64, fname: &str, portrait: &str, day: u32, reason: &str, flag_mode: tieba_prime_domain::LoopBanFlagMode) -> TiebaResult<()> { self.inner.block(bduss, fid, fname, portrait, day, reason, flag_mode).await }
        async fn unblock(&self, bduss: &str, stoken: Option<&str>, fid: i64, user_id: i64, portrait: &str) -> TiebaResult<()> { self.inner.unblock(bduss, stoken, fid, user_id, portrait).await }
        async fn get_blocks(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BanListEntry>> { self.inner.get_blocks(bduss, stoken, fid, page).await }
        async fn del_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> TiebaResult<()> { self.inner.del_thread(bduss, stoken, fid, tid).await }
        async fn del_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> TiebaResult<()> { self.inner.del_post(bduss, stoken, fid, tid, pid).await }
        async fn recover_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> TiebaResult<()> { self.inner.recover_thread(bduss, stoken, fid, tid).await }
        async fn recover_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> TiebaResult<()> { self.inner.recover_post(bduss, stoken, fid, tid, pid).await }
        async fn get_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::UnblockAppeal>> { self.inner.get_unblock_appeals(bduss, stoken, fid, page).await }
        async fn handle_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, appeal_ids: &[i64], refuse: bool) -> TiebaResult<()> { self.inner.handle_unblock_appeals(bduss, stoken, fid, appeal_ids, refuse).await }
        async fn get_bawu_postlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> { self.inner.get_bawu_postlogs(bduss, stoken, fid, page).await }
        async fn get_bawu_userlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> { self.inner.get_bawu_userlogs(bduss, stoken, fid, page).await }

        async fn get_forum_detail(&self, fid: i64, _bduss: &str) -> TiebaResult<Forum> {
            Ok(Forum {
                fid,
                fname: "原神".into(),
                avatar_url: "https://imgsrc.baidu.com/forum/pic/item/genshin.jpg".into(),
                slogan: "原来你也玩原神".into(),
                member_num: 9000000,
                post_num: 123456789,
                thread_num: 4567890,
                nav_tabs: Vec::new(),
                bawu_role: BawuRole::None,
                mod_check_status: ModCheckStatus::Unknown,
                managed_by_account_id: None,
                is_pinned: false,
                patrol_enabled: false,
                active_preset_id: None,
                updated_at: chrono::Utc::now(),
            })
        }
    }

    let cfg = crate::ServerConfig {
        host: "127.0.0.1".to_string(),
        local_token: None,
        fixture_mode: true,
        database_url: "sqlite::memory:".to_string(),
        ..Default::default()
    };
    let mut state = crate::state::AppState::init(cfg).await.expect("init state");
    let gw = Arc::new(CachedTiebaGateway::new(Arc::new(DetailGateway {
        inner: FixtureTiebaClient::default(),
    })));
    state.read_cache = gw.clone();
    state.tieba = gw;

    let mut meta = Some(ForumFeedMeta {
        post_num: Some(100_000),
        thread_num: Some(12_000),
        ..Default::default()
    });
    super::threads::enrich_forum_feed_meta(&state, 3193775, "bduss", &mut meta).await;
    let meta = meta.expect("meta should be present");
    assert_eq!(
        meta.avatar_url.as_deref(),
        Some("https://imgsrc.baidu.com/forum/pic/item/genshin.jpg")
    );
    assert_eq!(meta.member_num, Some(9000000));
    assert_eq!(meta.post_num, Some(123456789));
    assert_eq!(meta.thread_num, Some(4567890));
}

#[tokio::test]
async fn ensure_forum_meta_populated_does_not_insert_unfollowed_forum() {
    let cfg = crate::ServerConfig {
        host: "127.0.0.1".to_string(),
        local_token: None,
        fixture_mode: true,
        database_url: "sqlite::memory:".to_string(),
        ..Default::default()
    };
    let state = crate::state::AppState::init(cfg).await.expect("init state");
    let before = state.store.list_forums().await.expect("list before").len();

    state.ensure_forum_meta_populated(999_001, "摄影", "bduss").await;

    let after = state.store.list_forums().await.expect("list after").len();
    assert_eq!(before, after, "unfollowed forum must not be inserted into store.forums");
    assert!(
        state.store.get_forum(999_001).await.expect("get forum").is_none(),
        "unfollowed forum must remain absent after metadata lookup"
    );
}

#[tokio::test]
async fn verify_forum_mod_does_not_insert_unfollowed_non_mod_forum() {
    use async_trait::async_trait;
    use std::sync::Arc;
    use tieba_prime_domain::{BawuRole, Forum, ModCheckStatus};
    use tieba_prime_tieba::{BawuMember, FixtureTiebaClient, ModeratorCheck, Result as TiebaResult, TiebaGateway};

    struct TestGw {
        inner: FixtureTiebaClient,
    }

    #[async_trait]
    impl TiebaGateway for TestGw {
        async fn get_self_info(&self, bduss: &str, stoken: Option<&str>) -> TiebaResult<tieba_prime_tieba::SelfInfo> { self.inner.get_self_info(bduss, stoken).await }
        async fn qr_login_start(&self) -> TiebaResult<tieba_prime_domain::QrLoginSession> { self.inner.qr_login_start().await }
        async fn qr_login_poll(&self, sign: &str) -> TiebaResult<tieba_prime_tieba::QrLoginPoll> { self.inner.qr_login_poll(sign).await }
        async fn resolve_forum(&self, fname: &str, bduss: &str, stoken: Option<&str>) -> TiebaResult<Forum> { self.inner.resolve_forum(fname, bduss, stoken).await }
        async fn get_follow_forums(&self, bduss: &str) -> TiebaResult<Vec<Forum>> { self.inner.get_follow_forums(bduss).await }
        async fn get_threads(&self, fid: i64, fname: &str, page: u32, sort: i32, bduss: &str) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::ThreadSummary>> { self.inner.get_threads(fid, fname, page, sort, bduss).await }
        async fn get_posts(&self, tid: i64, page: u32, lz_only: bool, bduss: &str) -> TiebaResult<tieba_prime_domain::ThreadDetail> { self.inner.get_posts(tid, page, lz_only, bduss).await }
        async fn get_comments(&self, tid: i64, pid: i64, page: u32, bduss: &str) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::CommentItem>> { self.inner.get_comments(tid, pid, page, bduss).await }
        async fn resolve_user(&self, query: &str, bduss: &str) -> TiebaResult<tieba_prime_domain::UserCard> { self.inner.resolve_user(query, bduss).await }
        async fn get_user_posts(&self, portrait_or_uid: &str, page: u32, bduss: &str) -> TiebaResult<Vec<tieba_prime_domain::ContentSnapshot>> { self.inner.get_user_posts(portrait_or_uid, page, bduss).await }
        async fn block(&self, bduss: &str, fid: i64, fname: &str, portrait: &str, day: u32, reason: &str, flag_mode: tieba_prime_domain::LoopBanFlagMode) -> TiebaResult<()> { self.inner.block(bduss, fid, fname, portrait, day, reason, flag_mode).await }
        async fn unblock(&self, bduss: &str, stoken: Option<&str>, fid: i64, user_id: i64, portrait: &str) -> TiebaResult<()> { self.inner.unblock(bduss, stoken, fid, user_id, portrait).await }
        async fn get_blocks(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BanListEntry>> { self.inner.get_blocks(bduss, stoken, fid, page).await }
        async fn del_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> TiebaResult<()> { self.inner.del_thread(bduss, stoken, fid, tid).await }
        async fn del_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> TiebaResult<()> { self.inner.del_post(bduss, stoken, fid, tid, pid).await }
        async fn recover_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> TiebaResult<()> { self.inner.recover_thread(bduss, stoken, fid, tid).await }
        async fn recover_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> TiebaResult<()> { self.inner.recover_post(bduss, stoken, fid, tid, pid).await }
        async fn get_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::UnblockAppeal>> { self.inner.get_unblock_appeals(bduss, stoken, fid, page).await }
        async fn handle_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, appeal_ids: &[i64], refuse: bool) -> TiebaResult<()> { self.inner.handle_unblock_appeals(bduss, stoken, fid, appeal_ids, refuse).await }
        async fn get_bawu_postlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> { self.inner.get_bawu_postlogs(bduss, stoken, fid, page).await }
        async fn get_bawu_userlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> { self.inner.get_bawu_userlogs(bduss, stoken, fid, page).await }

        async fn get_forum_detail(&self, fid: i64, _bduss: &str) -> TiebaResult<Forum> {
            Ok(Forum {
                fid,
                fname: "摄影".into(),
                avatar_url: "https://imgsrc.baidu.com/forum/pic/item/real.jpg".into(),
                slogan: "真实简介".into(),
                member_num: 12345,
                post_num: 67890,
                thread_num: 4321,
                nav_tabs: Vec::new(),
                bawu_role: BawuRole::None,
                mod_check_status: ModCheckStatus::Unknown,
                managed_by_account_id: None,
                is_pinned: false,
                patrol_enabled: false,
                active_preset_id: None,
                updated_at: chrono::Utc::now(),
            })
        }

        async fn resolve_forum_checked(
            &self,
            fname: &str,
            _bduss: &str,
            _stoken: Option<&str>,
        ) -> TiebaResult<(Forum, ModeratorCheck)> {
            Ok((
                Forum {
                    fid: 999_002,
                    fname: fname.into(),
                    avatar_url: String::new(),
                    slogan: String::new(),
                    member_num: 100,
                    post_num: 200,
                    thread_num: 50,
                    nav_tabs: Vec::new(),
                    bawu_role: BawuRole::None,
                    mod_check_status: ModCheckStatus::Confirmed,
                    managed_by_account_id: None,
                    is_pinned: false,
                    patrol_enabled: false,
                    active_preset_id: None,
                    updated_at: chrono::Utc::now(),
                },
                ModeratorCheck::Confirmed(BawuRole::None),
            ))
        }

        async fn get_bawu_info(&self, _fid: i64) -> TiebaResult<Vec<BawuMember>> {
            Ok(Vec::new())
        }
    }

    let cfg = crate::ServerConfig {
        host: "127.0.0.1".to_string(),
        local_token: None,
        fixture_mode: true,
        database_url: "sqlite::memory:".to_string(),
        ..Default::default()
    };
    let mut state = crate::state::AppState::init(cfg).await.expect("init state");
    state.tieba = Arc::new(TestGw {
        inner: FixtureTiebaClient::new(),
    });
    let before = state.store.list_forums().await.expect("list before").len();

    let res = super::verify_forum_mod(axum::extract::State(state.clone()), axum::extract::Path(999_002))
        .await
        .expect("verify_forum_mod should succeed");
    assert_eq!(res.0.data.bawu_role, BawuRole::None);

    let after = state.store.list_forums().await.expect("list after").len();
    assert_eq!(before, after, "unfollowed non-mod forum must not be inserted into store.forums");
    assert!(
        state.store.get_forum(999_002).await.expect("get forum").is_none(),
        "unfollowed non-mod forum must remain absent"
    );
}

#[tokio::test]
async fn fetch_threads_with_backfill_resolves_fid_when_input_fid_is_zero() {
    use async_trait::async_trait;
    use tieba_prime_domain::{Forum, ThreadSummary};
    use tieba_prime_tieba::{BawuMember, FixtureTiebaClient, ForumFeedResult, ForumThreadsQuery, Page, Result as TiebaResult, TiebaGateway};

    struct TestGw {
        inner: FixtureTiebaClient,
    }

    #[async_trait]
    impl TiebaGateway for TestGw {
        async fn get_self_info(&self, bduss: &str, stoken: Option<&str>) -> TiebaResult<tieba_prime_tieba::SelfInfo> { self.inner.get_self_info(bduss, stoken).await }
        async fn qr_login_start(&self) -> TiebaResult<tieba_prime_domain::QrLoginSession> { self.inner.qr_login_start().await }
        async fn qr_login_poll(&self, sign: &str) -> TiebaResult<tieba_prime_tieba::QrLoginPoll> { self.inner.qr_login_poll(sign).await }
        async fn resolve_forum(&self, fname: &str, bduss: &str, stoken: Option<&str>) -> TiebaResult<Forum> { self.inner.resolve_forum(fname, bduss, stoken).await }
        async fn get_follow_forums(&self, bduss: &str) -> TiebaResult<Vec<Forum>> { self.inner.get_follow_forums(bduss).await }
        async fn get_threads(&self, _fid: i64, fname: &str, _page: u32, _sort: i32, _bduss: &str) -> TiebaResult<Page<ThreadSummary>> {
            let mut items = self.inner.get_threads(1001, "城市漫游", 1, 0, "").await?.items;
            items.truncate(1);
            items[0].fid = 71;
            items[0].fname = fname.to_string();
            Ok(Page { items, has_more: false })
        }
        async fn get_posts(&self, tid: i64, page: u32, lz_only: bool, bduss: &str) -> TiebaResult<tieba_prime_domain::ThreadDetail> { self.inner.get_posts(tid, page, lz_only, bduss).await }
        async fn get_comments(&self, tid: i64, pid: i64, page: u32, bduss: &str) -> TiebaResult<tieba_prime_tieba::Page<tieba_prime_domain::CommentItem>> { self.inner.get_comments(tid, pid, page, bduss).await }
        async fn resolve_user(&self, query: &str, bduss: &str) -> TiebaResult<tieba_prime_domain::UserCard> { self.inner.resolve_user(query, bduss).await }
        async fn get_user_posts(&self, portrait_or_uid: &str, page: u32, bduss: &str) -> TiebaResult<Vec<tieba_prime_domain::ContentSnapshot>> { self.inner.get_user_posts(portrait_or_uid, page, bduss).await }
        async fn block(&self, bduss: &str, fid: i64, fname: &str, portrait: &str, day: u32, reason: &str, flag_mode: tieba_prime_domain::LoopBanFlagMode) -> TiebaResult<()> { self.inner.block(bduss, fid, fname, portrait, day, reason, flag_mode).await }
        async fn unblock(&self, bduss: &str, stoken: Option<&str>, fid: i64, user_id: i64, portrait: &str) -> TiebaResult<()> { self.inner.unblock(bduss, stoken, fid, user_id, portrait).await }
        async fn get_blocks(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BanListEntry>> { self.inner.get_blocks(bduss, stoken, fid, page).await }
        async fn del_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> TiebaResult<()> { self.inner.del_thread(bduss, stoken, fid, tid).await }
        async fn del_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> TiebaResult<()> { self.inner.del_post(bduss, stoken, fid, tid, pid).await }
        async fn recover_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64) -> TiebaResult<()> { self.inner.recover_thread(bduss, stoken, fid, tid).await }
        async fn recover_post(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64, pid: i64) -> TiebaResult<()> { self.inner.recover_post(bduss, stoken, fid, tid, pid).await }
        async fn get_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::UnblockAppeal>> { self.inner.get_unblock_appeals(bduss, stoken, fid, page).await }
        async fn handle_unblock_appeals(&self, bduss: &str, stoken: Option<&str>, fid: i64, appeal_ids: &[i64], refuse: bool) -> TiebaResult<()> { self.inner.handle_unblock_appeals(bduss, stoken, fid, appeal_ids, refuse).await }
        async fn get_bawu_postlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> { self.inner.get_bawu_postlogs(bduss, stoken, fid, page).await }
        async fn get_bawu_userlogs(&self, bduss: &str, stoken: Option<&str>, fid: i64, page: u32) -> TiebaResult<Vec<tieba_prime_domain::BawuLogItem>> { self.inner.get_bawu_userlogs(bduss, stoken, fid, page).await }

        async fn get_forum_detail(&self, fid: i64, bduss: &str) -> TiebaResult<Forum> {
            self.inner.get_forum_detail(fid, bduss).await
        }

        async fn get_bawu_info(&self, fid: i64) -> TiebaResult<Vec<BawuMember>> {
            self.inner.get_bawu_info(fid).await
        }

        async fn get_threads_with_query(
            &self,
            _fid: i64,
            fname: &str,
            _page: u32,
            _sort: i32,
            _query: &ForumThreadsQuery,
            _bduss: &str,
        ) -> TiebaResult<ForumFeedResult> {
            let mut res = self.inner.get_threads_with_query(1001, "城市漫游", 1, 0, &ForumThreadsQuery::default(), "").await?;
            res.page.items.truncate(1);
            res.page.items[0].fid = 71;
            res.page.items[0].fname = fname.to_string();
            Ok(res)
        }
    }

    let gw = TestGw {
        inner: FixtureTiebaClient::new(),
    };
    let res = fetch_threads_with_backfill(
        &gw,
        0,
        "摄影",
        1,
        0,
        &ForumThreadsQuery::default(),
        false,
        "bduss",
    )
    .await
    .expect("fid=0 with valid fname should resolve cleanly");
    assert_eq!(res.fid, Some(71));
    assert_eq!(res.fname.as_deref(), Some("摄影"));
}

#[test]
fn posts_query_parses_sort_with_reverse_compat() {
    use super::PostsQuery;
    use tieba_prime_tieba::PostSort;

    let parse = |qs: &str| {
        let q: PostsQuery = serde_json::from_str(qs).unwrap();
        PostSort::from_query(q.sort.as_deref(), q.reverse)
    };
    assert_eq!(parse(r#"{"sort":"hot"}"#), PostSort::Hot);
    assert_eq!(parse(r#"{"sort":"HOT"}"#), PostSort::Hot);
    assert_eq!(parse(r#"{"sort":"desc"}"#), PostSort::Desc);
    assert_eq!(parse(r#"{"sort":"asc"}"#), PostSort::Asc);
    assert_eq!(parse(r#"{"reverse":true}"#), PostSort::Desc);
    assert_eq!(parse(r#"{"sort":"asc","reverse":true}"#), PostSort::Asc);
    assert_eq!(parse(r#"{"sort":"hot","reverse":true}"#), PostSort::Hot);
    assert_eq!(parse(r#"{"sort":"unknown"}"#), PostSort::Asc);
    assert_eq!(parse(r#"{}"#), PostSort::Asc);
    assert_eq!(PostSort::Asc.as_wire_r(), 0);
    assert_eq!(PostSort::Desc.as_wire_r(), 1);
    assert_eq!(PostSort::Hot.as_wire_r(), 2);
}
