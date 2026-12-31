use super::*;

async fn temp_db() -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tp-r9-db-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("test.sqlite");
    let url = format!("sqlite://{}", db_path.display());
    let db = Store::connect(&url, "0123456789abcdef0123456789abcdef")
        .await
        .unwrap();
    (db, dir)
}

#[tokio::test]
async fn upsert_forum_preserves_nonzero_counts_and_nav_tabs() {
    let (db, dir) = temp_db().await;
    let now = Utc::now();
    let rich = Forum {
        fid: 4201,
        fname: "测试吧".into(),
        avatar_url: "https://example.com/a.png".into(),
        slogan: "s".into(),
        member_num: 32_213,
        post_num: 345_717,
        thread_num: 12_345,
        nav_tabs: vec![ForumNavTab {
            tab_id: 1,
            tab_name: "精华".into(),
            tab_type: 1,
            is_general_tab: false,
        }],
        bawu_role: BawuRole::Manager,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: None,
        is_pinned: true,
        patrol_enabled: false,
        active_preset_id: None,
        updated_at: now,
    };
    db.upsert_forum(&rich).await.unwrap();

    let degraded = Forum {
        member_num: 0,
        post_num: 0,
        thread_num: 0,
        nav_tabs: Vec::new(),
        slogan: "updated".into(),
        ..rich.clone()
    };
    db.upsert_forum(&degraded).await.unwrap();

    let loaded = db.get_forum(4201).await.unwrap().unwrap();
    assert_eq!(loaded.member_num, 32_213);
    assert_eq!(loaded.post_num, 345_717);
    assert_eq!(loaded.thread_num, 12_345);
    assert_eq!(loaded.nav_tabs.len(), 1);
    assert_eq!(loaded.slogan, "updated");

    db.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn forum_analysis_profile_and_cache_crud() {
    let (db, dir) = temp_db().await;
    let mut profile = ForumAnalysisProfile::empty(5001, "样本吧");
    profile.forum_summary = "中立测试画像".into();
    profile.enabled = true;
    let hash = profile.compute_hash();

    db.upsert_forum_analysis_profile(&profile).await.unwrap();
    assert_eq!(db.list_forum_analysis_profiles().await.unwrap().len(), 1);
    let got = db.get_forum_analysis_profile(5001).await.unwrap().unwrap();
    assert_eq!(got.fname, "样本吧");
    assert_eq!(got.compute_hash(), hash);

    let now = Utc::now();
    let active = HistoryAnalysisResult {
        portrait: "tb.1.u1".into(),
        fid: 5001,
        fname: "样本吧".into(),
        profile_hash: hash.clone(),
        layer: HistoryAnalysisLayer::Statistical,
        overall_hint: AnalysisHintLevel::Low,
        summary: "ok".into(),
        dimension_scores: Vec::new(),
        evidences: Vec::new(),
        exempted_notes: Vec::new(),
        matched_slang_notes: Vec::new(),
        sampled_posts: 10,
        cached: false,
        analyzed_at: now,
        expires_at: now + chrono::Duration::hours(6),
    };
    db.upsert_history_analysis_cache(&active).await.unwrap();

    let hit = db
        .get_history_analysis_cache("tb.1.u1", 5001, &hash)
        .await
        .unwrap()
        .unwrap();
    assert!(hit.cached);
    assert!(
        db.get_history_analysis_cache("tb.1.u1", 5001, "different_hash")
            .await
            .unwrap()
            .is_none()
    );

    let mut expired = active.clone();
    expired.portrait = "tb.1.old".into();
    expired.expires_at = now - chrono::Duration::minutes(5);
    db.upsert_history_analysis_cache(&expired).await.unwrap();
    assert!(
        db.get_history_analysis_cache("tb.1.old", 5001, &hash)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(db.purge_expired_history_analysis_cache().await.unwrap(), 1);

    assert!(db.delete_forum_analysis_profile(5001).await.unwrap());
    assert!(!db.delete_forum_analysis_profile(5001).await.unwrap());

    db.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn review_queue_atomic_claim_and_release_and_account_id() {
    let (db, dir) = temp_db().await;
    let now = Utc::now();
    let item = ReviewQueueItem {
        id: "rev-atomic-1".into(),
        fid: 1001,
        fname: "测试吧".into(),
        tid: 111,
        pid: None,
        cid: Some(222),
        floor: None,
        portrait: "tb.1.u".into(),
        author_name: "u".into(),
        author_level: 1,
        thread_title: "t".into(),
        content: "c".into(),
        preset_name: "默认".into(),
        matched_lore_titles: Vec::new(),
        category: "spam".into(),
        confidence: 0.7,
        reason: "r".into(),
        suggested_action: "delete".into(),
        suggested_block_days: None,
        status: ReviewItemStatus::Pending,
        account_id: Some("acc-owner".into()),
        created_at: now,
    };
    db.upsert_review(&item).await.unwrap();

    let (c1, c2) = tokio::join!(
        db.claim_review_for_decision("rev-atomic-1"),
        db.claim_review_for_decision("rev-atomic-1")
    );
    let won = usize::from(c1.unwrap().is_some()) + usize::from(c2.unwrap().is_some());
    assert_eq!(won, 1, "concurrent claims must allow exactly one winner");

    db.release_review_claim("rev-atomic-1").await.unwrap();
    let reclaimed = db
        .claim_review_for_decision("rev-atomic-1")
        .await
        .unwrap()
        .expect("released claim should be reclaimable");
    assert_eq!(reclaimed.account_id.as_deref(), Some("acc-owner"));

    db.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn delete_account_cascades_tasks_and_clears_forum_binding() {
    let (db, dir) = temp_db().await;
    let now = Utc::now();
    let now_s = now.to_rfc3339();
    let acc = Account {
        id: "acc-del".into(),
        label: "del".into(),
        role: AccountRole::Reader,
        portrait: "tb.1.del".into(),
        user_id: 1,
        tieba_uid: 1,
        user_name: "del".into(),
        nick_name: "del".into(),
        avatar_url: String::new(),
        is_svip: false,
        max_block_days: 1,
        has_stoken: true,
        health: AccountHealth::Active,
        is_default: false,
        created_at: now,
        updated_at: now,
    };
    db.upsert_account(&acc, "bduss", Some("stoken"))
        .await
        .unwrap();
    db.upsert_forum(&Forum {
        fid: 9001,
        fname: "绑定吧".into(),
        avatar_url: String::new(),
        slogan: String::new(),
        member_num: 1,
        post_num: 1,
        thread_num: 1,
        nav_tabs: Vec::new(),
        bawu_role: BawuRole::Manager,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: Some("acc-del".into()),
        is_pinned: false,
        patrol_enabled: false,
        active_preset_id: None,
        updated_at: now,
    })
    .await
    .unwrap();
    if let DbBackend::Sqlite(pool) = &db.backend {
        sqlx::query(
            "INSERT INTO sign_configs (account_id, payload_json, updated_at) VALUES (?1, '{}', ?2)",
        )
        .bind("acc-del")
        .bind(&now_s)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO loop_ban_tasks (id, account_id, fid, fname, portrait, user_id, user_name, nick_name, day, interval_hours, reason, status, next_run_at, created_at, updated_at) VALUES ('lb-del', 'acc-del', 9001, '绑定吧', 'tb.1.x', 2, 'x', 'x', 1, 24, 'r', 'active', ?1, ?1, ?1)",
        )
        .bind(&now_s)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO batch_ban_jobs (id, account_id, fid, fname, day, reason, total, succeeded, failed, status, items_json, created_at, updated_at) VALUES ('bj-del', 'acc-del', 9001, '绑定吧', 1, 'r', 0, 0, 0, 'completed', '[]', ?1, ?1)",
        )
        .bind(&now_s)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO thread_bump_tasks (id, account_id, fid, fname, tid, thread_title, interval_hours, messages_json, status, created_at, updated_at) VALUES ('tb-del', 'acc-del', 9001, '绑定吧', 123, 't', 1, '[\"hi\"]', 'active', ?1, ?1)",
        )
        .bind(&now_s)
        .execute(pool)
        .await
        .unwrap();
    } else {
        panic!("expected sqlite backend");
    }

    assert!(db.delete_account("acc-del").await.unwrap());
    if let DbBackend::Sqlite(pool) = &db.backend {
        for table in [
            "sign_configs",
            "loop_ban_tasks",
            "batch_ban_jobs",
            "thread_bump_tasks",
        ] {
            let (cnt,): (i64,) = sqlx::query_as(&format!(
                "SELECT COUNT(*) FROM {table} WHERE account_id = 'acc-del'"
            ))
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(cnt, 0, "{table} should be cleared on delete_account");
        }
    }
    assert!(
        db.get_forum(9001)
            .await
            .unwrap()
            .unwrap()
            .managed_by_account_id
            .is_none()
    );

    db.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn redact_channel_config_recursively_strips_nested_secrets() {
    let raw = serde_json::json!({
        "label": "ops-hook",
        "nested": {
            "webhook_url": "https://example.com/hook",
            "corpsecret": "shh",
            "keep": 42
        },
        "items": [
            { "bot_token": "tok-1", "name": "alpha" }
        ]
    });
    let redacted = redact_channel_config(&raw);
    assert_eq!(redacted["label"], "ops-hook");
    assert!(redacted["nested"].get("webhook_url").is_none());
    assert_eq!(redacted["nested"]["has_webhook_url"], true);
    assert!(redacted["nested"].get("corpsecret").is_none());
    assert_eq!(redacted["nested"]["has_corpsecret"], true);
    assert_eq!(redacted["nested"]["keep"], 42);
    assert!(redacted["items"][0].get("bot_token").is_none());
    assert_eq!(redacted["items"][0]["has_bot_token"], true);
    assert_eq!(redacted["items"][0]["name"], "alpha");
}

#[tokio::test]
async fn list_forums_prioritizes_confirmed_bawu_then_pinned() {
    let dir = std::env::temp_dir().join(format!("tp-sort-{}", uuid::Uuid::new_v4()));
    let url = format!("sqlite://{}?mode=rwc", dir.join("test.db").display());
    let db = Store::connect(&url, "0123456789abcdef0123456789abcdef")
        .await
        .unwrap();
    let now = Utc::now();
    let mk = |fid: i64, pinned: bool, role: BawuRole, status: ModCheckStatus| Forum {
        fid,
        fname: format!("f{fid}"),
        avatar_url: String::new(),
        slogan: String::new(),
        member_num: 0,
        post_num: 0,
        thread_num: 0,
        nav_tabs: vec![],
        bawu_role: role,
        mod_check_status: status,
        is_pinned: pinned,
        patrol_enabled: false,
        active_preset_id: None,
        managed_by_account_id: None,
        updated_at: now,
    };
    db.upsert_forum(&mk(10, true, BawuRole::None, ModCheckStatus::Unknown))
        .await
        .unwrap();
    db.upsert_forum(&mk(20, false, BawuRole::None, ModCheckStatus::Unknown))
        .await
        .unwrap();
    db.upsert_forum(&mk(30, false, BawuRole::Manager, ModCheckStatus::Confirmed))
        .await
        .unwrap();
    db.upsert_forum(&mk(40, true, BawuRole::Manager, ModCheckStatus::Confirmed))
        .await
        .unwrap();

    let sorted: Vec<i64> = db.list_forums().await.unwrap().into_iter().map(|f| f.fid).collect();
    assert_eq!(sorted, vec![40, 30, 10, 20]);
    db.close().await;
    let _ = std::fs::remove_dir_all(dir);
}
