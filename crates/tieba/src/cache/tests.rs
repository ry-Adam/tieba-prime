use super::*;
use crate::FixtureTiebaClient;
use chrono::Utc;
use tokio::sync::Barrier;

struct CountingGateway {
    inner: FixtureTiebaClient,
    delay: Duration,
    threads_calls: AtomicU64,
    forum_calls: AtomicU64,
    bawu_calls: AtomicU64,
    user_calls: AtomicU64,
    follows_calls: AtomicU64,
    probe_calls: AtomicU64,
    user_posts_calls: AtomicU64,
    block_calls: AtomicU64,
    del_thread_calls: AtomicU64,
}

impl CountingGateway {
    fn new(delay: Duration) -> Self {
        Self {
            inner: FixtureTiebaClient::default(),
            delay,
            threads_calls: AtomicU64::new(0),
            forum_calls: AtomicU64::new(0),
            bawu_calls: AtomicU64::new(0),
            user_calls: AtomicU64::new(0),
            follows_calls: AtomicU64::new(0),
            probe_calls: AtomicU64::new(0),
            user_posts_calls: AtomicU64::new(0),
            block_calls: AtomicU64::new(0),
            del_thread_calls: AtomicU64::new(0),
        }
    }
}

fn sample_forum(fid: i64, fname: &str) -> Forum {
    Forum {
        fid,
        fname: fname.into(),
        avatar_url: String::new(),
        slogan: String::new(),
        member_num: 100,
        post_num: 500,
        thread_num: 0,
        nav_tabs: Vec::new(),
        bawu_role: BawuRole::None,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: None,
        is_pinned: false,
        patrol_enabled: false,
        active_preset_id: None,
        updated_at: Utc::now(),
    }
}

fn sample_thread(fid: i64, tid: i64, auth_tag: &str) -> ThreadSummary {
    ThreadSummary {
        fid,
        fname: format!("f{fid}"),
        tid,
        title: format!("t-{tid}-{auth_tag}"),
        snippet: auth_tag.into(),
        author: AuthorBrief {
            portrait: "tb.1.u".into(),
            user_id: 1,
            tieba_uid: 100,
            user_name: "u".into(),
            nick_name: "u".into(),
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
        images: vec![],
        badges: vec![],
        display_mode: DisplayMode::Normal,
    }
}

#[async_trait]
impl TiebaGateway for CountingGateway {
    async fn get_self_info(&self, bduss: &str, stoken: Option<&str>) -> Result<SelfInfo> {
        self.inner.get_self_info(bduss, stoken).await
    }

    async fn qr_login_start(&self) -> Result<QrLoginSession> {
        self.inner.qr_login_start().await
    }

    async fn qr_login_poll(&self, sign: &str) -> Result<QrLoginPoll> {
        self.inner.qr_login_poll(sign).await
    }

    async fn resolve_forum(
        &self,
        fname: &str,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<Forum> {
        self.forum_calls.fetch_add(1, Ordering::SeqCst);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        let fid = if fname == "alpha" { 101 } else { 102 };
        Ok(sample_forum(fid, fname))
    }

    async fn get_forum_detail(&self, fid: i64, _bduss: &str) -> Result<Forum> {
        Ok(sample_forum(fid, &format!("forum{fid}")))
    }

    async fn get_follow_forums(&self, bduss: &str) -> Result<Vec<Forum>> {
        self.inner.get_follow_forums(bduss).await
    }

    async fn get_bawu_info(&self, fid: i64) -> Result<Vec<BawuMember>> {
        self.bawu_calls.fetch_add(1, Ordering::SeqCst);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        Ok(vec![BawuMember {
            user_id: fid,
            portrait: format!("tb.1.bawu{fid}"),
            user_name: "admin".into(),
            nick_name: "吧主".into(),
            role: BawuRole::Admin,
        }])
    }

    async fn get_threads(
        &self,
        fid: i64,
        _fname: &str,
        page: u32,
        _sort: i32,
        bduss: &str,
    ) -> Result<Page<ThreadSummary>> {
        self.threads_calls.fetch_add(1, Ordering::SeqCst);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        Ok(Page {
            items: vec![sample_thread(fid, i64::from(page), bduss)],
            has_more: false,
        })
    }

    async fn get_posts(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
        bduss: &str,
    ) -> Result<ThreadDetail> {
        self.inner.get_posts(tid, page, lz_only, bduss).await
    }

    async fn get_comments(
        &self,
        tid: i64,
        pid: i64,
        page: u32,
        bduss: &str,
    ) -> Result<Page<CommentItem>> {
        self.inner.get_comments(tid, pid, page, bduss).await
    }

    async fn resolve_user(&self, query: &str, _bduss: &str) -> Result<UserCard> {
        self.user_calls.fetch_add(1, Ordering::SeqCst);
        Ok(UserCard {
            portrait: "tb.1.target".into(),
            user_id: 42,
            tieba_uid: 4200,
            user_name: query.into(),
            nick_name: query.into(),
            avatar_url: String::new(),
            tb_age: "3".into(),
            ip_location: "北京".into(),
            intro: String::new(),
            post_num: 10,
            fan_num: 1,
            follow_num: 2,
            like_forum_num: 0,
            total_agree_num: 0,
            is_followed: false,
            sex: 0,
            is_svip: false,
            is_hide_posts: false,
            local_note: None,
            managed_forum_statuses: vec![],
            recent_posts: vec![],
            local_snapshots: vec![],
        })
    }

    async fn get_user_posts(
        &self,
        _portrait_or_uid: &str,
        _page: u32,
        _bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        self.user_posts_calls.fetch_add(1, Ordering::SeqCst);
        Ok(vec![])
    }

    async fn block(
        &self,
        _bduss: &str,
        _fid: i64,
        _fname: &str,
        _portrait: &str,
        _day: u32,
        _reason: &str,
        _flag_mode: LoopBanFlagMode,
    ) -> Result<()> {
        self.block_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn unblock(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _user_id: i64,
        _portrait: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn get_blocks(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BanListEntry>> {
        self.inner.get_blocks(bduss, stoken, fid, page).await
    }

    async fn del_thread(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _tid: i64,
    ) -> Result<()> {
        self.del_thread_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn del_post(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _tid: i64,
        _pid: i64,
    ) -> Result<()> {
        Ok(())
    }

    async fn recover_thread(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _tid: i64,
    ) -> Result<()> {
        Ok(())
    }

    async fn recover_post(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _tid: i64,
        _pid: i64,
    ) -> Result<()> {
        Ok(())
    }

    async fn get_unblock_appeals(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<UnblockAppeal>> {
        self.inner
            .get_unblock_appeals(bduss, stoken, fid, page)
            .await
    }

    async fn handle_unblock_appeals(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _appeal_ids: &[i64],
        _refuse: bool,
    ) -> Result<()> {
        Ok(())
    }

    async fn get_bawu_postlogs(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.inner.get_bawu_postlogs(bduss, stoken, fid, page).await
    }

    async fn get_bawu_userlogs(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.inner.get_bawu_userlogs(bduss, stoken, fid, page).await
    }

    async fn get_user_follow_forums(
        &self,
        _portrait: &str,
        _user_id: i64,
        _bduss: &str,
    ) -> Result<Vec<UserForumFootprint>> {
        self.follows_calls.fetch_add(1, Ordering::SeqCst);
        Ok(vec![])
    }

    async fn probe_user_forum_level(
        &self,
        _fid: i64,
        _fname: &str,
        _portrait: &str,
        _bduss: &str,
    ) -> Result<Option<UserForumFootprint>> {
        self.probe_calls.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    }
}

#[tokio::test]
async fn cache_hit_and_ttl_expiry_refresh() {
    let raw = Arc::new(CountingGateway::new(Duration::ZERO));
    let cached = CachedTiebaGateway::with_config(
        raw.clone(),
        ReadCacheConfig {
            threads_ttl: Duration::from_millis(60),
            ..Default::default()
        },
    );

    let _ = cached.get_threads(10, "f10", 1, 5, "bduss-a").await.unwrap();
    let _ = cached.get_threads(10, "f10", 1, 5, "bduss-a").await.unwrap();
    assert_eq!(raw.threads_calls.load(Ordering::SeqCst), 1);

    let stats = cached.stats();
    assert_eq!(stats.misses, 1);
    assert_eq!(stats.hits, 1);
    assert_eq!(stats.entries, 1);
    assert!((stats.hit_rate - 0.5).abs() < 1e-6);

    tokio::time::sleep(Duration::from_millis(80)).await;
    let _ = cached.get_threads(10, "f10", 1, 5, "bduss-a").await.unwrap();
    assert_eq!(raw.threads_calls.load(Ordering::SeqCst), 2);
    assert_eq!(cached.stats().misses, 2);
}

#[tokio::test]
async fn singleflight_coalesces_concurrent_requests() {
    let raw = Arc::new(CountingGateway::new(Duration::from_millis(60)));
    let cached = Arc::new(CachedTiebaGateway::wrap(raw.clone()));
    let barrier = Arc::new(Barrier::new(6));

    let mut handles = Vec::new();
    for _ in 0..6 {
        let gw = cached.clone();
        let b = barrier.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            gw.get_bawu_info(777).await.unwrap()
        }));
    }
    for h in handles {
        let members = h.await.unwrap();
        assert_eq!(members[0].user_id, 777);
    }

    assert_eq!(raw.bawu_calls.load(Ordering::SeqCst), 1);
    let stats = cached.stats();
    assert_eq!(stats.misses, 1);
    assert_eq!(stats.coalesced, 5);
    assert!((stats.hit_rate - 5.0 / 6.0).abs() < 1e-6);
}

#[tokio::test]
async fn write_operations_invalidate_affected_forum_and_user() {
    let raw = Arc::new(CountingGateway::new(Duration::ZERO));
    let cached = CachedTiebaGateway::wrap(raw.clone());

    let _ = cached.resolve_forum("alpha", "bduss-a", None).await.unwrap();
    let _ = cached.get_threads(101, "alpha", 1, 5, "bduss-a").await.unwrap();
    let _ = cached.get_threads(102, "beta", 1, 5, "bduss-a").await.unwrap();
    let _ = cached.resolve_user("target", "bduss-a").await.unwrap();
    let _ = cached
        .get_user_follow_forums("tb.1.target?t=1", 42, "bduss-a")
        .await
        .unwrap();
    let _ = cached
        .probe_user_forum_level(101, "alpha", "tb.1.target", "bduss-a")
        .await
        .unwrap();
    let _ = cached.get_user_posts("tb.1.target", 1, "bduss-a").await.unwrap();

    // 删帖只失效对应吧 (101)，不影响其他吧 (102)
    cached.del_thread("bduss-a", None, 101, 1).await.unwrap();
    let _ = cached.resolve_forum("alpha", "bduss-a", None).await.unwrap();
    let _ = cached.get_threads(101, "alpha", 1, 5, "bduss-a").await.unwrap();
    let _ = cached.get_threads(102, "beta", 1, 5, "bduss-a").await.unwrap();
    assert_eq!(raw.forum_calls.load(Ordering::SeqCst), 2);
    assert_eq!(raw.threads_calls.load(Ordering::SeqCst), 3);

    // 封禁同时失效目标吧和目标用户相关缓存
    cached
        .block(
            "bduss-a",
            101,
            "alpha",
            "tb.1.target?t=99",
            1,
            "spam",
            LoopBanFlagMode::Auto,
        )
        .await
        .unwrap();
    let _ = cached.resolve_user("target", "bduss-a").await.unwrap();
    let _ = cached
        .get_user_follow_forums("tb.1.target", 42, "bduss-a")
        .await
        .unwrap();
    let _ = cached
        .probe_user_forum_level(101, "alpha", "tb.1.target", "bduss-a")
        .await
        .unwrap();
    let _ = cached.get_user_posts("tb.1.target", 1, "bduss-a").await.unwrap();
    assert_eq!(raw.user_calls.load(Ordering::SeqCst), 2);
    assert_eq!(raw.follows_calls.load(Ordering::SeqCst), 2);
    assert_eq!(raw.probe_calls.load(Ordering::SeqCst), 2);
    assert_eq!(raw.user_posts_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn cache_keys_isolate_different_accounts() {
    let raw = Arc::new(CountingGateway::new(Duration::ZERO));
    let cached = CachedTiebaGateway::wrap(raw.clone());

    let page_a = cached.get_threads(10, "f10", 1, 5, "account-a").await.unwrap();
    let page_b = cached.get_threads(10, "f10", 1, 5, "account-b").await.unwrap();
    assert_eq!(page_a.items[0].snippet, "account-a");
    assert_eq!(page_b.items[0].snippet, "account-b");
    assert_eq!(raw.threads_calls.load(Ordering::SeqCst), 2);

    // 确认缓存键中不包含明文 BDUSS
    let guard = lock_unpoisoned(&cached.state);
    assert!(guard.entries.keys().all(|k| !k.contains("account-a") && !k.contains("account-b")));
}

#[tokio::test]
async fn bounded_capacity_evicts_oldest_entries() {
    let raw = Arc::new(CountingGateway::new(Duration::ZERO));
    let cached = CachedTiebaGateway::with_config(
        raw.clone(),
        ReadCacheConfig {
            max_entries: 2,
            ..Default::default()
        },
    );

    let _ = cached.get_bawu_info(1).await.unwrap();
    let _ = cached.get_bawu_info(2).await.unwrap();
    // 访问 1 使其变为最近使用
    let _ = cached.get_bawu_info(1).await.unwrap();
    let _ = cached.get_bawu_info(3).await.unwrap();

    assert_eq!(cached.stats().entries, 2);
    let _ = cached.get_bawu_info(1).await.unwrap();
    // 1 仍在缓存内，所以总上游调用次数仍为 3
    assert_eq!(raw.bawu_calls.load(Ordering::SeqCst), 3);
    let _ = cached.get_bawu_info(2).await.unwrap();
    // 2 已被淘汰，再次查询会触发第 4 次上游调用
    assert_eq!(raw.bawu_calls.load(Ordering::SeqCst), 4);
}

#[test]
fn cached_gateway_supports_dyn_trait_new_constructor() {
    let dyn_gw: Arc<dyn TiebaGateway> = Arc::new(FixtureTiebaClient::default());
    let wrapped = CachedTiebaGateway::new(dyn_gw);
    assert_eq!(wrapped.stats().entries, 0);
    wrapped.clear();
}

#[test]
fn risk_breaker_escalates_and_resets_on_success() {
    let breaker = AccountRiskBreaker::with_policy(
        3,
        vec![
            Duration::from_secs(60),
            Duration::from_secs(180),
            Duration::from_secs(600),
        ],
        Duration::from_secs(900),
        0.0,
    );

    assert!(!breaker.is_cooling_down("acc-1"));
    assert!(breaker.record_risk("acc-1").is_none());
    assert!(breaker.record_risk("acc-1").is_none());
    assert!(!breaker.is_cooling_down("acc-1"));

    // 第 3 次连续命中 -> 60s
    let cd1 = breaker.record_risk("acc-1").unwrap();
    assert_eq!(cd1, Duration::from_secs(60));
    assert!(breaker.is_cooling_down("acc-1"));
    assert!(!breaker.is_cooling_down("acc-2"));

    // 第 4 次 -> 180s
    let cd2 = breaker.record_risk("acc-1").unwrap();
    assert_eq!(cd2, Duration::from_secs(180));

    // 第 5 次 -> 600s
    let cd3 = breaker.record_risk("acc-1").unwrap();
    assert_eq!(cd3, Duration::from_secs(600));

    // 第 6 次封顶 600s
    let cd4 = breaker.record_risk("acc-1").unwrap();
    assert_eq!(cd4, Duration::from_secs(600));

    // 成功后立刻解除冷却并重置阶梯
    breaker.record_success("acc-1");
    assert!(!breaker.is_cooling_down("acc-1"));
    assert!(breaker.record_risk("acc-1").is_none());
    assert!(breaker.record_risk("acc-1").is_none());
    assert_eq!(breaker.record_risk("acc-1"), Some(Duration::from_secs(60)));
}

#[test]
fn risk_breaker_default_applies_bounded_jitter() {
    let breaker = AccountRiskBreaker::new();
    assert!(breaker.record_risk("acc-j").is_none());
    assert!(breaker.record_risk("acc-j").is_none());
    let cd = breaker.record_risk("acc-j").unwrap();
    assert!(cd >= Duration::from_secs(60) && cd <= Duration::from_secs(66));
}

#[tokio::test]
async fn inflight_read_does_not_repopulate_after_invalidation() {
    let raw = Arc::new(CountingGateway::new(Duration::from_millis(80)));
    let cached = Arc::new(CachedTiebaGateway::wrap(raw.clone()));
    let gw = cached.clone();
    let reader = tokio::spawn(async move {
        gw.get_threads(55, "stale-test", 1, 5, "bduss-a").await.unwrap()
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    cached.invalidate_forum(55);
    let _ = reader.await.unwrap();
    assert_eq!(cached.stats().entries, 0);
    let _ = cached.get_threads(55, "stale-test", 1, 5, "bduss-a").await.unwrap();
    assert_eq!(raw.threads_calls.load(Ordering::SeqCst), 2);
}

/// 只计数消息请求；其余方法沿用离线回放。
#[derive(Default)]
struct MessageGateway {
    calls: AtomicU64,
    risk_code: std::sync::atomic::AtomicI64,
}

impl MessageGateway {
    fn reply(&self, bduss: &str) -> Result<u32> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match self.risk_code.load(Ordering::SeqCst) {
            0 => Ok(bduss.len() as u32),
            code => Err(TiebaError::remote(code)),
        }
    }
}

// async_trait 只识别展开后的完整 impl，因此由宏一次性生成整块实现
macro_rules! message_only_gateway {
    ({ $($extra:tt)* } $($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        #[async_trait]
        impl TiebaGateway for MessageGateway {
            $($extra)*
            $(async fn $name(&self, $($arg: $ty),*) -> Result<$ret> {
                $(let _ = $arg;)*
                Err(TiebaError::Invalid("测试网关未实现"))
            })*
        }
    };
}

message_only_gateway! {
    {
        async fn get_message_unread(&self, b: &str, _: bool) -> Result<MessageUnreadSummary> {
            Ok(MessageUnreadSummary::from_counts(self.reply(b)?, 0, 0, 0, None))
        }
        async fn get_reply_me(&self, b: &str, p: u32, _: bool) -> Result<TiebaMessagePage> {
            self.reply(b).map(|_| TiebaMessagePage::empty(p))
        }
        async fn get_at_me(&self, b: &str, p: u32, _: bool) -> Result<TiebaMessagePage> {
            self.reply(b).map(|_| TiebaMessagePage::empty(p))
        }
    }
    get_self_info(b: &str, s: Option<&str>) -> SelfInfo;
    qr_login_start() -> QrLoginSession;
    qr_login_poll(sign: &str) -> QrLoginPoll;
    resolve_forum(n: &str, b: &str, s: Option<&str>) -> Forum;
    get_forum_detail(fid: i64, b: &str) -> Forum;
    get_follow_forums(b: &str) -> Vec<Forum>;
    get_bawu_info(fid: i64) -> Vec<BawuMember>;
    get_threads(f: i64, n: &str, p: u32, s: i32, b: &str) -> Page<ThreadSummary>;
    get_posts(t: i64, p: u32, l: bool, b: &str) -> ThreadDetail;
    get_comments(t: i64, pid: i64, p: u32, b: &str) -> Page<CommentItem>;
    resolve_user(q: &str, b: &str) -> UserCard;
    get_user_posts(q: &str, p: u32, b: &str) -> Vec<ContentSnapshot>;
    block(b: &str, f: i64, n: &str, p: &str, d: u32, r: &str, m: LoopBanFlagMode) -> ();
    unblock(b: &str, s: Option<&str>, f: i64, u: i64, p: &str) -> ();
    get_blocks(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BanListEntry>;
    del_thread(b: &str, s: Option<&str>, f: i64, t: i64) -> ();
    del_post(b: &str, s: Option<&str>, f: i64, t: i64, p: i64) -> ();
    recover_thread(b: &str, s: Option<&str>, f: i64, t: i64) -> ();
    recover_post(b: &str, s: Option<&str>, f: i64, t: i64, p: i64) -> ();
    get_unblock_appeals(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<UnblockAppeal>;
    handle_unblock_appeals(b: &str, s: Option<&str>, f: i64, a: &[i64], r: bool) -> ();
    get_bawu_postlogs(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BawuLogItem>;
    get_bawu_userlogs(b: &str, s: Option<&str>, f: i64, p: u32) -> Vec<BawuLogItem>;
}

#[tokio::test]
async fn messages_are_cached_per_account_and_force_refresh_is_throttled() {
    let inner = Arc::new(MessageGateway::default());
    let gw = CachedTiebaGateway::wrap(inner.clone());
    let calls = || inner.calls.load(Ordering::SeqCst);

    assert_eq!(gw.get_message_unread("aa", false).await.unwrap().reply_me, 2);
    assert_eq!(gw.get_message_unread("aa", false).await.unwrap().reply_me, 2);
    assert_eq!(calls(), 1);
    // 不同账号绝不共用缓存
    assert_eq!(gw.get_message_unread("bbb", false).await.unwrap().reply_me, 3);
    assert_eq!(calls(), 2);
    // 手动刷新穿透缓存，但短时间连点只放行一次
    gw.get_message_unread("aa", true).await.unwrap();
    assert_eq!(calls(), 3);
    gw.get_message_unread("aa", true).await.unwrap();
    assert_eq!(calls(), 3);
    // 列表按类型与页码分键
    gw.get_reply_me("aa", 1, false).await.unwrap();
    gw.get_reply_me("aa", 1, false).await.unwrap();
    gw.get_reply_me("aa", 2, false).await.unwrap();
    gw.get_at_me("aa", 1, false).await.unwrap();
    assert_eq!(calls(), 6);
}

#[test]
fn message_defaults_match_the_agreed_intervals() {
    let cfg = ReadCacheConfig::default();
    assert_eq!(cfg.message_unread_ttl, Duration::from_secs(60));
    assert_eq!(cfg.message_list_ttl, Duration::from_secs(60));
    assert_eq!(
        cfg.message_backoff_steps,
        [600, 1800, 7200].map(Duration::from_secs)
    );
}

#[tokio::test]
async fn message_risk_pauses_only_that_account_with_growing_backoff() {
    for code in [40, 429, 220001, 340006] {
        let inner = Arc::new(MessageGateway::default());
        let gw = CachedTiebaGateway::with_config(
            inner.clone(),
            ReadCacheConfig {
                message_backoff_steps: vec![
                    Duration::from_millis(60),
                    Duration::from_secs(600),
                ],
                ..Default::default()
            },
        );
        inner.risk_code.store(code, Ordering::SeqCst);
        assert!(matches!(
            gw.get_message_unread("aa", false).await,
            Err(TiebaError::Remote { code: c, .. }) if c == code
        ));
        // 暂停期内无论哪个列表、是否手动刷新，都不再请求贴吧
        assert!(matches!(
            gw.get_reply_me("aa", 1, true).await,
            Err(TiebaError::CoolingDown { .. })
        ));
        assert_eq!(inner.calls.load(Ordering::SeqCst), 1);
        // 其他账号不受影响
        inner.risk_code.store(0, Ordering::SeqCst);
        assert!(gw.get_message_unread("bbb", false).await.is_ok());
        // 第一档结束后再次触发，进入更长的第二档
        tokio::time::sleep(Duration::from_millis(90)).await;
        inner.risk_code.store(code, Ordering::SeqCst);
        assert!(gw.get_message_unread("aa", false).await.is_err());
        match gw.get_message_unread("aa", false).await {
            Err(TiebaError::CoolingDown { retry_after_secs }) => {
                assert!(retry_after_secs >= 590, "{retry_after_secs}");
            }
            other => panic!("应处于第二档暂停：{other:?}"),
        }
    }
}

#[test]
fn invalidate_user_and_prefix_bump_content_version() {
    let inner: Arc<dyn TiebaGateway> = Arc::new(
        crate::FixtureTiebaClient::with_guard(crate::TestWriteGuard::default()),
    );
    let cached = CachedTiebaGateway::new(inner);
    let v0 = cached.content_version();
    cached.invalidate_prefix("hot_topic:");
    let v1 = cached.content_version();
    assert!(v1 > v0, "invalidate_prefix should bump content_version");
    cached.invalidate_user("tb.1.demo", Some(42));
    let v2 = cached.content_version();
    assert!(v2 > v1, "invalidate_user should bump content_version");
}

struct Wave115CountingGateway {
    inner: FixtureTiebaClient,
    official_calls: AtomicU64,
    fans_calls: AtomicU64,
    follows_calls: AtomicU64,
    blocks_calls: AtomicU64,
    threads_calls: AtomicU64,
}

impl Wave115CountingGateway {
    fn new() -> Self {
        Self {
            inner: FixtureTiebaClient::with_guard(crate::TestWriteGuard::default()),
            official_calls: AtomicU64::new(0),
            fans_calls: AtomicU64::new(0),
            follows_calls: AtomicU64::new(0),
            blocks_calls: AtomicU64::new(0),
            threads_calls: AtomicU64::new(0),
        }
    }
}

#[async_trait::async_trait]
impl TiebaGateway for Wave115CountingGateway {
    async fn qr_login_start(&self) -> Result<QrLoginSession> {
        self.inner.qr_login_start().await
    }
    async fn qr_login_poll(&self, sign: &str) -> Result<QrLoginPoll> {
        self.inner.qr_login_poll(sign).await
    }
    async fn get_self_info(&self, bduss: &str, stoken: Option<&str>) -> Result<SelfInfo> {
        self.inner.get_self_info(bduss, stoken).await
    }
    async fn get_follow_forums(&self, bduss: &str) -> Result<Vec<Forum>> {
        self.inner.get_follow_forums(bduss).await
    }
    async fn resolve_forum(
        &self,
        fname: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<Forum> {
        self.inner.resolve_forum(fname, bduss, stoken).await
    }
    async fn get_forum_detail(&self, fid: i64, bduss: &str) -> Result<Forum> {
        self.inner.get_forum_detail(fid, bduss).await
    }
    async fn get_bawu_info(&self, fid: i64) -> Result<Vec<BawuMember>> {
        self.inner.get_bawu_info(fid).await
    }
    async fn get_threads(
        &self,
        fid: i64,
        fname: &str,
        page: u32,
        sort: i32,
        bduss: &str,
    ) -> Result<Page<ThreadSummary>> {
        self.threads_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.get_threads(fid, fname, page, sort, bduss).await
    }
    async fn get_posts(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
        bduss: &str,
    ) -> Result<ThreadDetail> {
        self.inner.get_posts(tid, page, lz_only, bduss).await
    }
    async fn get_comments(
        &self,
        tid: i64,
        pid: i64,
        page: u32,
        bduss: &str,
    ) -> Result<Page<CommentItem>> {
        self.inner.get_comments(tid, pid, page, bduss).await
    }
    async fn resolve_user(&self, portrait_or_name: &str, bduss: &str) -> Result<UserCard> {
        self.inner.resolve_user(portrait_or_name, bduss).await
    }
    async fn get_user_posts(
        &self,
        portrait_or_uid: &str,
        page: u32,
        bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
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
    ) -> Result<()> {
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
    ) -> Result<()> {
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
    ) -> Result<Vec<BanListEntry>> {
        self.blocks_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.get_blocks(bduss, stoken, fid, page).await
    }
    async fn del_thread(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> Result<()> {
        self.inner.del_thread(bduss, stoken, fid, tid).await
    }
    async fn del_post(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.inner.del_post(bduss, stoken, fid, tid, pid).await
    }
    async fn recover_thread(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> Result<()> {
        self.inner.recover_thread(bduss, stoken, fid, tid).await
    }
    async fn recover_post(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.inner.recover_post(bduss, stoken, fid, tid, pid).await
    }
    async fn get_unblock_appeals(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<UnblockAppeal>> {
        self.inner.get_unblock_appeals(bduss, stoken, fid, page).await
    }
    async fn handle_unblock_appeals(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        appeal_ids: &[i64],
        refuse: bool,
    ) -> Result<()> {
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
    ) -> Result<Vec<BawuLogItem>> {
        self.inner.get_bawu_postlogs(bduss, stoken, fid, page).await
    }
    async fn get_bawu_userlogs(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.inner.get_bawu_userlogs(bduss, stoken, fid, page).await
    }
    async fn get_official_notices(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<OfficialNoticesPage> {
        self.official_calls.fetch_add(1, Ordering::SeqCst);
        Ok(OfficialNoticesPage {
            items: vec![
                OfficialNoticeItem {
                    id: "n1".into(),
                    category: "bazhu".into(),
                    title: "吧主通知".into(),
                    content: "待处理申诉".into(),
                    forum_name: "测试".into(),
                    fid: 1001,
                    tid: 0,
                    cover_url: String::new(),
                    link_url: String::new(),
                    created_at: Utc::now(),
                    unread: true,
                },
                OfficialNoticeItem {
                    id: "n2".into(),
                    category: "system".into(),
                    title: "系统通知".into(),
                    content: "系统消息".into(),
                    forum_name: String::new(),
                    fid: 0,
                    tid: 0,
                    cover_url: String::new(),
                    link_url: String::new(),
                    created_at: Utc::now(),
                    unread: true,
                },
            ],
            unread_bazhu: 1,
            unread_broadcast: 0,
            unread_station: 0,
            unread_system: 1,
        })
    }
    async fn get_user_fans(
        &self,
        user_id: i64,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        self.fans_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.get_user_fans(user_id, page, bduss).await
    }
    async fn get_user_follows(
        &self,
        user_id: i64,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        self.follows_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.get_user_follows(user_id, page, bduss).await
    }
}

#[tokio::test]
async fn wave115_official_notices_fans_blocks_and_threads_caching() {
    let inner = Arc::new(Wave115CountingGateway::new());
    let cached = CachedTiebaGateway::new(inner.clone());

    // 1) 官方通知 60s 缓存 + mark_official_notices_read 就地清理 + invalidate 强制刷新
    let p1 = cached.get_official_notices("bduss_a", None).await.unwrap();
    assert_eq!(p1.unread_bazhu, 1);
    assert_eq!(p1.unread_system, 1);
    let _ = cached.get_official_notices("bduss_a", None).await.unwrap();
    assert_eq!(inner.official_calls.load(Ordering::SeqCst), 1);

    let updated = cached
        .mark_official_notices_read("bduss_a", None, Some("bazhu"))
        .expect("cached entry should be updated in-place");
    assert_eq!(updated.unread_bazhu, 0);
    assert_eq!(updated.unread_system, 1);

    let p2 = cached.get_official_notices("bduss_a", None).await.unwrap();
    assert_eq!(p2.unread_bazhu, 0);
    assert_eq!(p2.unread_system, 1);
    assert_eq!(
        inner.official_calls.load(Ordering::SeqCst),
        1,
        "标记已读后再次打开消息页不得重新触发 IM 握手"
    );

    cached.invalidate_official_notices("bduss_a", None);
    let _ = cached.get_official_notices("bduss_a", None).await.unwrap();
    assert_eq!(inner.official_calls.load(Ordering::SeqCst), 2);

    // 2) 粉丝列表 & 关注列表 60s 缓存 + 强制刷新绕过
    let _ = cached.get_user_fans(42, 1, Some("bduss_a")).await.unwrap();
    let _ = cached.get_user_fans(42, 1, Some("bduss_a")).await.unwrap();
    assert_eq!(inner.fans_calls.load(Ordering::SeqCst), 1);
    cached.invalidate_user_fans(42, 1, Some("bduss_a"));
    let _ = cached.get_user_fans(42, 1, Some("bduss_a")).await.unwrap();
    assert_eq!(inner.fans_calls.load(Ordering::SeqCst), 2);

    let _ = cached.get_user_follows(42, 1, Some("bduss_a")).await.unwrap();
    let _ = cached.get_user_follows(42, 1, Some("bduss_a")).await.unwrap();
    assert_eq!(inner.follows_calls.load(Ordering::SeqCst), 1);

    // 3) block / unblock 后立即失效对应 fid 的封禁列表缓存
    let _ = cached.get_blocks("bduss_a", None, 1001, 1).await.unwrap();
    let _ = cached.get_blocks("bduss_a", None, 1001, 1).await.unwrap();
    assert_eq!(inner.blocks_calls.load(Ordering::SeqCst), 1);
    cached
        .block(
            "bduss_a",
            1001,
            "测试",
            "tb.1.luna",
            1,
            "test",
            LoopBanFlagMode::Auto,
        )
        .await
        .unwrap();
    let _ = cached.get_blocks("bduss_a", None, 1001, 1).await.unwrap();
    assert_eq!(
        inner.blocks_calls.load(Ordering::SeqCst),
        2,
        "block 成功后必须立刻失效 blocks 缓存"
    );
    let luna_uid = cached
        .resolve_user("tb.1.luna", "bduss_a")
        .await
        .unwrap()
        .user_id;
    cached
        .unblock("bduss_a", None, 1001, luna_uid, "tb.1.luna")
        .await
        .unwrap();
    let _ = cached.get_blocks("bduss_a", None, 1001, 1).await.unwrap();
    assert_eq!(
        inner.blocks_calls.load(Ordering::SeqCst),
        3,
        "unblock 成功后必须立刻失效 blocks 缓存"
    );

    // 4) get_cached_threads_within 复用 60s 内已缓存的 list_threads(fid, 1)
    let fname_1001 = cached
        .get_forum_detail(1001, "bduss_a")
        .await
        .unwrap()
        .fname;
    assert!(
        cached
            .get_cached_threads_within("bduss_a", 1001, 1, Duration::from_secs(60))
            .is_none()
    );
    let _ = cached
        .get_threads(1001, &fname_1001, 1, 0, "bduss_a")
        .await
        .unwrap();
    assert_eq!(inner.threads_calls.load(Ordering::SeqCst), 1);
    let reused = cached
        .get_cached_threads_within("bduss_a", 1001, 1, Duration::from_secs(60))
        .expect("should reuse cached page-1 threads within 60s");
    assert!(!reused.items.is_empty());
    assert_eq!(inner.threads_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn posts_cache_separates_asc_desc_and_hot_sorts() {
    use crate::fixture::FixtureTiebaClient;

    let cached = CachedTiebaGateway::wrap(Arc::new(FixtureTiebaClient::new()));
    let asc = cached
        .get_posts_sorted(3021, 1, false, PostSort::Asc, "bduss_a")
        .await
        .unwrap();
    let desc = cached
        .get_posts_sorted(3021, 1, false, PostSort::Desc, "bduss_a")
        .await
        .unwrap();
    let hot = cached
        .get_posts_sorted(3021, 1, false, PostSort::Hot, "bduss_a")
        .await
        .unwrap();
    let asc_again = cached
        .get_posts_sorted(3021, 1, false, PostSort::Asc, "bduss_a")
        .await
        .unwrap();

    // 1 楼主楼在三种排序下均应保留在首位
    assert_eq!(asc.posts[0].floor, 1);
    assert_eq!(desc.posts[0].floor, 1);
    assert_eq!(hot.posts[0].floor, 1);
    // 正序与倒序的回复楼层顺序明显不同
    assert!(asc.posts[1].floor < asc.posts.last().unwrap().floor);
    assert!(desc.posts[1].floor > desc.posts.last().unwrap().floor);
    // 热门排序按点赞数降序排列（平票按楼层升序）
    for pair in hot.posts[1..].windows(2) {
        let ord = pair[1]
            .agree_num
            .cmp(&pair[0].agree_num)
            .then_with(|| pair[0].floor.cmp(&pair[1].floor));
        assert!(ord != std::cmp::Ordering::Greater, "hot sort should order by agree_num desc then floor asc");
    }
    // 再次读取正序仍命中正序缓存而非被倒序/热门污染
    assert_eq!(
        asc.posts.iter().map(|p| p.pid).collect::<Vec<_>>(),
        asc_again.posts.iter().map(|p| p.pid).collect::<Vec<_>>()
    );
}

#[test]
fn beijing_cst_date_key_rolls_over_at_utc_16_00() {
    let before_midnight_cst = chrono::DateTime::parse_from_rfc3339("2027-01-01T15:59:59Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let after_midnight_cst = chrono::DateTime::parse_from_rfc3339("2027-01-01T16:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert_eq!(beijing_cst_date_key_for(before_midnight_cst), "2027-01-01");
    assert_eq!(beijing_cst_date_key_for(after_midnight_cst), "2027-01-02");
}

#[tokio::test]
async fn sign_forum_list_cache_is_scoped_by_cst_day_and_invalidatable() {
    use crate::fixture::FixtureTiebaClient;

    let cached = CachedTiebaGateway::wrap(Arc::new(FixtureTiebaClient::new()));
    let snap = cached.get_forum_list_for_sign("bduss_sign").await.unwrap();
    assert!(!snap.forums.is_empty());

    let auth = auth_fingerprint("bduss_sign", None);
    let today_key = format!("sign_forum_list:{auth}:{}", beijing_cst_date_key());
    {
        let guard = lock_unpoisoned(&cached.state);
        assert!(
            guard.entries.contains_key(&today_key),
            "sign_forum_list cache key must include Beijing CST date: {today_key}"
        );
    }

    // local_follow_state 应能正常读取带日期后缀的 sign_forum_list 缓存条目
    let (listed, _) = cached.local_follow_state("bduss_sign");
    assert!(listed.is_some());

    // 主动失效后，缓存键应被彻底清空
    cached.invalidate_sign_list();
    let guard = lock_unpoisoned(&cached.state);
    assert!(!guard.entries.contains_key(&today_key));
}
