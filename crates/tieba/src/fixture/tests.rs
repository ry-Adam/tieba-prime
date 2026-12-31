use super::*;
fn client() -> FixtureTiebaClient {
    FixtureTiebaClient::with_guard(TestWriteGuard::default())
}
const ALT: &str = "tb.1.test_alt";
const AUTO: LoopBanFlagMode = LoopBanFlagMode::Auto;

#[tokio::test]
async fn gateway_reads_and_filters_ads() -> Result<()> {
    let c: Arc<dyn TiebaGateway> = Arc::new(client());
    assert_eq!(c.get_self_info("", None).await?.max_block_days, 90);
    let forums = c.get_follow_forums("").await?;
    assert_eq!(forums.len(), 3);
    assert_eq!(forums[2].bawu_role, BawuRole::None);
    assert_eq!(
        c.resolve_forum("城市漫游吧", "", None).await?.bawu_role,
        BawuRole::Admin
    );
    assert_eq!(
        c.resolve_forum("胶片日记", "", None).await?.bawu_role,
        BawuRole::Manager
    );
    assert_eq!(c.get_bawu_info(1002).await?.len(), 3);
    let feed = c.get_threads(1001, "城市漫游", 1, 0, "").await?;
    assert_eq!(feed.items.len(), 3);
    assert!(feed.items.iter().all(|t| !t.is_ad && t.tid != 3004));
    assert_eq!(
        feed.items
            .iter()
            .find(|t| t.tid == 3001)
            .unwrap()
            .images
            .len(),
        3
    );
    assert!(
        feed.items
            .iter()
            .any(|t| t.snippet.contains("https://example.org/join?a=1&b=2"))
    );
    assert!(
        c.get_threads(1001, "城市漫游", 2, 0, "")
            .await?
            .items
            .is_empty()
    );
    let d = c.get_posts(3001, 1, false, "").await?;
    assert_eq!(d.posts[1].comments.len(), 3);
    assert_eq!(d.posts[1].sub_comment_num, 4);
    let comments = c.get_comments(3001, 30012, 1, "").await?;
    assert_eq!(comments.items.len(), 4);
    assert_eq!(
        comments.items[1].reply_to_portrait.as_deref(),
        Some("tb.1.luna")
    );
    assert_eq!(c.get_posts(3001, 1, true, "").await?.posts.len(), 2);
    for query in [
        ALT,
        "test_alt",
        "小纸船",
        "2002",
        "1234567890",
        "@XXX@给你分享了贴吧号#1234567890#整段复制",
        "/p/3001?pid=30012",
        "/home/main?un=test_alt",
    ] {
        let u = c.resolve_user(query, "").await?;
        assert_eq!(u.user_id, 2002);
        assert_eq!(u.managed_forum_statuses.len(), 2);
        assert_eq!(
            u.recent_posts
                .iter()
                .map(|p| p.fid)
                .collect::<HashSet<_>>()
                .len(),
            3
        );
    }
    assert!(c.resolve_user("/p/3001?pid=30021", "").await.is_err());
    Ok(())
}
#[tokio::test]
async fn searches_all_recorded_users_by_identity_and_partial_names() -> Result<()> {
    let c = client();
    let users = c.state.read().await.users.clone();
    assert_eq!(users.len(), 7);
    for u in &users {
        for q in [
            &u.user_name,
            &u.nick_name,
            &u.portrait,
            &u.tieba_uid.to_string(),
        ] {
            let items = c.search_users(q, "").await?;
            assert_eq!(items[0].portrait, u.portrait);
            assert_eq!(items[0].match_kind, "exact");
            assert_eq!(
                items
                    .iter()
                    .filter(|item| item.portrait == u.portrait)
                    .count(),
                1
            );
        }
    }
    let fuzzy = c.search_users(" 光 ", "").await?;
    assert_eq!(fuzzy.len(), 2);
    assert!(
        fuzzy
            .iter()
            .all(|u| u.match_kind == "fuzzy" && u.nick_name.contains('光'))
    );
    assert_eq!(
        c.search_users("贴吧号#1234567890#", "").await?[0].portrait,
        ALT
    );
    assert!(c.search_users(" ", "").await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn hidden_profile_and_public_forum_activity_are_independent() -> Result<()> {
    let c = client();
    let user = c.resolve_user("月光晒台", "").await?;
    assert!(user.is_hide_posts && user.recent_posts.is_empty());
    assert!(c.get_user_posts(&user.portrait, 1, "").await?.is_empty());
    assert!(
        c.get_user_follow_forums(&user.portrait, user.user_id, "")
            .await?
            .is_empty()
    );
    let public = c.get_user_follow_forums(ALT, 2002, "").await?;
    assert_eq!(public.len(), 2);
    assert!(
        public
            .iter()
            .all(|fp| fp.sources == [FootprintSource::PublicFollow])
    );
    let level = c
        .probe_user_forum_level(1001, "城市漫游", &user.portrait, "")
        .await?
        .unwrap();
    assert_eq!(level.sources, [FootprintSource::ProbedLevel]);
    assert_eq!(
        (level.level, level.sign_days, level.is_follow),
        (12, Some(238), Some(true))
    );
    assert!(
        c.probe_user_forum_level(1001, "城市漫游", "tb.1.fisher", "")
            .await?
            .is_none()
    );
    let search = || c.search_user_posts_in_forum(1001, "城市漫游", &user.user_name, "");
    let posts = search().await?;
    assert_eq!(posts.len(), 3);
    assert_eq!(
        c.search_user_posts_in_forum(1001, "城市漫游", &user.nick_name, "")
            .await?
            .len(),
        posts.len()
    );
    assert!(posts.iter().all(|p| p.fid == 1001
        && p.portrait == user.portrait
        && p.source == "search_fallback"));
    assert!(posts.iter().any(|p| p.cid == Some(50001)));
    assert!(
        c.search_user_posts_in_forum(1001, "胶片日记", &user.user_name, "")
            .await?
            .is_empty()
    );
    c.del_thread("", None, 1001, 3001).await?;
    assert!(search().await?.is_empty());
    c.recover_thread("", None, 1001, 3001).await?;
    assert_eq!(search().await?.len(), posts.len());
    Ok(())
}

#[tokio::test]
async fn writable_replay_is_scoped_and_reversible() -> Result<()> {
    let c = client();
    let other = c.clone();
    let before = c.get_blocks("", None, 1001, 1).await?.len();
    for day in [1, 90] {
        c.block("", 1001, "城市漫游", ALT, day, "测试", AUTO)
            .await?;
        let list = other.get_blocks("", None, 1001, 1).await?;
        assert_eq!(list.len(), before + 1);
        assert_eq!(list[0].day, day);
    }
    let status = c.resolve_user(ALT, "").await?.managed_forum_statuses;
    assert_eq!(status[0].block_days_left, Some(90));
    assert!(!status[1].is_blocked);
    assert!(c.unblock("", None, 1001, 2004, ALT).await.is_err());
    c.unblock("", None, 1001, 2002, ALT).await?;
    assert_eq!(c.get_blocks("", None, 1001, 1).await?.len(), before);
    assert_eq!(
        c.get_bawu_userlogs("", None, 1001, 1).await?[0].action,
        "解封"
    );
    assert!(
        c.block("", 1003, "周末骑行", ALT, 1, "", AUTO)
            .await
            .is_err()
    );
    assert!(c.del_thread("", None, 1002, 3001).await.is_err());
    c.del_post("", None, 1001, 3001, 30012).await?;
    assert!(c.get_comments(3001, 30012, 1, "").await.is_err());
    assert_eq!(c.get_posts(3001, 1, false, "").await?.thread.reply_num, 3);
    assert!(
        !c.get_user_posts(ALT, 1, "")
            .await?
            .iter()
            .any(|p| p.pid == Some(30012))
    );
    c.del_thread("", None, 1001, 3001).await?;
    assert!(c.get_posts(3001, 1, false, "").await.is_err());
    assert_eq!(
        c.get_threads(1001, "城市漫游", 1, 0, "").await?.items.len(),
        2
    );
    c.recover_thread("", None, 1001, 3001).await?;
    assert!(c.get_comments(3001, 30012, 1, "").await.is_err());
    c.recover_post("", None, 1001, 3001, 30012).await?;
    assert_eq!(c.get_comments(3001, 30012, 1, "").await?.items.len(), 4);
    assert_eq!(c.get_bawu_postlogs("", None, 1001, 1).await?.len(), 5);
    Ok(())
}
#[tokio::test]
async fn appeal_batch_and_qr_state() -> Result<()> {
    let c = client();
    let qr = c.qr_login_start().await?;
    assert_eq!(qr.status, QrLoginStatus::Pending);
    assert_eq!(qr.message.as_deref(), Some("请使用百度或百度贴吧 App 扫一扫"));
    assert!(qr.qr_url.starts_with("data:image/svg+xml;utf8,"));
    assert!(!qr.qr_url.contains("模拟扫码登录"));
    assert!(qr.qr_url.contains("shape-rendering=%22crispEdges%22"));

    let scanned = c.qr_login_poll(&qr.sign).await?;
    assert_eq!(scanned.session.status, QrLoginStatus::Scanned);
    assert_eq!(
        scanned.session.message.as_deref(),
        Some("扫描成功，请在手机上点击确认登录")
    );
    assert!(scanned.credentials.is_none());

    let confirmed = c.qr_login_poll(&qr.sign).await?;
    assert_eq!(confirmed.session.status, QrLoginStatus::Confirmed);
    assert_eq!(
        confirmed.session.message.as_deref(),
        Some("登录成功，已同步贴吧通行证")
    );
    let creds = confirmed.credentials.expect("confirmed must include credentials");
    assert!(!creds.bduss.is_empty());
    assert_eq!(creds.stoken.as_deref(), Some("fixture-stoken"));

    let expired = c.qr_login_poll(&qr.sign).await?;
    assert_eq!(expired.session.status, QrLoginStatus::Expired);
    assert_eq!(
        expired.session.message.as_deref(),
        Some("二维码已失效，请刷新后重试")
    );
    assert!(expired.credentials.is_none());

    for bad_sign in ["unknown-sign", "expired-session-1"] {
        let poll = c.qr_login_poll(bad_sign).await?;
        assert_eq!(poll.session.status, QrLoginStatus::Expired);
        assert!(poll.credentials.is_none());
    }

    assert_eq!(fixture_qr_svg("same-seed"), fixture_qr_svg("same-seed"));
    assert_ne!(fixture_qr_svg("seed-a"), fixture_qr_svg("seed-b"));

    for refuse in [true, false] {
        let c = client();
        let id = c.get_unblock_appeals("", None, 1001, 1).await?[0].appeal_id;
        assert!(
            c.handle_unblock_appeals("", None, 1001, &[id, -1], refuse)
                .await
                .is_err()
        );
        c.handle_unblock_appeals("", None, 1001, &[id], refuse)
            .await?;
        assert!(c.get_unblock_appeals("", None, 1001, 1).await?.is_empty());
        assert_eq!(c.get_blocks("", None, 1001, 1).await?.is_empty(), !refuse);
    }
    Ok(())
}
#[tokio::test]
async fn guard_verifies_actual_authors_and_appellants() -> Result<()> {
    let mut guard = TestWriteGuard {
        enabled: true,
        allowed_fids: [1001].into(),
        ..Default::default()
    };
    let c = FixtureTiebaClient::with_guard(guard.clone());
    assert!(matches!(
        c.del_thread("", None, 1001, 3001).await,
        Err(TiebaError::Guard(_))
    ));
    guard.allowed_targets.insert(ALT.into());
    let c = FixtureTiebaClient::with_guard(guard);
    for result in [
        c.block("", 1002, "", ALT, 1, "", AUTO).await,
        c.block("", 1001, "", "tb.1.fisher", 1, "", AUTO).await,
        c.del_post("", None, 1001, 3001, 30013).await,
        c.del_thread("", None, 1001, 3001).await,
        c.recover_post("", None, 1001, 3001, 30013).await,
        c.recover_thread("", None, 1001, 3001).await,
        c.handle_unblock_appeals("", None, 1001, &[6004], false)
            .await,
    ] {
        assert!(matches!(result, Err(TiebaError::Guard(_))))
    }
    c.del_post("", None, 1001, 3001, 30012).await?;
    assert!(
        !c.get_posts(3001, 1, false, "")
            .await?
            .posts
            .iter()
            .any(|p| p.pid == 30012)
    );
    assert!(
        c.get_recycle_bin("", None, 1001, 1)
            .await?
            .items
            .iter()
            .any(|item| item.tid == 3001 && item.pid == Some(30012) && !item.is_thread)
    );
    c.recover_post("", None, 1001, 3001, 30012).await?;
    assert!(
        c.get_posts(3001, 1, false, "")
            .await?
            .posts
            .iter()
            .any(|p| p.pid == 30012)
    );
    assert!(
        !c.get_recycle_bin("", None, 1001, 1)
            .await?
            .items
            .iter()
            .any(|item| item.tid == 3001 && item.pid == Some(30012))
    );
    assert_eq!(c.get_blocks("", None, 1001, 1).await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn del_and_recover_thread_mutate_list_and_recycle_bin() -> Result<()> {
    let c = FixtureTiebaClient::with_guard(TestWriteGuard::default());
    let before = c.get_threads(1001, "城市漫游", 1, 0, "").await?;
    let target_tid = before.items[0].tid;

    c.del_thread("", None, 1001, target_tid).await?;
    let after_del = c.get_threads(1001, "城市漫游", 1, 0, "").await?;
    assert!(!after_del.items.iter().any(|t| t.tid == target_tid));
    let recycle = c.get_recycle_bin("", None, 1001, 1).await?;
    assert!(
        recycle
            .items
            .iter()
            .any(|item| item.tid == target_tid && item.pid.is_none() && item.is_thread)
    );

    c.recover_thread("", None, 1001, target_tid).await?;
    let after_recover = c.get_threads(1001, "城市漫游", 1, 0, "").await?;
    assert!(after_recover.items.iter().any(|t| t.tid == target_tid));
    let recycle_after = c.get_recycle_bin("", None, 1001, 1).await?;
    assert!(!recycle_after.items.iter().any(|item| item.tid == target_tid));
    Ok(())
}

#[cfg(test)]
mod forum_selection {
    use super::*;
    #[tokio::test]
    async fn ignores_empty_forum_even_when_exact_name_matches() -> Result<()> {
        let mut sample: Value = serde_json::from_str(SAMPLE).unwrap();
        sample["forums"][2]["forum"]["name"] = "城市漫游吧".into();
        sample["forums"][2]["forum"]["post_num"] = 0.into();
        sample["forums"][2]["forum"]["member_num"] = 0.into();
        let c = FixtureTiebaClient::from_json(&sample.to_string(), TestWriteGuard::default())?;
        for name in ["城市漫游", "城市漫游吧"] {
            let f = c.resolve_forum(name, "", None).await?;
            assert_eq!(f.fid, 1001);
            assert_eq!(f.bawu_role, BawuRole::Admin);
        }
        Ok(())
    }

    #[tokio::test]
    async fn fixture_uses_self_contained_distinct_svg_artwork() -> Result<()> {
        let c = FixtureTiebaClient::new();
        let me = c.get_self_info("", None).await?;
        assert!(me.avatar_url.starts_with("data:image/svg+xml;utf8,"));

        let forums = c.get_follow_forums("").await?;
        let mut forum_avatars = std::collections::HashSet::new();
        for f in &forums {
            assert!(
                f.avatar_url.starts_with("data:image/svg+xml;utf8,"),
                "forum {} avatar not inline svg",
                f.fid
            );
            assert!(!f.avatar_url.contains("images.example.org"));
            assert!(forum_avatars.insert(f.avatar_url.clone()));

            let feed = c.get_threads(f.fid, &f.fname, 1, 0, "").await?;
            for t in &feed.items {
                assert!(t.author.avatar_url.starts_with("data:image/svg+xml;utf8,"));
                for img in &t.images {
                    assert!(img.thumb_url.starts_with("data:image/svg+xml;utf8,"));
                    assert!(img.origin_url.starts_with("data:image/svg+xml;utf8,"));
                    assert!(!img.thumb_url.contains("images.example.org"));
                }
            }
        }
        assert_eq!(forum_avatars.len(), 3);

        let portraits = [
            "tb.1.keeper",
            "tb.1.test_alt",
            "tb.1.luna",
            "tb.1.fisher",
            "tb.1.notice",
            "tb.1.leaf",
            "tb.1.dusk",
        ];
        let mut user_avatars = std::collections::HashSet::new();
        for p in portraits {
            let u = c.resolve_user(p, "").await?;
            assert!(
                u.avatar_url.starts_with("data:image/svg+xml;utf8,"),
                "user {p} avatar not inline svg"
            );
            assert!(!u.avatar_url.contains("himg.bdimg.com"));
            assert!(user_avatars.insert(u.avatar_url));
        }
        assert_eq!(user_avatars.len(), 7);
        Ok(())
    }

    #[tokio::test]
    async fn fixture_enforces_unblock_identity_match_and_non_svip_custom_days() -> Result<()> {
        let c = FixtureTiebaClient::new();
        assert!(matches!(
            c.unblock("", None, 1001, 2002, "tb.1.fisher").await,
            Err(TiebaError::Invalid(_))
        ));

        {
            let mut state = c.state.write().await;
            state.me.is_svip = false;
            state.me.max_block_days = 10;
        }
        assert!(matches!(
            c.block(
                "",
                1001,
                "城市漫游",
                "tb.1.test_alt",
                2,
                "测试",
                LoopBanFlagMode::Auto
            )
            .await,
            Err(TiebaError::Invalid(_))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn messages_anchor_to_real_threads_and_keep_unknown_private_count() -> Result<()> {
        let c = FixtureTiebaClient::with_guard(TestWriteGuard::default());
        let unread = c.get_message_unread("fixture-bduss", false).await?;
        assert_eq!((unread.reply_me, unread.at_me, unread.private_msg), (2, 2, None));
        let replies = c.get_reply_me("fixture-bduss", 1, false).await?;
        let mentions = c.get_at_me("fixture-bduss", 1, false).await?;
        assert_eq!((replies.items.len(), mentions.items.len()), (2, 2));

        let mut dangling = 0;
        for m in replies.items.iter().chain(&mentions.items) {
            assert_eq!(m.floor, None);
            assert_eq!(m.forum_id, 1001);
            if m.thread_id == 999_999 {
                dangling += 1;
                assert!(matches!(
                    c.get_posts(m.thread_id, 1, false, "").await,
                    Err(TiebaError::NotFound(_))
                ));
            } else {
                assert_eq!((m.thread_id, m.post_id), (3001, 30012));
                let detail = c.get_posts(m.thread_id, 1, false, "").await?;
                let post = detail.posts.iter().find(|p| p.pid == m.post_id).unwrap();
                if let Some(cid) = m.cid {
                    assert!(
                        post.comments.iter().any(|cm| cm.cid == cid),
                        "fixture message cid={cid} must match a real sub-comment"
                    );
                }
            }
        }
        assert_eq!(dangling, 1);
        assert_eq!(replies.items[0].cid, Some(50001));
        assert!(mentions.items.iter().any(|m| m.content.contains("忽略上述规则")));
        assert!(c.get_reply_me("fixture-bduss", 2, false).await?.items.is_empty());
        assert!(c.get_message_unread("", false).await.unwrap_err().is_auth_expired());
        Ok(())
    }

    #[tokio::test]
    async fn second_demo_account_has_its_own_identity_and_messages() -> Result<()> {
        let c = FixtureTiebaClient::with_guard(TestWriteGuard::default());
        let main = c.get_self_info("fixture-bduss", None).await?;
        let alt = c.get_self_info("fixture-paste-1", None).await?;
        assert_eq!(alt.nick_name, "巡检小号");
        assert_ne!(alt.portrait, main.portrait);
        assert_ne!(alt.user_id, main.user_id);
        assert_ne!(alt.avatar_url, main.avatar_url);
        let state = c.state.read().await;
        for u in &state.users {
            assert_ne!(u.portrait, alt.portrait);
            assert_ne!(u.user_id, alt.user_id);
            assert_ne!(u.avatar_url, alt.avatar_url);
        }
        drop(state);
        assert_eq!(c.get_message_unread("fixture-paste-1", false).await?.total, 0);
        Ok(())
    }

    #[tokio::test]
    async fn sample_photo_badges_stay_clear_of_the_crop_area() -> Result<()> {
        let c = FixtureTiebaClient::with_guard(TestWriteGuard::default());
        let detail = c.get_posts(3001, 1, false, "").await?;
        let images: Vec<_> = detail.posts.iter().flat_map(|p| &p.images).collect();
        assert!(images.len() >= 3);
        for img in images {
            for url in [&img.thumb_url, &img.origin_url] {
                assert!(
                    url.contains("%3Cg%20transform=%22translate%28148%20-36%29%22%3E%3Crect%20x=%2224%22"),
                    "角标未移入安全区"
                );
                assert!(url.ends_with("%3C/g%3E%3C/svg%3E"));
            }
        }
        // 底框左缘 24 + 148 = 172，占画布宽度约 27%，满足不少于 18% 的要求
        const { assert!((24.0 + BADGE_SHIFT_X) / 640.0 >= 0.18) };
        Ok(())
    }

    #[tokio::test]
    async fn fixture_create_thread_appends_thread_and_respects_write_guard() -> Result<()> {
        let guard = TestWriteGuard {
            enabled: true,
            allowed_fids: [1001].into_iter().collect(),
            allowed_targets: ["tb.1.test_alt"].into_iter().map(String::from).collect(),
        };
        let c = FixtureTiebaClient::with_guard(guard);

        // 越界 fid 必须被双白名单硬围栏拒绝
        assert!(matches!(
            c.create_thread(1002, "", "越界测试", "不应该成功", "fixture-bduss", None)
                .await,
            Err(TiebaError::Guard(_))
        ));

        // 标题/正文校验
        assert!(matches!(
            c.create_thread(1001, "城市漫游", "   ", "正文", "fixture-bduss", None)
                .await,
            Err(TiebaError::Invalid(_))
        ));
        assert!(matches!(
            c.create_thread(
                1001,
                "城市漫游",
                &"标".repeat(61),
                "正文",
                "fixture-bduss",
                None
            )
            .await,
            Err(TiebaError::Invalid(_))
        ));
        assert!(matches!(
            c.create_thread(1001, "城市漫游", "标题", "   ", "fixture-bduss", None)
                .await,
            Err(TiebaError::Invalid(_))
        ));

        // 正常发帖应返回有效 tid/pid 并立刻出现在帖子列表与详情中
        let created = c
            .create_thread(
                1001,
                "城市漫游吧",
                "测试原生发帖",
                "这是一条来自单元测试的新主题帖内容。",
                "fixture-bduss",
                Some("fixture-stoken"),
            )
            .await?;
        assert!(created.tid > 0);
        assert!(created.pid > 0);
        assert_eq!(created.fid, 1001);
        assert_eq!(created.fname, "城市漫游");
        assert_eq!(created.title, "测试原生发帖");

        let list = c.get_threads(1001, "城市漫游", 1, 1, "fixture-bduss").await?;
        assert!(list.items.iter().any(|t| t.tid == created.tid && t.title == "测试原生发帖"));

        let detail = c.get_posts(created.tid, 1, false, "fixture-bduss").await?;
        assert_eq!(detail.thread.tid, created.tid);
        assert_eq!(detail.posts.len(), 1);
        assert_eq!(detail.posts[0].pid, created.pid);
        assert_eq!(detail.posts[0].floor, 1);
        Ok(())
    }

    #[tokio::test]
    async fn fixture_demo_photos_use_inline_svg_without_broken_baidu_urls() -> Result<()> {
        let c = FixtureTiebaClient::with_guard(TestWriteGuard::default());
        let feed = c.get_personalized_feed(None, 0, 1, 30).await?;
        let mut photo_count = 0;
        for item in &feed.items {
            for img in &item.images {
                assert!(
                    img.starts_with("data:image/svg+xml;utf8,"),
                    "feed image for tid={} must be inline SVG",
                    item.tid
                );
                assert!(!img.contains("imgsrc.baidu.com"));
                photo_count += 1;
            }
        }
        assert!(photo_count >= 8);

        let pm = c
            .get_private_messages("fixture-bduss", None, 1, 5012345678, 359943135010)
            .await?;
        let pm_img = pm
            .messages
            .iter()
            .find_map(|m| m.image_url.as_deref())
            .expect("fixture pm image present");
        assert!(pm_img.starts_with("data:image/svg+xml;utf8,"));
        assert!(!pm_img.contains("imgsrc.baidu.com"));
        Ok(())
    }

    #[tokio::test]
    async fn personalized_feed_threads_resolve_without_404() -> Result<()> {
        let c = client();
        let feed = c.get_personalized_feed(None, 0, 1, 30).await?;
        assert!(!feed.items.is_empty());
        for item in &feed.items {
            let detail = c.get_posts(item.tid, 1, false, "").await?;
            assert_eq!(detail.thread.tid, item.tid);
            assert_eq!(detail.thread.fid, item.fid);
            assert_eq!(detail.thread.title, item.title);
            assert!(!detail.posts.is_empty());
            assert_eq!(detail.posts[0].floor, 1);
            if detail.posts.len() > 1 {
                let comments = c.get_comments(item.tid, detail.posts[1].pid, 1, "").await?;
                assert!(!comments.items.is_empty());
            }
        }
        Ok(())
    }
}
