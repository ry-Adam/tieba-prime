use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
};
use chrono::Utc;
use tieba_prime_domain::*;

use crate::ops::BatchPlanPayload;
use super::stats::{BawuStatsCacheKey, bawu_stats_cache_get, bawu_stats_cache_put};
use super::*;
use std::sync::atomic::Ordering;

#[test]
fn bawu_stats_cache_uses_account_id_and_invalidates_only_target_account() {
    let stats = BawuStatsResponse {
        fid: 1001,
        fname: "测试吧".into(),
        sample_pages: 1,
        total_post_logs: 0,
        total_user_logs: 0,
        operators: Vec::new(),
        generated_at: Utc::now(),
    };
    let key_a: BawuStatsCacheKey = ("acc-alpha".into(), 1001, 1);
    let key_b: BawuStatsCacheKey = ("acc-beta".into(), 1001, 1);
    bawu_stats_cache_put(key_a.clone(), stats.clone());
    bawu_stats_cache_put(key_b.clone(), stats);
    invalidate_bawu_stats_account("acc-alpha");
    assert!(bawu_stats_cache_get(&key_a).is_none());
    assert!(bawu_stats_cache_get(&key_b).is_some());
    invalidate_bawu_stats_account("acc-beta");
}

#[tokio::test]
async fn self_posts_comment_cid_only_never_triggers_del_thread() {
    let gw = Arc::new(crate::state::W1cMockGateway::default());
    gw.user_posts.lock().unwrap().push(ContentSnapshot {
        id: "snap-cid-1".into(),
        fid: 1001,
        fname: "测试吧".into(),
        tid: 777,
        pid: None,
        cid: Some(888999),
        floor: None,
        portrait: "tb.1.me".into(),
        author_name: "me".into(),
        title: "别人发的主题帖".into(),
        content: "我的楼中楼评论".into(),
        images: Vec::new(),
        source: "remote".into(),
        created_at: Utc::now(),
    });
    let (state, acc_id) = crate::state::test_make_state(gw.clone()).await;

    let Json(scan) = scan_self_posts(
        State(state.clone()),
        Path(acc_id.clone()),
        Json(SelfPostsScanRequest {
            fid: None,
            include_threads: true,
            include_posts: true,
            max_pages: Some(1),
        }),
    )
    .await
    .unwrap();
    let scan = scan.data;
    assert_eq!(scan.threads_count, 0, "cid-only comment must NOT count as thread");
    assert_eq!(scan.posts_count, 1, "cid-only comment MUST count as post/comment");
    assert!(!scan.sample_items[0].is_thread);
    assert_eq!(scan.sample_items[0].cid, Some(888999));

    let Json(progress) = delete_self_posts(
        State(state),
        Path(acc_id),
        Json(SelfPostsDeleteRequest {
            plan_id: scan.plan_id,
        }),
    )
    .await
    .unwrap();
    assert_eq!(progress.data.succeeded, 1);
    assert!(
        !gw.del_thread_called.load(Ordering::SeqCst),
        "del_thread must NEVER be called for cid-only comment"
    );
    assert_eq!(*gw.del_post_pids.lock().unwrap(), vec![888999]);
}

#[tokio::test]
async fn unfollow_empty_preview_scans_and_execute_respects_selected_fids() {
    let now = Utc::now();
    let gw = Arc::new(crate::state::W1cMockGateway::default());
    *gw.follow_forums.lock().unwrap() = [101_i64, 102, 103]
        .into_iter()
        .map(|fid| Forum {
            fid,
            fname: format!("贴吧{fid}"),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 1,
            post_num: 1,
            thread_num: 1,
            nav_tabs: Vec::new(),
            bawu_role: BawuRole::None,
            mod_check_status: ModCheckStatus::Confirmed,
            managed_by_account_id: None,
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: now,
        })
        .collect();
    let (state, acc_id) = crate::state::test_make_state(gw.clone()).await;

    let Json(preview) = preview_unfollow(
        State(state.clone()),
        Path(acc_id.clone()),
        Json(UnfollowPreviewRequest {
            fids: Vec::new(),
            exclude_managed: true,
        }),
    )
    .await
    .unwrap();
    let preview = preview.data;
    assert_eq!(preview.eligible_count, 3, "empty fids should auto-scan followed forums");

    let Json(progress) = execute_unfollow(
        State(state.clone()),
        Path(acc_id.clone()),
        Json(UnfollowExecuteRequest {
            plan_id: preview.plan_id,
            selected_fids: Some(vec![102]),
        }),
    )
    .await
    .unwrap();
    assert_eq!(progress.data.total, 1);
    assert_eq!(progress.data.succeeded, 1);
    assert_eq!(*gw.unfollowed.lock().unwrap(), vec![102]);

    let Json(preview2) = preview_unfollow(
        State(state.clone()),
        Path(acc_id.clone()),
        Json(UnfollowPreviewRequest {
            fids: Vec::new(),
            exclude_managed: true,
        }),
    )
    .await
    .unwrap();
    let Json(progress2) = execute_unfollow(
        State(state),
        Path(acc_id),
        Json(UnfollowExecuteRequest {
            plan_id: preview2.data.plan_id,
            selected_fids: Some(Vec::new()),
        }),
    )
    .await
    .unwrap();
    assert_eq!(progress2.data.total, 0);
    assert_eq!(*gw.unfollowed.lock().unwrap(), vec![102]);
}

#[test]
fn bawu_log_action_classification_handles_all_chinese_undo_variants() {
    let mut s = BawuOperatorStat {
        operator: "op".to_string(),
        post_deletes: 0,
        user_bans: 0,
        recovers: 0,
        goods_and_tops: 0,
        other_actions: 0,
        total_actions: 0,
    };
    for act in [
        "解除封禁",
        "解封",
        "恢复删除",
        "恢复删帖",
        "取消加精",
        "取消置顶",
        "删除帖子",
        "封禁用户",
        "加精",
        "置顶",
        "查看日志",
    ] {
        classify_bawu_log_action(act, &mut s);
    }
    assert_eq!(s.recovers, 4); // 解除封禁, 解封, 恢复删除, 恢复删帖
    assert_eq!(s.post_deletes, 1); // 删除帖子
    assert_eq!(s.user_bans, 1); // 封禁用户
    assert_eq!(s.goods_and_tops, 2); // 加精, 置顶
    assert_eq!(s.other_actions, 3); // 取消加精, 取消置顶, 查看日志
}

fn make_batch_target(tid: i64, pid: Option<i64>, cid: Option<i64>, is_thread: bool) -> BatchPlanTarget {
    BatchPlanTarget {
        tid,
        pid,
        cid,
        fid: 1001,
        fname: "测试吧".into(),
        title: format!("t-{tid}"),
        snippet: String::new(),
        author_name: "me".into(),
        author_portrait: "tb.1.me".into(),
        is_thread,
        exempt_reason: None,
    }
}

#[test]
fn resolve_delete_target_pid_prefers_cid_over_parent_pid() {
    let sub_comment = make_batch_target(500, Some(100), Some(200), false);
    assert_eq!(resolve_delete_target_pid(&sub_comment), Some(200));

    let regular_post = make_batch_target(500, Some(100), None, false);
    assert_eq!(resolve_delete_target_pid(&regular_post), Some(100));

    let cid_only = make_batch_target(500, None, Some(200), false);
    assert_eq!(resolve_delete_target_pid(&cid_only), Some(200));
}

#[test]
fn sort_delete_targets_orders_comment_then_post_then_thread() {
    let mut items = vec![
        make_batch_target(10, None, None, true),
        make_batch_target(20, Some(100), None, false),
        make_batch_target(30, Some(100), Some(200), false),
        make_batch_target(40, None, None, true),
        make_batch_target(50, None, Some(300), false),
    ];
    sort_delete_targets(&mut items);
    let tids: Vec<i64> = items.iter().map(|i| i.tid).collect();
    assert_eq!(tids, vec![30, 50, 20, 10, 40]);
}

#[tokio::test]
async fn delete_self_posts_targets_cid_and_deletes_comment_post_thread_order() {
    let gw = Arc::new(crate::state::W1cMockGateway::default());
    let (state, acc_id) = crate::state::test_make_state(gw.clone()).await;

    let (plan_id, _) = state.batch_plans.insert(BatchPlanPayload::SelfClean {
        account_id: acc_id.clone(),
        portrait: "tb.1.me".into(),
        items: vec![
            make_batch_target(10, None, None, true),
            make_batch_target(20, Some(101), None, false),
            make_batch_target(30, Some(100), Some(200), false),
        ],
    });

    let Json(progress) = delete_self_posts(
        State(state),
        Path(acc_id),
        Json(SelfPostsDeleteRequest { plan_id }),
    )
    .await
    .unwrap();
    assert_eq!(progress.data.succeeded, 3);
    assert_eq!(
        *gw.del_order.lock().unwrap(),
        vec!["post:200", "post:101", "thread:10"]
    );
    assert_eq!(*gw.del_post_pids.lock().unwrap(), vec![200, 101]);
}

#[tokio::test]
async fn purge_user_targets_cid_and_deletes_comment_post_thread_order() {
    let gw = Arc::new(crate::state::W1cMockGateway::default());
    let (state, acc_id) = crate::state::test_make_state(gw.clone()).await;
    let now = Utc::now();
    state
        .store
        .upsert_forum(&Forum {
            fid: 1001,
            fname: "测试吧".into(),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 10,
            post_num: 100,
            thread_num: 20,
            nav_tabs: Vec::new(),
            bawu_role: BawuRole::Manager,
            mod_check_status: ModCheckStatus::default(),
            managed_by_account_id: Some(acc_id),
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: now,
        })
        .await
        .unwrap();

    let (plan_id, _) = state.batch_plans.insert(BatchPlanPayload::PurgeUser {
        fid: 1001,
        fname: "测试吧".into(),
        account_id: "acc-test".into(),
        target_portrait: "tb.1.target".into(),
        target_user_id: 999,
        items: vec![
            make_batch_target(11, None, None, true),
            make_batch_target(22, Some(101), None, false),
            make_batch_target(33, Some(100), Some(200), false),
        ],
    });

    let Json(progress) = execute_purge_user(
        State(state),
        Path(1001),
        Json(PurgeUserExecuteRequest { plan_id }),
    )
    .await
    .unwrap();
    assert_eq!(progress.data.succeeded, 3);
    assert_eq!(
        *gw.del_order.lock().unwrap(),
        vec!["post:200", "post:101", "thread:11"]
    );
    assert_eq!(*gw.del_post_pids.lock().unwrap(), vec![200, 101]);
}
