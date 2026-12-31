use super::*;
use async_trait::async_trait;
use std::sync::atomic::AtomicBool;
use tieba_prime_tieba::{BawuMember, Page, QrLoginPoll, SelfInfo};

struct MockBlockGateway {
    fail_msg: Mutex<Option<&'static str>>,
    self_info: SelfInfo,
    block_called: AtomicBool,
}

#[async_trait]
impl TiebaGateway for MockBlockGateway {
    async fn get_self_info(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> tieba_prime_tieba::Result<SelfInfo> {
        Ok(self.self_info.clone())
    }
    async fn qr_login_start(&self) -> tieba_prime_tieba::Result<QrLoginSession> {
        Err(TiebaError::Invalid("unused"))
    }
    async fn qr_login_poll(&self, _sign: &str) -> tieba_prime_tieba::Result<QrLoginPoll> {
        Err(TiebaError::Invalid("unused"))
    }
    async fn resolve_forum(
        &self,
        fname: &str,
        _b: &str,
        _s: Option<&str>,
    ) -> tieba_prime_tieba::Result<Forum> {
        Ok(Forum {
            fid: 1001,
            fname: fname.to_string(),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 1,
            post_num: 1,
            thread_num: 0,
            nav_tabs: Vec::new(),
            bawu_role: BawuRole::Manager,
            mod_check_status: ModCheckStatus::Confirmed,
            managed_by_account_id: None,
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: Utc::now(),
        })
    }
    async fn get_forum_detail(
        &self,
        fid: i64,
        _bduss: &str,
    ) -> tieba_prime_tieba::Result<Forum> {
        Ok(Forum {
            fid,
            fname: format!("详情吧{fid}"),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 1,
            post_num: 1,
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
        Ok(vec![])
    }
    async fn get_bawu_info(&self, _fid: i64) -> tieba_prime_tieba::Result<Vec<BawuMember>> {
        Ok(vec![])
    }
    async fn get_threads(
        &self,
        _f: i64,
        _n: &str,
        _p: u32,
        _s: i32,
        _b: &str,
    ) -> tieba_prime_tieba::Result<Page<ThreadSummary>> {
        Err(TiebaError::Invalid("unused"))
    }
    async fn get_posts(
        &self,
        _t: i64,
        _p: u32,
        _lz: bool,
        _b: &str,
    ) -> tieba_prime_tieba::Result<ThreadDetail> {
        Err(TiebaError::Invalid("unused"))
    }
    async fn get_comments(
        &self,
        _t: i64,
        _pid: i64,
        _p: u32,
        _b: &str,
    ) -> tieba_prime_tieba::Result<Page<CommentItem>> {
        Err(TiebaError::Invalid("unused"))
    }
    async fn resolve_user(
        &self,
        query: &str,
        _b: &str,
    ) -> tieba_prime_tieba::Result<UserCard> {
        Ok(UserCard {
            user_id: 42,
            tieba_uid: 4200,
            user_name: "target_user".to_string(),
            nick_name: "测试目标".to_string(),
            portrait: query.to_string(),
            avatar_url: String::new(),
            tb_age: "1".to_string(),
            ip_location: String::new(),
            intro: String::new(),
            post_num: 0,
            fan_num: 0,
            follow_num: 0,
            like_forum_num: 0,
            total_agree_num: 0,
            is_followed: false,
            sex: 0,
            is_svip: false,
            is_hide_posts: false,
            recent_posts: vec![],
            local_snapshots: vec![],
            local_note: None,
            managed_forum_statuses: vec![],
        })
    }
    async fn get_user_posts(
        &self,
        _portrait_or_uid: &str,
        _page: u32,
        _bduss: &str,
    ) -> tieba_prime_tieba::Result<Vec<ContentSnapshot>> {
        Ok(vec![])
    }
    async fn block(
        &self,
        _b: &str,
        _fid: i64,
        _fname: &str,
        _portrait: &str,
        _day: u32,
        _reason: &str,
        _mode: LoopBanFlagMode,
    ) -> tieba_prime_tieba::Result<()> {
        self.block_called.store(true, Ordering::SeqCst);
        if let Some(message) = *self.fail_msg.lock().await {
            return Err(TiebaError::remote_msg(2280019, message));
        }
        Ok(())
    }
    async fn unblock(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _u: i64,
        _p: &str,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn get_blocks(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<BanListEntry>> {
        Ok(vec![])
    }
    async fn del_thread(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _t: i64,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn del_post(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _t: i64,
        _p: i64,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn recover_thread(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _t: i64,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn recover_post(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _t: i64,
        _p: i64,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn get_unblock_appeals(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<UnblockAppeal>> {
        Ok(vec![])
    }
    async fn handle_unblock_appeals(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _appeal_ids: &[i64],
        _refuse: bool,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn get_bawu_postlogs(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<BawuLogItem>> {
        Ok(vec![])
    }
    async fn get_bawu_userlogs(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<BawuLogItem>> {
        Ok(vec![])
    }
}

async fn make_live_state(mock: Arc<MockBlockGateway>, is_svip: bool) -> (AppState, String) {
    let cfg = ServerConfig {
        fixture_mode: false,
        database_url: "sqlite::memory:".to_string(),
        ..Default::default()
    };
    let mut state = AppState::init(cfg).await.expect("init live state");
    state.tieba = mock;
    let acc_id = "acc-self-heal".to_string();
    let now = Utc::now();
    let acc = Account {
        id: acc_id.clone(),
        label: "测试号".to_string(),
        role: AccountRole::Moderator,
        user_id: 100,
        tieba_uid: 1000,
        user_name: "mod_test".to_string(),
        nick_name: "旧昵称".to_string(),
        portrait: "tb.1.mod".to_string(),
        avatar_url: String::new(),
        is_svip,
        max_block_days: if is_svip { 90 } else { 10 },
        health: AccountHealth::Active,
        has_stoken: true,
        is_default: true,
        created_at: now,
        updated_at: now,
    };
    state
        .store
        .upsert_account(&acc, "mock-bduss", Some("mock-stoken"))
        .await
        .unwrap();
    state
        .store
        .upsert_forum(&Forum {
            fid: 1001,
            fname: "测试吧".to_string(),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 10,
            post_num: 100,
            thread_num: 0,
            nav_tabs: Vec::new(),
            bawu_role: BawuRole::Manager,
            mod_check_status: ModCheckStatus::Confirmed,
            managed_by_account_id: Some(acc_id.clone()),
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: now,
        })
        .await
        .unwrap();
    (state, acc_id)
}

#[tokio::test]
async fn live_block_self_heals_svip_upgrade_and_emits_ws() {
    let mock = Arc::new(MockBlockGateway {
        fail_msg: Mutex::new(None),
        self_info: SelfInfo {
            user_id: 100,
            tieba_uid: 1000,
            user_name: "mod_test".to_string(),
            nick_name: "新昵称".to_string(),
            portrait: "tb.1.mod".to_string(),
            avatar_url: String::new(),
            is_svip: true,
            max_block_days: 90,
        },
        block_called: AtomicBool::new(false),
    });
    let (state, acc_id) = make_live_state(mock.clone(), false).await;
    let mut rx = state.ws.subscribe();
    let req = BlockRequest {
        fids: vec![1001],
        target: "tb.1.target".to_string(),
        day: 30,
        reason: "测试自愈".to_string(),
        account_id: Some(acc_id.clone()),
        flag_mode: Some(LoopBanFlagMode::Auto),
        also_add_loop_ban: Some(false),
        loop_interval_hours: None,
    };
    let res = state.execute_block_request(&req, "test").await.unwrap();
    assert!(mock.block_called.load(Ordering::SeqCst));
    assert!(res[0].ok);
    let updated = state
        .store
        .get_account_with_secrets(&acc_id)
        .await
        .unwrap()
        .unwrap();
    assert!(updated.account.is_svip);
    assert_eq!(updated.account.max_block_days, 90);
    assert!(matches!(
        rx.try_recv().unwrap(),
        WsEvent::AccountUpdated {
            is_svip: true,
            max_block_days: 90,
            ..
        }
    ));
}

#[tokio::test]
async fn live_block_self_heals_svip_downgrade_on_limit_error() {
    let mock = Arc::new(MockBlockGateway {
        fail_msg: Mutex::new(Some("仅超级会员可封禁超过10天")),
        self_info: SelfInfo {
            user_id: 100,
            tieba_uid: 1000,
            user_name: "mod_test".to_string(),
            nick_name: "旧昵称".to_string(),
            portrait: "tb.1.mod".to_string(),
            avatar_url: String::new(),
            is_svip: false,
            max_block_days: 10,
        },
        block_called: AtomicBool::new(false),
    });
    let (state, acc_id) = make_live_state(mock, true).await;
    let mut rx = state.ws.subscribe();
    let req = BlockRequest {
        fids: vec![1001],
        target: "tb.1.target".to_string(),
        day: 90,
        reason: "测试降级".to_string(),
        account_id: Some(acc_id.clone()),
        flag_mode: Some(LoopBanFlagMode::Auto),
        also_add_loop_ban: Some(false),
        loop_interval_hours: None,
    };
    let res = state.execute_block_request(&req, "test").await.unwrap();
    assert!(!res[0].ok);
    assert!(res[0].message.contains("需有效贴吧超级会员"));
    let updated = state
        .store
        .get_account_with_secrets(&acc_id)
        .await
        .unwrap()
        .unwrap();
    assert!(!updated.account.is_svip);
    assert_eq!(updated.account.max_block_days, 10);
    assert!(matches!(
        rx.try_recv().unwrap(),
        WsEvent::AccountUpdated {
            is_svip: false,
            max_block_days: 10,
            ..
        }
    ));
}

#[tokio::test]
async fn startup_svip_self_heal_updates_non_svip_active_accounts() {
    let mock = Arc::new(MockBlockGateway {
        fail_msg: Mutex::new(None),
        self_info: SelfInfo {
            user_id: 100,
            tieba_uid: 1000,
            user_name: "mod_test".to_string(),
            nick_name: "新昵称".to_string(),
            portrait: "tb.1.mod".to_string(),
            avatar_url: "https://example.invalid/avatar.png".to_string(),
            is_svip: true,
            max_block_days: 90,
        },
        block_called: AtomicBool::new(false),
    });
    let (state, acc_id) = make_live_state(mock, false).await;
    let mut rx = state.ws.subscribe();
    state.self_heal_account_svip_profiles().await;
    let updated = state
        .store
        .get_account_with_secrets(&acc_id)
        .await
        .unwrap()
        .unwrap();
    assert!(updated.account.is_svip);
    assert_eq!(updated.account.max_block_days, 90);
    assert_eq!(updated.account.nick_name, "新昵称");
    assert!(matches!(
        rx.try_recv().unwrap(),
        WsEvent::AccountUpdated {
            is_svip: true,
            max_block_days: 90,
            ..
        }
    ));
}

#[tokio::test]
async fn execute_block_request_rejects_self_and_fellow_moderator() {
    let state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let active = state
        .store
        .list_accounts()
        .await
        .unwrap()
        .into_iter()
        .next()
        .expect("fixture should have an active account");
    let bawu = state.tieba.get_bawu_info(1001).await.unwrap();
    let fellow = bawu
        .into_iter()
        .find(|m| m.portrait != active.portrait)
        .expect("fixture should have a fellow moderator in fid 1001");

    // 1. 封禁自己 -> 返回 ok: false 与明确中文提示（不触发远程封禁）
    let self_res = state
        .execute_block_request(
            &BlockRequest {
                target: active.portrait.clone(),
                fids: vec![1001],
                day: 1,
                reason: "测试".to_string(),
                account_id: Some(active.id.clone()),
                flag_mode: Some(LoopBanFlagMode::Auto),
                also_add_loop_ban: Some(false),
                loop_interval_hours: None,
            },
            "test",
        )
        .await
        .unwrap();
    assert_eq!(self_res.len(), 1);
    assert!(!self_res[0].ok);
    assert!(
        self_res[0].message.contains("不能封禁自己"),
        "unexpected self-ban message: {}",
        self_res[0].message
    );

    // 2. 封禁本吧其他吧务 -> 返回 ok: false 与明确中文提示
    let bawu_res = state
        .execute_block_request(
            &BlockRequest {
                target: fellow.portrait.clone(),
                fids: vec![1001],
                day: 1,
                reason: "测试".to_string(),
                account_id: Some(active.id),
                flag_mode: Some(LoopBanFlagMode::Auto),
                also_add_loop_ban: Some(false),
                loop_interval_hours: None,
            },
            "test",
        )
        .await
        .unwrap();
    assert_eq!(bawu_res.len(), 1);
    assert!(!bawu_res[0].ok);
    assert!(
        bawu_res[0]
            .message
            .contains("对方是本吧吧务，不能直接封禁"),
        "unexpected fellow-moderator message: {}",
        bawu_res[0].message
    );
}

#[tokio::test]
async fn execute_batch_job_resolves_before_whitelist_and_bawu_protection() {
    let state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let active = state
        .store
        .list_accounts()
        .await
        .unwrap()
        .into_iter()
        .next()
        .expect("fixture should have an active account");
    let bawu = state.tieba.get_bawu_info(1001).await.unwrap();
    let fellow = bawu
        .into_iter()
        .find(|m| m.portrait != active.portrait)
        .expect("fixture should have a fellow moderator");

    let target_user = state
        .tieba
        .resolve_user("tb.1.test_alt", "fixture_bduss")
        .await
        .unwrap();
    state
        .store
        .upsert_user_note(&UserLocalNote {
            portrait: target_user.portrait.clone(),
            alias: target_user.nick_name.clone(),
            tags: vec![],
            color: String::new(),
            is_whitelisted: true,
            memo: "白名单测试".to_string(),
            violation_count: 0,
            updated_at: Utc::now(),
        })
        .await
        .unwrap();

    let now = Utc::now();
    let job = BatchBanJob {
        id: Uuid::new_v4().to_string(),
        account_id: active.id.clone(),
        fid: 1001,
        fname: "测试吧".to_string(),
        day: 1,
        reason: "批量测试".to_string(),
        status: BatchJobStatus::Pending,
        total: 2,
        completed: 0,
        failed: 0,
        items: vec![
            BatchBanItem {
                id: Uuid::new_v4().to_string(),
                raw_input: target_user.nick_name.clone(),
                portrait: String::new(),
                nick_name: String::new(),
                status: "pending".to_string(),
                error: None,
            },
            BatchBanItem {
                id: Uuid::new_v4().to_string(),
                raw_input: fellow.nick_name.clone(),
                portrait: String::new(),
                nick_name: String::new(),
                status: "pending".to_string(),
                error: None,
            },
        ],
        created_at: now,
        updated_at: now,
    };
    state.store.upsert_batch_job(&job).await.unwrap();

    let done = state.execute_batch_job(&job.id).await.unwrap();
    assert_eq!(done.items.len(), 2);
    assert_eq!(done.items[0].portrait, target_user.portrait);
    assert_eq!(done.items[0].status, "skipped_protected");
    assert!(
        done.items[0]
            .error
            .as_deref()
            .unwrap_or("")
            .contains("白名单")
    );
    assert_eq!(done.items[1].portrait, fellow.portrait);
    assert_eq!(done.items[1].status, "skipped_protected");
    assert!(
        done.items[1]
            .error
            .as_deref()
            .unwrap_or("")
            .contains("吧务")
    );
}

#[tokio::test]
async fn protected_target_reason_fails_closed_when_bawu_info_fails() {
    let mock = Arc::new(W1cMockGateway {
        fail_bawu: AtomicBool::new(true),
        ..Default::default()
    });
    let (state, _acc_id) = test_make_state(mock).await;
    let reason = state
        .protected_target_reason(1001, "tb.1.unknown", 99999)
        .await
        .expect("should return Ok(Some(...)) fail-closed protection reason");
    assert!(
        reason
            .as_deref()
            .is_some_and(|s| s.contains("无法验证目标吧务身份")),
        "expected fail-closed protection reason, got {reason:?}"
    );
}

#[tokio::test]
async fn batch_job_guard_prevents_concurrent_retry_and_releases_on_drop() {
    let (state, _acc_id) = test_make_state(Arc::new(W1cMockGateway::default())).await;
    let g1 = state
        .try_acquire_batch_job("job-1")
        .expect("first acquire must succeed");
    assert!(
        state.try_acquire_batch_job("job-1").is_none(),
        "second concurrent acquire must be rejected"
    );
    drop(g1);
    assert!(
        state.try_acquire_batch_job("job-1").is_some(),
        "acquire must succeed after guard drops"
    );
}

#[test]
fn extract_dossier_top_keywords_filters_tieba_noise_and_keeps_repeated_terms() {
    let now = Utc::now();
    let make_reply = |title: &str, content: &str, pid: i64| ContentSnapshot {
        id: format!("r-{pid}"),
        fid: 100,
        fname: "示例讨论".into(),
        tid: 1,
        pid: Some(pid),
        cid: None,
        floor: Some(2),
        title: title.into(),
        content: content.into(),
        author_name: "u".into(),
        portrait: "tb.1.u".into(),
        images: Vec::new(),
        source: "tieba".into(),
        created_at: now,
    };
    let make_thread = |title: &str, content: &str, tid: i64| ContentSnapshot {
        id: format!("t-{tid}"),
        fid: 100,
        fname: "示例讨论".into(),
        tid,
        pid: None,
        cid: None,
        floor: Some(1),
        title: title.into(),
        content: content.into(),
        author_name: "u".into(),
        portrait: "tb.1.u".into(),
        images: Vec::new(),
        source: "tieba".into(),
        created_at: now,
    };

    // 还原真机实测截图中的典型噪声样本 + 用户本人重复词汇
    let timeline = vec![
        make_reply(
            "回复：吧友对吧务工作的疑惑解答",
            "回复 0002号候选人 : [图片] 吧务工作 确实不容易，规则执行 要公开透明",
            101,
        ),
        make_reply(
            "回复：吧友对吧务工作的疑惑解答",
            "回复 mahansi111 : 不断吹嘘那些所谓的 没啥用，还是看 规则执行 和 吧务工作",
            102,
        ),
        make_reply(
            "回复：关于贴吧环境讨论",
            "回复 @路人甲 : [表情] #(滑稽) https://tieba.baidu.com/p/123 id no 世界上还存在农村吗",
            103,
        ),
        make_reply(
            "回复：关于贴吧环境讨论",
            "回复：他们想方设法地分化群众 分享图片 吧务工作 每天都很忙",
            104,
        ),
        make_thread("规则执行记录汇总", "记录本月的 规则执行 情况", 201),
    ];

    let keywords = extract_dossier_top_keywords(&timeline, 20);
    let words: Vec<&str> = keywords.iter().map(|k| k.word.as_str()).collect();

    // 真实重复词必须排在前列且计数准确
    assert!(
        words.contains(&"吧务工作"),
        "应提取重复词 '吧务工作'，实际: {words:?}"
    );
    assert!(
        words.contains(&"规则执行"),
        "应提取重复词 '规则执行'，实际: {words:?}"
    );

    // 截图中的噪声词与只出现一次的整句一律不得出现
    for banned in [
        "回复",
        "关于",
        "图片",
        "吧友对吧务工作的疑惑解答",
        "0002号候选人",
        "mahansi111",
        "id",
        "no",
        "不断吹嘘那些所谓的",
        "世界上还存在农村吗",
        "他们想方设法地分化群众",
        "路人甲",
    ] {
        assert!(
            !words.contains(&banned),
            "噪声词 '{banned}' 不应出现在常用词中，实际: {words:?}"
        );
    }

    // 所有输出词频次必须 >= 2
    assert!(keywords.iter().all(|k| k.count >= 2));

    // 若每条发言都没有重复词，应返回空数组而非强塞 1 次整句
    let unique_only = vec![
        make_reply("回复：别人主帖标题", "回复 张三 : 今天天气不错", 301),
        make_reply("回复：别人主帖标题", "回复 李四 : [图片] 分享图片", 302),
    ];
    assert!(extract_dossier_top_keywords(&unique_only, 20).is_empty());
}

#[test]
fn dossier_keywords_reject_sliding_window_fragments_and_emoticon_names() {
    let mk = |pid: i64, content: &str| ContentSnapshot {
        id: format!("frag-{pid}"),
        fid: 1,
        fname: "测试".into(),
        tid: 100 + pid,
        pid: Some(pid),
        cid: None,
        floor: Some(2),
        portrait: "tb.1.fragment".into(),
        author_name: "测试用户".into(),
        title: String::new(),
        content: content.into(),
        images: vec![],
        created_at: Utc::now(),
        source: "history".into(),
    };
    let timeline = vec![
        mk(1, "古巴穷是自己造成的还是美国封锁造成的 #(吐舌) 吐舌"),
        mk(2, "古巴穷是自己造成的还是美国封锁造成的 吐舌 滑稽"),
        mk(3, "有时候觉得右派有时候觉得左派 #(滑稽)"),
        mk(4, "有时候觉得右派有时候觉得左派 吐舌"),
        mk(5, "今天认真讨论吧务工作，规则执行要严格"),
        mk(6, "明天继续做好吧务工作，保证规则执行到位"),
    ];
    let kws = extract_dossier_top_keywords(&timeline, 20);
    let words: Vec<&str> = kws.iter().map(|k| k.word.as_str()).collect();
    for forbidden in [
        "吐舌",
        "滑稽",
        "古巴穷是自",
        "巴穷是自己",
        "穷是自己造",
        "美国封锁造",
        "国封锁造成",
        "候觉得右派",
        "时候觉得右",
    ] {
        assert!(
            !words.contains(&forbidden),
            "不应出现断句碎片或表情名 `{forbidden}`，实际结果：{words:?}"
        );
    }
    assert!(
        words.contains(&"吧务工作") && words.contains(&"规则执行"),
        "正常高频词应被保留，实际结果：{words:?}"
    );
}

#[test]
fn dossier_keywords_strip_tieba_emoticons_and_stop_names() {
    let mk = |pid: i64, text: &str| ContentSnapshot {
        id: format!("emo-{pid}"),
        fid: 1,
        fname: "测试".into(),
        tid: pid,
        pid: Some(pid),
        cid: None,
        floor: Some(2),
        portrait: "tb.1.emo".into(),
        author_name: "测试用户".into(),
        title: String::new(),
        content: text.into(),
        images: Vec::new(),
        source: "user_post".into(),
        created_at: Utc::now(),
    };
    let timeline = vec![
        mk(
            1,
            "#(吐舌) [滑稽] 吐舌 滑稽 真正的高频讨论话题 捂嘴笑 笑眼 阴险 太开心",
        ),
        mk(
            2,
            "#(吐舌) [滑稽] 吐舌 滑稽 大家展开高频讨论 暗中观察 捂脸 菜刀 炸弹",
        ),
        mk(
            3,
            "＃（吐舌） [吐舌] 呀咩爹 差劲 好的 image_emoticon3 今天聊讨论话题很热闹",
        ),
        mk(
            4,
            "[吐舌] #(滑稽) 这个讨论话题值得继续高频讨论 吐舌 滑稽",
        ),
    ];
    let kws = extract_dossier_top_keywords(&timeline, 20);
    let words: Vec<&str> = kws.iter().map(|k| k.word.as_str()).collect();
    for forbidden in [
        "吐舌",
        "滑稽",
        "捂嘴笑",
        "笑眼",
        "阴险",
        "太开心",
        "暗中观察",
        "捂脸",
        "菜刀",
        "炸弹",
        "呀咩爹",
        "差劲",
        "好的",
        "image_emoticon",
    ] {
        assert!(
            !words.iter().any(|w| w.contains(forbidden)),
            "贴吧表情名 `{forbidden}` 不得泄露进高频词：{words:?}"
        );
    }
    assert!(
        words
            .iter()
            .any(|w| w.contains("高频讨论") || w.contains("讨论话题")),
        "真实高频讨论主题应保留，实际结果：{words:?}"
    );
}

#[tokio::test]
async fn forum_auth_tuple_prefers_forum_managed_by_account_id() {
    let state = AppState::init(ServerConfig {
        database_url: "sqlite::memory:".to_string(),
        fixture_mode: true,
        ..Default::default()
    })
    .await
    .unwrap();

    let accounts = state.store.list_accounts().await.unwrap();
    let default_acc = accounts[0].id.clone();

    let mut second = accounts[0].clone();
    second.id = "acc-bound-mod".to_string();
    second.user_id = 999888;
    second.user_name = "bound_mod".to_string();
    second.nick_name = "小吧主二号".to_string();
    second.portrait = "tb.1.boundmod".to_string();
    second.role = AccountRole::Moderator;
    state
        .store
        .upsert_account(&second, "bduss-bound-mod", Some("stoken-bound-mod"))
        .await
        .unwrap();

    let mut forum = state.store.get_forum(1001).await.unwrap().unwrap();
    forum.managed_by_account_id = Some(second.id.clone());
    state.store.upsert_forum(&forum).await.unwrap();

    // 未指定 account_id 时，应优先走目标贴吧绑定的 managed_by_account_id（而非默认首号）
    let (resolved_id, resolved_bduss, _) = state.forum_auth_tuple(1001, None, true).await.unwrap();
    assert_eq!(resolved_id, second.id);
    assert_eq!(resolved_bduss, "bduss-bound-mod");

    // 显式指定 account_id 时，尊重调用方指定账号
    let (explicit_id, _, _) = state
        .forum_auth_tuple(1001, Some(default_acc.as_str()), true)
        .await
        .unwrap();
    assert_eq!(explicit_id, default_acc);
}
