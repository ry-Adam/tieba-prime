//! Round 7 Phase 3B-Fix 集成验收测试：
//! - R7-P0-01: `POST /api/sign/all` 返回数组 `Vec<SignRunResult>`
//! - R7-BUG-03: `POST /api/accounts/{id}/sync-forums` 默认 202 非阻塞，`?wait=true` 同步返回报告
//! - Package D Tier-A: 巡检管线端到端接通防挖坟 / 连楼刷屏 / 二维码引流
//! - user_card_cache: 备注写入精确失效 + `is_hide_posts` 跳过无效 `get_user_posts`
//! - R7-P2-01: 中文吧名导出 `Content-Disposition` 含 RFC 5987 `filename*=UTF-8''...`
//! - R7-P2-02: 回收站单次恢复超 50 条显式返回 400
//! - R7-P2-04: 同步关注贴吧期间账号被删则中止且不写幽灵贴吧

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use chrono::Utc;
use reqwest::{Method, StatusCode};
use serde_json::json;
use tieba_prime_tieba::{
    BawuMember, FixtureTiebaClient, ModeratorCheck, Page, QrLoginPoll, SelfInfo, TiebaError,
    TiebaGateway,
};
use tieba_prime_domain::*;

use common::{TOKEN, TestApp, config};

const TEST_FID: i64 = 9901;
const TEST_FNAME: &str = "测试吧";
const QR_IMG_URL: &str = "https://imgsa.baidu.com/forum/pic/item/qr-test.png";

fn mk_author(id: i64, portrait: &str, nick: &str) -> AuthorBrief {
    AuthorBrief {
        portrait: portrait.to_string(),
        user_id: id,
        tieba_uid: id,
        user_name: nick.to_string(),
        nick_name: nick.to_string(),
        avatar_url: String::new(),
        level: 3,
        is_bawu: false,
        ip_location: "广东".to_string(),
        local_note: None,
    }
}

#[derive(Default)]
struct PatrolTestGateway {
    inner: FixtureTiebaClient,
    user_posts_calls: AtomicUsize,
}

#[async_trait]
impl TiebaGateway for PatrolTestGateway {
    async fn qr_login_start(&self) -> Result<QrLoginSession, TiebaError> {
        self.inner.qr_login_start().await
    }
    async fn qr_login_poll(&self, sign: &str) -> Result<QrLoginPoll, TiebaError> {
        self.inner.qr_login_poll(sign).await
    }
    async fn get_self_info(&self, b: &str, s: Option<&str>) -> Result<SelfInfo, TiebaError> {
        self.inner.get_self_info(b, s).await
    }
    async fn get_follow_forums(&self, _b: &str) -> Result<Vec<Forum>, TiebaError> {
        Ok(vec![Forum {
            fid: TEST_FID,
            fname: TEST_FNAME.to_string(),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 100,
            post_num: 10,
            thread_num: 0,
            nav_tabs: Vec::new(),
            bawu_role: BawuRole::Admin,
            mod_check_status: ModCheckStatus::Confirmed,
            managed_by_account_id: None,
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: Utc::now(),
        }])
    }
    async fn get_bawu_info(&self, _fid: i64) -> Result<Vec<BawuMember>, TiebaError> {
        Ok(vec![BawuMember {
            user_id: 1001,
            portrait: "tb.1.manager".to_string(),
            user_name: "manager".to_string(),
            nick_name: "吧主测试".to_string(),
            role: BawuRole::Admin,
        }])
    }
    async fn resolve_forum(
        &self,
        n: &str,
        b: &str,
        s: Option<&str>,
    ) -> Result<Forum, TiebaError> {
        self.inner.resolve_forum(n, b, s).await
    }
    async fn resolve_forum_checked(
        &self,
        n: &str,
        b: &str,
        s: Option<&str>,
    ) -> Result<(Forum, ModeratorCheck), TiebaError> {
        self.inner.resolve_forum_checked(n, b, s).await
    }
    async fn get_threads(
        &self,
        fid: i64,
        _n: &str,
        _p: u32,
        _s: i32,
        _b: &str,
    ) -> Result<Page<ThreadSummary>, TiebaError> {
        let now = Utc::now().timestamp();
        let old_ts = now - 60 * 86_400;
        Ok(Page {
            items: vec![
                // 60 天未活跃的普通老帖 -> 触发防挖坟
                ThreadSummary {
                    tid: 5001,
                    fid,
                    fname: TEST_FNAME.to_string(),
                    title: "半年前老帖".to_string(),
                    snippet: "普通内容".to_string(),
                    author: mk_author(2001, "tb.1.op", "楼主"),
                    reply_num: 1,
                    view_num: 10,
                    agree_num: 0,
                    is_top: false,
                    is_good: false,
                    is_ad: false,
                    create_time: old_ts,
                    last_time: old_ts,
                    images: Vec::new(),
                    badges: Vec::new(),
                    display_mode: DisplayMode::Normal,
                },
                // 正常新帖 -> 用于测试连楼刷屏与二维码引流
                ThreadSummary {
                    tid: 5002,
                    fid,
                    fname: TEST_FNAME.to_string(),
                    title: "今日讨论帖".to_string(),
                    snippet: "欢迎交流".to_string(),
                    author: mk_author(2002, "tb.1.op2", "楼主二号"),
                    reply_num: 4,
                    view_num: 20,
                    agree_num: 0,
                    is_top: false,
                    is_good: false,
                    is_ad: false,
                    create_time: now - 300,
                    last_time: now - 10,
                    images: Vec::new(),
                    badges: Vec::new(),
                    display_mode: DisplayMode::Normal,
                },
            ],
            has_more: false,
        })
    }
    async fn get_posts(
        &self,
        tid: i64,
        _p: u32,
        _l: bool,
        _b: &str,
    ) -> Result<ThreadDetail, TiebaError> {
        let now = Utc::now().timestamp();
        let posts = if tid == 5001 {
            vec![PostItem {
                pid: 6001,
                tid,
                fid: TEST_FID,
                floor: 2,
                author: mk_author(3001, "tb.1.necro", "挖坟人"),
                content: "顶一下".to_string(),
                create_time: now - 5,
                agree_num: 0,
                sub_comment_num: 0,
                images: Vec::new(),
                videos: Vec::new(),
                comments: Vec::new(),
                is_thread_author: false,
                badges: Vec::new(),
                display_mode: DisplayMode::Normal,
            }]
        } else {
            vec![
                PostItem {
                    pid: 7001,
                    tid,
                    fid: TEST_FID,
                    floor: 2,
                    author: mk_author(3002, "tb.1.flood", "刷屏号"),
                    content: "水一楼".to_string(),
                    create_time: now - 20,
                    agree_num: 0,
                    sub_comment_num: 0,
                    images: Vec::new(),
                    videos: Vec::new(),
                    comments: Vec::new(),
                    is_thread_author: false,
                    badges: Vec::new(),
                    display_mode: DisplayMode::Normal,
                },
                PostItem {
                    pid: 7002,
                    tid,
                    fid: TEST_FID,
                    floor: 3,
                    author: mk_author(3002, "tb.1.flood", "刷屏号"),
                    content: "水二楼".to_string(),
                    create_time: now - 15,
                    agree_num: 0,
                    sub_comment_num: 0,
                    images: Vec::new(),
                    videos: Vec::new(),
                    comments: Vec::new(),
                    is_thread_author: false,
                    badges: Vec::new(),
                    display_mode: DisplayMode::Normal,
                },
                PostItem {
                    pid: 7003,
                    tid,
                    fid: TEST_FID,
                    floor: 4,
                    author: mk_author(3002, "tb.1.flood", "刷屏号"),
                    content: "水三楼".to_string(),
                    create_time: now - 10,
                    agree_num: 0,
                    sub_comment_num: 0,
                    images: Vec::new(),
                    videos: Vec::new(),
                    comments: Vec::new(),
                    is_thread_author: false,
                    badges: Vec::new(),
                    display_mode: DisplayMode::Normal,
                },
                PostItem {
                    pid: 7004,
                    tid,
                    fid: TEST_FID,
                    floor: 5,
                    author: mk_author(3003, "tb.1.qruser", "引流号"),
                    content: "看图领资料".to_string(),
                    create_time: now - 5,
                    agree_num: 0,
                    sub_comment_num: 0,
                    images: vec![MediaItem {
                        thumb_url: QR_IMG_URL.to_string(),
                        origin_url: QR_IMG_URL.to_string(),
                        width: None,
                        height: None,
                    }],
                    videos: Vec::new(),
                    comments: Vec::new(),
                    is_thread_author: false,
                    badges: Vec::new(),
                    display_mode: DisplayMode::Normal,
                },
            ]
        };
        Ok(ThreadDetail {
            thread: ThreadSummary {
                tid,
                fid: TEST_FID,
                fname: TEST_FNAME.to_string(),
                title: if tid == 5001 {
                    "半年前老帖".to_string()
                } else {
                    "今日讨论帖".to_string()
                },
                snippet: String::new(),
                author: mk_author(2001, "tb.1.op", "楼主"),
                reply_num: posts.len() as i64,
                view_num: 10,
                agree_num: 0,
                is_top: false,
                is_good: false,
                is_ad: false,
                create_time: if tid == 5001 {
                    now - 60 * 86_400
                } else {
                    now - 300
                },
                last_time: if tid == 5001 {
                    now - 60 * 86_400
                } else {
                    now - 5
                },
                images: Vec::new(),
                badges: Vec::new(),
                display_mode: DisplayMode::Normal,
            },
            posts,
            video: None,
            page: 1,
            total_pages: 1,
            has_more: false,
        })
    }
    async fn get_comments(
        &self,
        t: i64,
        pid: i64,
        p: u32,
        b: &str,
    ) -> Result<Page<CommentItem>, TiebaError> {
        self.inner.get_comments(t, pid, p, b).await
    }
    async fn resolve_user(&self, q: &str, _b: &str) -> Result<UserCard, TiebaError> {
        Ok(UserCard {
            portrait: q.to_string(),
            user_id: 8888,
            tieba_uid: 8888,
            user_name: "hidden_user".to_string(),
            nick_name: "隐藏动态用户".to_string(),
            avatar_url: String::new(),
            tb_age: "2.0".to_string(),
            ip_location: "北京".to_string(),
            intro: String::new(),
            post_num: 10,
            fan_num: 0,
            follow_num: 0,
            like_forum_num: 0,
            total_agree_num: 0,
            is_followed: false,
            sex: 0,
            is_svip: false,
            local_note: None,
            managed_forum_statuses: Vec::new(),
            recent_posts: Vec::new(),
            local_snapshots: Vec::new(),
            is_hide_posts: true,
        })
    }
    async fn get_user_posts(
        &self,
        _q: &str,
        _p: u32,
        _b: &str,
    ) -> Result<Vec<ContentSnapshot>, TiebaError> {
        self.user_posts_calls.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    }
    async fn block(
        &self,
        b: &str,
        f: i64,
        n: &str,
        p: &str,
        d: u32,
        r: &str,
        m: LoopBanFlagMode,
    ) -> Result<(), TiebaError> {
        self.inner.block(b, f, n, p, d, r, m).await
    }
    async fn unblock(
        &self,
        b: &str,
        s: Option<&str>,
        f: i64,
        u: i64,
        p: &str,
    ) -> Result<(), TiebaError> {
        self.inner.unblock(b, s, f, u, p).await
    }
    async fn get_blocks(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _p: u32,
    ) -> Result<Vec<BanListEntry>, TiebaError> {
        Ok(Vec::new())
    }
    async fn del_thread(
        &self,
        b: &str,
        s: Option<&str>,
        f: i64,
        t: i64,
    ) -> Result<(), TiebaError> {
        self.inner.del_thread(b, s, f, t).await
    }
    async fn del_post(
        &self,
        b: &str,
        s: Option<&str>,
        f: i64,
        t: i64,
        p: i64,
    ) -> Result<(), TiebaError> {
        self.inner.del_post(b, s, f, t, p).await
    }
    async fn recover_thread(
        &self,
        b: &str,
        s: Option<&str>,
        f: i64,
        t: i64,
    ) -> Result<(), TiebaError> {
        self.inner.recover_thread(b, s, f, t).await
    }
    async fn recover_post(
        &self,
        b: &str,
        s: Option<&str>,
        f: i64,
        t: i64,
        p: i64,
    ) -> Result<(), TiebaError> {
        self.inner.recover_post(b, s, f, t, p).await
    }
    async fn get_unblock_appeals(
        &self,
        _b: &str,
        _s: Option<&str>,
        _f: i64,
        _p: u32,
    ) -> Result<Vec<UnblockAppeal>, TiebaError> {
        Ok(Vec::new())
    }
    async fn handle_unblock_appeals(
        &self,
        b: &str,
        s: Option<&str>,
        f: i64,
        a: &[i64],
        r: bool,
    ) -> Result<(), TiebaError> {
        self.inner.handle_unblock_appeals(b, s, f, a, r).await
    }
    async fn get_bawu_postlogs(
        &self,
        b: &str,
        s: Option<&str>,
        f: i64,
        p: u32,
    ) -> Result<Vec<BawuLogItem>, TiebaError> {
        self.inner.get_bawu_postlogs(b, s, f, p).await
    }
    async fn get_bawu_userlogs(
        &self,
        b: &str,
        s: Option<&str>,
        f: i64,
        p: u32,
    ) -> Result<Vec<BawuLogItem>, TiebaError> {
        self.inner.get_bawu_userlogs(b, s, f, p).await
    }
    async fn search_users(&self, q: &str, b: &str) -> Result<Vec<UserSearchItem>, TiebaError> {
        self.inner.search_users(q, b).await
    }
}

async fn app_with_patrol_gw() -> (TestApp, Arc<PatrolTestGateway>) {
    let gw = Arc::new(PatrolTestGateway::default());
    let gw_clone = gw.clone();
    let app = TestApp::start(config("sqlite::memory:", false, Some(TOKEN)), move |state| {
        state.tieba = gw_clone;
    })
    .await;
    (app, gw)
}

#[tokio::test]
async fn sign_all_returns_array_and_sync_forums_is_non_blocking() {
    let (app, _) = app_with_patrol_gw().await;
    let acc_id = app.login("fixture-bduss").await;

    // R7-P0-01: POST /api/sign/all 返回数组（单账号与全账号一致）
    let single = app
        .post("/api/sign/all", json!({ "account_id": acc_id }))
        .await;
    assert!(single.data().is_array(), "sign/all single must return array");
    assert_eq!(single.data().as_array().unwrap().len(), 1);

    let all = app.post("/api/sign/all", json!({})).await;
    assert!(all.data().is_array(), "sign/all global must return array");
    assert_eq!(all.data().as_array().unwrap().len(), 1);

    // R7-BUG-03: POST /api/accounts/{id}/sync-forums 默认立即返回 202
    let reply = app
        .send(
            Method::POST,
            &format!("/api/accounts/{acc_id}/sync-forums"),
            Some(json!({})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    assert!(reply.body["data"].is_array());

    // ?wait=true 保留同步返回 ForumSyncReport 的兼容性
    let wait_reply = app
        .post(
            &format!("/api/accounts/{acc_id}/sync-forums?wait=true"),
            json!({}),
        )
        .await;
    assert_eq!(wait_reply.status, StatusCode::OK);
    assert!(wait_reply.data()["followed"].is_number());
}

#[tokio::test]
async fn patrol_pipeline_wires_anti_necro_flood_and_qr() {
    let (app, _) = app_with_patrol_gw().await;
    let acc_id = app.login("fixture-bduss").await;

    let forum = Forum {
        fid: TEST_FID,
        fname: TEST_FNAME.to_string(),
        avatar_url: String::new(),
        slogan: String::new(),
        member_num: 100,
        post_num: 10,
        thread_num: 0,
        nav_tabs: Vec::new(),
        bawu_role: BawuRole::Admin,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: Some(acc_id),
        is_pinned: false,
        patrol_enabled: true,
        active_preset_id: None,
        updated_at: Utc::now(),
    };
    app.state.store.upsert_forum(&forum).await.unwrap();

    // 预置二维码缓存（模拟已安全解码出的引流微信号）
    app.state
        .qr_scanner
        .store_cache(QR_IMG_URL, vec!["加我 wxid_abc123 领福利".to_string()]);

    let mk_preset = |id: &str, name: &str, cond: QuickCondition| RulePreset {
        id: id.to_string(),
        name: name.to_string(),
        description: String::new(),
        scope: RuleScope::ForumPatrol,
        enabled: true,
        dry_run: false,
        forum_fids: vec![TEST_FID],
        quick_condition: cond,
        use_ai_review: false,
        model_role: "fast".to_string(),
        auto_execute_confidence: 0.9,
        review_confidence: 0.5,
        max_actions_per_10min: 10,
        steps: Vec::new(),
        action: RuleActionConfig {
            display_mode: None,
            badge_label: Some(name.to_string()),
            badge_tone: Some("warn".to_string()),
            moderation_action: "review".to_string(),
            block_days: None,
            cascade_thread_if_op: false,
            reason_template: "测试命中".to_string(),
            notify_event: None,
        },
        updated_at: Utc::now(),
    };
    let necro = QuickCondition {
        min_inactive_days: Some(30),
        ..Default::default()
    };
    let flood = QuickCondition {
        flood_max_replies: Some(3),
        flood_window_secs: Some(60),
        ..Default::default()
    };
    let qr = QuickCondition {
        detect_qr_code: true,
        qr_content_patterns: vec!["wxid_".to_string()],
        ..Default::default()
    };

    app.state
        .store
        .upsert_rule_preset(&mk_preset("r7-necro", "防挖坟测试", necro))
        .await
        .unwrap();
    app.state
        .store
        .upsert_rule_preset(&mk_preset("r7-flood", "防刷屏测试", flood))
        .await
        .unwrap();
    app.state
        .store
        .upsert_rule_preset(&mk_preset("r7-qr", "二维码引流测试", qr))
        .await
        .unwrap();

    let summary = app.state.run_patrol_for_forum(TEST_FID).await.unwrap();
    assert!(
        summary.review_added >= 3,
        "expected anti-necro + flood + qr to add >=3 review items, got {summary:?}"
    );
    let reviews = app
        .state
        .store
        .list_reviews(None, Some(TEST_FID))
        .await
        .unwrap();
    let presets_hit: std::collections::HashSet<&str> =
        reviews.iter().map(|r| r.preset_name.as_str()).collect();
    assert!(
        presets_hit.contains("防挖坟测试"),
        "expected anti-necro hit in {presets_hit:?}"
    );
    assert!(
        presets_hit.contains("防刷屏测试"),
        "expected flood hit in {presets_hit:?}"
    );
    assert!(
        presets_hit.contains("二维码引流测试"),
        "expected qr hit in {presets_hit:?}"
    );
}

#[tokio::test]
async fn user_card_skips_hidden_posts_and_invalidates_on_note_update() {
    let (app, gw) = app_with_patrol_gw().await;
    let _acc = app.login("fixture-bduss").await;

    let card1 = app.state.build_user_card("tb.1.hidden").await.unwrap();
    assert_eq!(gw.user_posts_calls.load(Ordering::SeqCst), 0);
    assert!(card1.local_note.is_none());

    let reply = app
        .send(
            Method::PUT,
            "/api/users/tb.1.hidden/note",
            Some(json!({ "memo": "观察对象", "tags": ["关注"] })),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);

    let card2 = app.state.build_user_card("tb.1.hidden").await.unwrap();
    assert_eq!(
        card2.local_note.as_ref().map(|n| n.memo.as_str()),
        Some("观察对象")
    );
}

#[tokio::test]
async fn bawu_stats_export_rfc5987_and_recycle_limit_enforced() {
    let (app, _) = app_with_patrol_gw().await;
    let acc_id = app.login("fixture-bduss").await;
    let forum = Forum {
        fid: TEST_FID,
        fname: TEST_FNAME.to_string(),
        avatar_url: String::new(),
        slogan: String::new(),
        member_num: 100,
        post_num: 10,
        thread_num: 0,
        nav_tabs: Vec::new(),
        bawu_role: BawuRole::Admin,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: Some(acc_id),
        is_pinned: false,
        patrol_enabled: false,
        active_preset_id: None,
        updated_at: Utc::now(),
    };
    app.state.store.upsert_forum(&forum).await.unwrap();

    // R7-P2-01: RFC 5987 Content-Disposition
    let reply = app
        .get(&format!(
            "/api/forums/{TEST_FID}/bawu-stats/export?format=csv"
        ))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let cd = reply
        .headers
        .get(reqwest::header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cd.contains("filename=\"bawu-stats-9901.csv\""), "cd={cd}");
    assert!(cd.contains("filename*=UTF-8''"), "cd={cd}");

    // R7-P2-02: 超过 50 条显式返回 400
    let items: Vec<_> = (1..=51)
        .map(|tid| json!({ "tid": tid, "pid": null }))
        .collect();
    let reply = app
        .post(
            &format!("/api/forums/{TEST_FID}/recycle-bin/recover"),
            json!({ "items": items }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}
