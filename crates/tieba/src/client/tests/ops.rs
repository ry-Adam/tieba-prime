use super::*;
use crate::client::keywords::build_keyword_commit_form;
use serde_json::json;

#[tokio::test]
    async fn every_write_method_enforces_test_write_guard_before_http() {
        let client = RealTiebaClient::with_guard(TestWriteGuard {
            enabled: true,
            allowed_fids: [1001].into_iter().collect(),
            allowed_targets: ["2002".to_string(), "tb.1.allowed".to_string()]
                .into_iter()
                .collect(),
        })
        .unwrap();

        // 1. 允许吧但目标越界 -> 全部拒绝
        assert!(matches!(
            client
                .set_thread_good("fake", None, 1001, "测试吧", 9999, false)
                .await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .set_thread_top("fake", None, 1001, "测试吧", 9999, true)
                .await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .agree(1001, 9999, None, false, false, "fake", None)
                .await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .agree(1001, 2002, Some(8888), false, false, "fake", None)
                .await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .reply_post(1001, "测试吧", 9999, "hello", None, None, None, "fake", None)
                .await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .reply_thread(1001, "测试吧", 9999, "hello", "fake", "")
                .await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client.mark_private_read("fake", None, 1, 888888).await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client.follow_user("fake", "tb.1.stranger", true).await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .add_blacklist("fake", None, 1001, 8888, "tb.1.stranger")
                .await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .remove_blacklist("fake", None, 1001, 8888, "tb.1.stranger")
                .await,
            Err(TiebaError::Guard(_))
        ));

        // 2. 越界吧 -> 全部拒绝
        assert!(matches!(
            client.sign_forum(9999, "其他吧", "fake", None).await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client.msign_forums(&[1001, 9999], "fake", None).await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client.unfollow_forum("fake", None, 9999, "其他吧").await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .set_forum_follow(9999, "其他吧", true, "fake", None)
                .await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client
                .create_thread(9999, "其他吧", "标题", "正文", "fake", None)
                .await,
            Err(TiebaError::Guard(_))
        ));
    }

    #[tokio::test]
    async fn stale_tbs_evicts_cache_and_retries_once() {
        let client = std::sync::Arc::new(
            RealTiebaClient::with_guard(TestWriteGuard::default()).unwrap(),
        );
        client.remember("fake_bduss", "stale_tbs").await;
        assert!(!client.tokens.lock().await.contains_key("fake_bduss"));
        assert!(
            client
                .tokens
                .lock()
                .await
                .contains_key(&token_cache_key("fake_bduss"))
        );

        let fetches = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let invalidations = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));

        let f_clone = fetches.clone();
        let i_clone = invalidations.clone();
        let a_clone = attempts.clone();
        let c_clone = client.clone();
        let outcome = retry_with_fresh_tbs(
            || {
                let n = f_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async move {
                    Ok(if n == 0 {
                        "stale_tbs".to_string()
                    } else {
                        "fresh_tbs".to_string()
                    })
                }
            },
            || {
                i_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let c = c_clone.clone();
                async move {
                    c.invalidate_tbs("fake_bduss").await;
                }
            },
            |tbs| {
                a_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async move {
                    if tbs == "stale_tbs" {
                        Err(TiebaError::remote_msg(110001, "tbs 已过期"))
                    } else {
                        Ok(tbs)
                    }
                }
            },
        )
        .await
        .unwrap();

        assert_eq!(outcome, "fresh_tbs");
        assert_eq!(fetches.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(invalidations.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(!client.tokens.lock().await.contains_key("fake_bduss"));

        // 非 tbs 错误（如内容不存在）绝不重试
        let non_tbs_attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n_clone = non_tbs_attempts.clone();
        let err = retry_with_fresh_tbs(
            || async { Ok("ok_tbs".to_string()) },
            || async {},
            |_tbs| {
                n_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async move { Err::<(), _>(TiebaError::remote(310002)) }
            },
        )
        .await;
        assert!(err.is_err());
        assert_eq!(non_tbs_attempts.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn response_requires_vcode_treats_zero_flag_as_false() {
        // 贴吧回帖成功时常见 info.need_vcode = "0" 或 0，绝不能误判为触发验证码
        let ok_str_zero = serde_json::json!({
            "error_code": "0",
            "info": { "need_vcode": "0", "vcode_md5": "" },
            "pid": "123456"
        });
        assert!(!response_requires_vcode(0, "", &ok_str_zero));

        let ok_num_zero = serde_json::json!({
            "error_code": 0,
            "info": { "need_vcode": 0 },
            "data": { "need_vcode": false }
        });
        assert!(!response_requires_vcode(0, "", &ok_num_zero));

        let real_vcode_flag = serde_json::json!({
            "error_code": "0",
            "info": { "need_vcode": "1", "vcode_md5": "abc123" }
        });
        assert!(response_requires_vcode(0, "", &real_vcode_flag));

        let vcode_err_code = serde_json::json!({ "error_code": "220034" });
        assert!(response_requires_vcode(220034, "", &vcode_err_code));
        assert!(response_requires_vcode(2150040, "", &serde_json::json!({})));

        let err_with_meta = serde_json::json!({
            "error_code": "40",
            "info": { "vcode_md5": "deadbeef" }
        });
        assert!(response_requires_vcode(40, "需要验证码", &err_with_meta));

        // 238009 楼主限制评论但附带 vcode_md5 时绝不能误判为验证码
        let comment_restricted = serde_json::json!({
            "error_code": "238009",
            "error_msg": "由于楼主设置了评论权限你无法评论此贴哦",
            "info": { "need_vcode": "", "vcode_md5": "deadbeef", "vcode_type": "" }
        });
        assert!(!response_requires_vcode(
            238009,
            "由于楼主设置了评论权限你无法评论此贴哦",
            &comment_restricted
        ));
    }

    #[test]
    fn extract_set_cookie_stoken_handles_multiple_headers_and_case() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.append(
            reqwest::header::SET_COOKIE,
            "BAIDUID=12345; Path=/; Domain=.baidu.com".parse().unwrap(),
        );
        headers.append(
            reqwest::header::SET_COOKIE,
            "stoken=deleted; Path=/; Max-Age=0".parse().unwrap(),
        );
        headers.append(
            reqwest::header::SET_COOKIE,
            "STOKEN=tb_valid_stoken_987; Path=/; HttpOnly".parse().unwrap(),
        );
        assert_eq!(
            extract_set_cookie_stoken(&headers).as_deref(),
            Some("tb_valid_stoken_987")
        );
    }

    #[test]
    fn redirect_allowlist_and_classification_block_ssrf_and_detect_permission() {
        let base = url::Url::parse("https://tieba.baidu.com/bawu2/platform/listPostLog").unwrap();

        // 禁止非白名单域名、非 HTTPS、以及带 userinfo 的重定向
        assert!(resolve_allowed_baidu_redirect(&base, "https://evil.com/steal").is_none());
        assert!(
            resolve_allowed_baidu_redirect(&base, "https://tieba.baidu.com.evil.com/x").is_none()
        );
        assert!(
            resolve_allowed_baidu_redirect(&base, "http://tieba.baidu.com/bawu2/platform/index")
                .is_none()
        );
        assert!(
            resolve_allowed_baidu_redirect(&base, "https://user:pass@tieba.baidu.com/").is_none()
        );

        let passport = resolve_allowed_baidu_redirect(
            &base,
            "https://passport.baidu.com/v3/login/api/auth/?return_type=5&tpl=tb",
        )
        .unwrap();
        assert_eq!(classify_web_redirect(&passport), WebRedirectAction::AuthSync);

        let wappass = resolve_allowed_baidu_redirect(
            &base,
            "https://wappass.baidu.com/passport/?login&u=https%3A%2F%2Ftieba.baidu.com",
        )
        .unwrap();
        assert_eq!(classify_web_redirect(&wappass), WebRedirectAction::AuthSync);

        let perm_f = resolve_allowed_baidu_redirect(&base, "/f?kw=%E6%B5%8B%E8%AF%95").unwrap();
        assert_eq!(
            classify_web_redirect(&perm_f),
            WebRedirectAction::PermissionDenied
        );

        let perm_idx =
            resolve_allowed_baidu_redirect(&base, "https://tieba.baidu.com/bawu2/platform/index")
                .unwrap();
        assert_eq!(
            classify_web_redirect(&perm_idx),
            WebRedirectAction::PermissionDenied
        );

        let same = resolve_allowed_baidu_redirect(
            &base,
            "/bawu2/platform/listPostLog?word=%E6%B5%8B%E8%AF%95&pn=1&ie=utf-8",
        )
        .unwrap();
        assert_eq!(
            classify_web_redirect(&same),
            WebRedirectAction::SameOriginFollow
        );
    }

    #[test]
    fn device_fingerprint_is_deterministic_and_hides_bduss() {
        let secret = "fake-bduss-secret-value-001";
        let fp1 = DeviceFingerprint::for_bduss(secret);
        let fp2 = DeviceFingerprint::for_bduss(secret);
        let fp3 = DeviceFingerprint::for_bduss("fake-bduss-secret-value-002");
        assert_eq!(fp1, fp2);
        assert_ne!(fp1.cuid, fp3.cuid);
        assert!(fp1.cuid.contains("|V"));
        assert!(fp1.c3_aid.starts_with("A00-"));
        assert!(fp1.client_id.starts_with("wappc_"));
        assert!(!fp1.cuid.contains(secret));
        assert!(!fp1.c3_aid.contains(secret));
        assert!(!fp1.client_id.contains(secret));
    }

    #[test]
    fn first_post_cache_extracts_hits_and_evicts_at_cap() {
        let client = RealTiebaClient::with_guard(TestWriteGuard::default()).unwrap();
        let feed = serde_json::json!({
            "thread_list": [
                { "tid": "1001", "first_post_id": "9001" },
                { "id": 1002, "first_post": { "id": 9002 } },
                { "tid": 1003, "first_post": { "pid": "9003" } },
                { "tid": 1004, "pid": 9004 },
                { "tid": 1005, "first_post_id": 9005, "is_ad": 1 },
                { "tid": 1006, "first_post_id": 9006, "is_deleted": 1 }
            ]
        });
        let extracted = parse::extract_personalized_first_post_ids(&feed);
        assert_eq!(
            extracted,
            vec![(1001, 9001), (1002, 9002), (1003, 9003), (1004, 9004)]
        );
        for (tid, pid) in extracted {
            client.put_cached_first_post_id(tid, pid);
        }
        assert_eq!(client.get_cached_first_post_id(1001), Some(9001));
        assert_eq!(client.get_cached_first_post_id(1002), Some(9002));
        assert_eq!(client.get_cached_first_post_id(1003), Some(9003));
        assert_eq!(client.get_cached_first_post_id(1004), Some(9004));
        assert_eq!(client.get_cached_first_post_id(1005), None);

        // 超过 FIRST_POST_CACHE_MAX 时自动淘汰，防止内存泄漏
        for i in 0..=(FIRST_POST_CACHE_MAX as i64 + 10) {
            client.put_cached_first_post_id(10_000 + i, 50_000 + i);
        }
        let len = client.first_post_cache.lock().unwrap().len();
        assert!(len <= FIRST_POST_CACHE_MAX);
        assert_eq!(
            client.get_cached_first_post_id(10_000 + FIRST_POST_CACHE_MAX as i64 + 10),
            Some(50_000 + FIRST_POST_CACHE_MAX as i64 + 10)
        );
    }

    #[tokio::test]
    async fn agree_thread_strategy_remembers_winner_for_one_rtt_next_time() {
        let client = RealTiebaClient::with_guard(TestWriteGuard::default()).unwrap();
        assert_eq!(
            client.preferred_agree_strategy(),
            AgreeThreadStrategy::ZeroObj3
        );

        // 第一次点赞：未缓存 first_post_id，ZeroObj3 遇 3280004 → 查主楼 → FirstPidObj3 遇 3280004 → FirstPidObj1 成功
        let mut first_calls: Vec<(i64, i32)> = Vec::new();
        let mut resolve_count = 0usize;
        let code = client
            .execute_thread_agree_with_strategy(
                7001,
                false,
                |pid, obj_type| {
                    first_calls.push((pid, obj_type));
                    async move {
                        if pid == 88001 && obj_type == 1 {
                            Ok(0)
                        } else {
                            Ok(3280004)
                        }
                    }
                },
                || {
                    resolve_count += 1;
                    async { Some(88001) }
                },
            )
            .await
            .unwrap();
        assert_eq!(code, 0);
        assert_eq!(resolve_count, 1);
        assert_eq!(first_calls, vec![(0, 3), (88001, 3), (88001, 1)]);
        assert_eq!(
            client.preferred_agree_strategy(),
            AgreeThreadStrategy::FirstPidObj1
        );

        // 第二次点赞另一条已预填缓存的主题帖：直接 1 RTT 命中 (FirstPidObj1)，不再触发详情查询与 3280004
        client.put_cached_first_post_id(7002, 88002);
        let mut second_calls: Vec<(i64, i32)> = Vec::new();
        let mut second_resolve_count = 0usize;
        let code2 = client
            .execute_thread_agree_with_strategy(
                7002,
                false,
                |pid, obj_type| {
                    second_calls.push((pid, obj_type));
                    async move {
                        assert_eq!((pid, obj_type), (88002, 1));
                        Ok(0)
                    }
                },
                || {
                    second_resolve_count += 1;
                    async { Some(99999) }
                },
            )
            .await
            .unwrap();
        assert_eq!(code2, 0);
        assert_eq!(second_resolve_count, 0);
        assert_eq!(second_calls, vec![(88002, 1)]);
    }

    #[tokio::test]
    async fn agree_thread_strategy_cold_start_uses_first_pid_obj1_in_one_rtt_when_cached() {
        let client = RealTiebaClient::with_guard(TestWriteGuard::default()).unwrap();
        client.put_cached_first_post_id(7701, 99001);
        let mut calls = Vec::new();
        let mut resolve_count = 0usize;
        let code = client
            .execute_thread_agree_with_strategy(
                7701,
                false,
                |pid, obj_type| {
                    calls.push((pid, obj_type));
                    async move { Ok(0) }
                },
                || {
                    resolve_count += 1;
                    async { Some(99001) }
                },
            )
            .await
            .unwrap();
        assert_eq!(code, 0);
        assert_eq!(resolve_count, 0);
        assert_eq!(calls, vec![(99001, 1)]);
        assert_eq!(
            client.preferred_agree_strategy(),
            AgreeThreadStrategy::FirstPidObj1
        );
    }

    #[test]
    fn classify_web_redirect_identifies_bawu_permission_denied_immediately() {
        let u1 = url::Url::parse("https://tieba.baidu.com/bawu2/platform/index?word=test").unwrap();
        let u2 = url::Url::parse("https://tieba.baidu.com/bawu2/platform/error").unwrap();
        let u3 = url::Url::parse("https://tieba.baidu.com/f?kw=test").unwrap();
        assert_eq!(classify_web_redirect(&u1), WebRedirectAction::PermissionDenied);
        assert_eq!(classify_web_redirect(&u2), WebRedirectAction::PermissionDenied);
        assert_eq!(classify_web_redirect(&u3), WebRedirectAction::PermissionDenied);
    }

    #[test]
    fn reply_app_cooldown_routes_to_web_channel_per_account_until_expiry() {
        let client = RealTiebaClient::with_guard(TestWriteGuard::default()).unwrap();
        let acc_a = "bduss-reply-acc-a";
        let acc_b = "bduss-reply-acc-b";

        assert!(!client.is_reply_app_in_cooldown(acc_a));
        assert!(!client.is_reply_app_in_cooldown(acc_b));

        // 账号 A 触发风控且网页通道成功后进入冷却期，账号 B 不受影响
        client.mark_reply_app_cooldown(acc_a);
        assert!(client.is_reply_app_in_cooldown(acc_a));
        assert!(!client.is_reply_app_in_cooldown(acc_b));

        // 冷却期过期后自动失效并清理
        {
            let mut map = client.reply_app_cooldown.lock().unwrap();
            map.insert(
                actor_digest(acc_a),
                Instant::now() - Duration::from_secs(1),
            );
        }
        assert!(!client.is_reply_app_in_cooldown(acc_a));
        assert!(!client
            .reply_app_cooldown
            .lock()
            .unwrap()
            .contains_key(&actor_digest(acc_a)));

        // 显式清除冷却生效
        client.mark_reply_app_cooldown(acc_a);
        assert!(client.is_reply_app_in_cooldown(acc_a));
        client.clear_reply_app_cooldown(acc_a);
        assert!(!client.is_reply_app_in_cooldown(acc_a));
    }

    #[test]
    fn im_transport_cooldown_skips_broken_native_im_until_expiry() {
        let client = RealTiebaClient::with_guard(TestWriteGuard::default()).unwrap();
        let acc_a = "bduss-im-acc-a";
        let acc_b = "bduss-im-acc-b";

        assert!(!client.is_im_transport_in_cooldown(acc_a));
        client.mark_im_transport_cooldown(acc_a);
        assert!(client.is_im_transport_in_cooldown(acc_a));
        assert!(!client.is_im_transport_in_cooldown(acc_b));

        // 模拟 3 分钟 TTL 过期后自动恢复
        {
            let mut map = client.im_transport_cooldown.lock().unwrap();
            map.insert(
                actor_digest(acc_a),
                Instant::now() - Duration::from_secs(1),
            );
        }
        assert!(!client.is_im_transport_in_cooldown(acc_a));
        assert!(!client
            .im_transport_cooldown
            .lock()
            .unwrap()
            .contains_key(&actor_digest(acc_a)));

        // 确认 pm_http_client 是单例连接池（返回相同静态引用）
        let c1 = pm_http_client().unwrap() as *const reqwest::Client;
        let c2 = pm_http_client().unwrap() as *const reqwest::Client;
        assert_eq!(c1, c2);
    }

    #[tokio::test]
    async fn test_write_guard_blocks_all_new_and_existing_fallback_channels() {
        let guard = TestWriteGuard {
            enabled: true,
            allowed_fids: [100].into_iter().collect(),
            allowed_targets: ["200".to_string()].into_iter().collect(),
        };
        let client = RealTiebaClient::with_guard(guard).unwrap();

        // 1. 点赞越界被拦截
        let err = client
            .agree(999, 200, None, false, false, "test_bduss", None)
            .await
            .unwrap_err();
        assert!(matches!(err, TiebaError::Guard(_)));

        // 2. 回帖主通道与冷却直走网页通道均被双白名单拦截
        client.mark_reply_app_cooldown("test_bduss");
        let err = client
            .reply_thread(999, "测试吧", 200, "hello", "test_bduss", "")
            .await
            .unwrap_err();
        assert!(matches!(err, TiebaError::Guard(_)));

        let err = client
            .reply_post(100, "测试吧", 999, "hello", None, None, None, "test_bduss", None)
            .await
            .unwrap_err();
        assert!(matches!(err, TiebaError::Guard(_)));

        // 3. 网页双回避通道（/mo/q/apubpost + /f/commit/post/add）内部纵深防御同样拦截越界
        let err = client
            .web_reply_fallback(
                999,
                "测试吧",
                200,
                "hello",
                None,
                None,
                "fake_tbs",
                "test_bduss",
                None,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, TiebaError::Guard(_)));

        let err = client
            .web_reply_fallback(
                100,
                "测试吧",
                999,
                "hello",
                None,
                None,
                "fake_tbs",
                "test_bduss",
                None,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, TiebaError::Guard(_)));

        // 4. 私信主通道与冷却后网页回避通道均被目标白名单拦截
        client.mark_im_transport_cooldown("test_bduss");
        let err = client
            .send_private_message("test_bduss", None, 999, "hi")
            .await
            .unwrap_err();
        assert!(matches!(err, TiebaError::Guard(_)));
    }

    #[tokio::test]
    async fn recover_write_auth_error_retries_with_synced_stoken_then_falls_back() {
        let mut invalidated = false;
        let mut synced = false;
        let mut seen_retry_stoken: Option<Option<String>> = None;
        let mut fallback_marked = false;

        // 场景 A：同步 stoken 后 App 重试成功（不触发网页兜底）
        let inv_ref = &mut invalidated;
        let sync_ref = &mut synced;
        let seen_ref = &mut seen_retry_stoken;
        let fb_ref = &mut fallback_marked;
        let res = recover_write_auth_error(
            1,
            "old_tbs".to_string(),
            move || async move {
                *inv_ref = true;
            },
            move || async move {
                *sync_ref = true;
                Some("fresh_tieba_stoken".to_string())
            },
            |_| async { Ok("fresh_tbs".to_string()) },
            move |tbs, st| async move {
                *seen_ref = Some(st.clone());
                assert_eq!(tbs, "fresh_tbs");
                assert_eq!(st.as_deref(), Some("fresh_tieba_stoken"));
                WriteAuthOutcome::Ok("ok_from_retry")
            },
            |_, _| async { Ok(Some("should_not_run")) },
            move || *fb_ref = true,
            "当前账号登录已失效，请重新登录",
        )
        .await
        .unwrap();
        assert_eq!(res, "ok_from_retry");
        assert!(invalidated && synced);
        assert_eq!(
            seen_retry_stoken,
            Some(Some("fresh_tieba_stoken".to_string()))
        );
        assert!(!fallback_marked);

        // 场景 B：同步不到 stoken 时，重试传 None（绝不重传坏 stoken），仍返回 1 后自动网页兜底成功
        let mut retry_st_b = Some("unset".to_string());
        let retry_ref = &mut retry_st_b;
        let fb_ref_b = &mut fallback_marked;
        let res_b = recover_write_auth_error(
            1,
            "old_tbs".to_string(),
            || async {},
            || async { None },
            |_| async { Ok("fresh_tbs".to_string()) },
            move |_, st| async move {
                *retry_ref = st;
                WriteAuthOutcome::AuthFailed(1)
            },
            |tbs, st| async move {
                assert_eq!(tbs, "fresh_tbs");
                assert!(st.is_none());
                Ok(Some("ok_from_web_fallback"))
            },
            move || *fb_ref_b = true,
            "当前账号登录已失效，请重新登录",
        )
        .await
        .unwrap();
        assert_eq!(res_b, "ok_from_web_fallback");
        assert!(retry_st_b.is_none());
        assert!(fallback_marked);

        // 场景 C：重试与网页兜底全部失败，才返回错误码 1
        let err_c = recover_write_auth_error::<&str, _, _, _, _, _, _, _, _, _, _>(
            1,
            "old_tbs".to_string(),
            || async {},
            || async { None },
            |_| async { Ok("fresh_tbs".to_string()) },
            |_, _| async { WriteAuthOutcome::AuthFailed(1) },
            |_, _| async { Ok(None) },
            || {},
            "当前账号登录已失效，请重新登录",
        )
        .await
        .unwrap_err();
        match err_c {
            TiebaError::Remote { code, message } => {
                assert_eq!(code, 1);
                assert_eq!(message, "当前账号登录已失效，请重新登录");
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn extract_write_error_code_strictly_rejects_missing_or_invalid() {
        assert_eq!(extract_write_error_code(&json!({"no": 110001})), Some(110001));
        assert_eq!(extract_write_error_code(&json!({})), None);
        assert_eq!(extract_write_error_code(&json!({"error_code": "0"})), Some(0));
        assert_eq!(
            extract_write_error_code(&json!({"error_code": 220034})),
            Some(220034)
        );
        // 显式存在但非法或为 null 的 error_code 绝不回退到 no=0
        assert_eq!(
            extract_write_error_code(&json!({"error_code": "bad", "no": 0})),
            None
        );
        assert_eq!(
            extract_write_error_code(&json!({"error_code": null, "no": 0})),
            None
        );
        assert_eq!(
            extract_write_error_code(&json!({"error_code": true})),
            None
        );
        assert_eq!(extract_write_error_code(&json!({"error_code": 1.5})), None);
        assert_eq!(
            extract_write_error_code(&json!({"error_code": "403", "no": 0})),
            Some(403)
        );
        assert_eq!(extract_write_error_code(&json!({"no": "0"})), Some(0));
        assert_eq!(extract_write_error_code(&json!({"no": ""})), None);

        assert_eq!(
            extract_write_error_msg(&json!({"error": "需要验证码"})),
            "需要验证码"
        );
        assert_eq!(
            extract_write_error_msg(&json!({"error_msg": "主消息", "error": "次消息"})),
            "主消息"
        );
        assert_eq!(
            extract_write_error_msg(&json!({"errmsg": "错误说明"})),
            "错误说明"
        );
    }

    #[tokio::test]
    async fn invalidate_tbs_trims_bduss_key() {
        let client = RealTiebaClient::new().unwrap();
        client.remember("bduss-abc", "tbs-123").await;
        assert!(!client.tokens.lock().await.contains_key("bduss-abc"));
        assert!(
            client
                .tokens
                .lock()
                .await
                .contains_key(&token_cache_key("bduss-abc"))
        );
        client.invalidate_tbs("  bduss-abc  \n").await;
        assert!(
            !client
                .tokens
                .lock()
                .await
                .contains_key(&token_cache_key("bduss-abc"))
        );
    }

    #[test]
    fn build_keyword_commit_form_matches_contract() {
        let form = build_keyword_commit_form(
            123,
            3,
            1,
            &[KeywordCommitItem {
                item_type: 2,
                thread_id: 1001,
                post_id: 2002,
                sub_post_id: 0,
                keywords: vec!["广告".into()],
            }],
            Some("恶意刷屏"),
        )
        .unwrap();
        let map: HashMap<_, _> = form.into_iter().collect();
        assert_eq!(map.get("forum_id").map(String::as_str), Some("123"));
        assert_eq!(map.get("deal_type").map(String::as_str), Some("3"));
        assert_eq!(map.get("call_from").map(String::as_str), Some("1"));
        assert_eq!(
            map.get("bawu_del_reason_info").map(String::as_str),
            Some("恶意刷屏")
        );
        let items: Vec<serde_json::Value> =
            serde_json::from_str(map.get("deal_info").unwrap()).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["type"], 2);
        assert_eq!(items[0]["thread_id"], 1001);
        assert_eq!(items[0]["post_id"], 2002);
        assert_eq!(items[0]["keywords"], serde_json::json!(["广告"]));
    }

    #[tokio::test]
    async fn token_cache_stores_hashed_keys_and_actor_digest_uses_sha256() {
        let client = RealTiebaClient::new().unwrap();
        let raw_bduss = "secret_bduss_value_123";
        client.remember(&format!("  {raw_bduss}  "), "tbs_val").await;
        {
            let map = client.tokens.lock().await;
            assert!(!map.contains_key(raw_bduss));
            assert!(map.contains_key(&token_cache_key(raw_bduss)));
        }
        client.invalidate_tbs(raw_bduss).await;
        assert!(client.tokens.lock().await.is_empty());

        let digest = actor_digest(raw_bduss);
        assert_eq!(digest.len(), 64);
        assert_ne!(digest, raw_bduss);
    }

    #[test]
    fn search_sort_tabs_and_error_helpers_behave_accurately() {
        assert_ne!(
            search_thread_sort_params(ThreadSearchSort::TimeDesc),
            search_thread_sort_params(ThreadSearchSort::Relevance)
        );
        assert!(should_skip_general_tab_list(&ForumThreadsQuery {
            tab_name: Some("精华".into()),
            ..Default::default()
        }));
        assert!(should_skip_general_tab_list(&ForumThreadsQuery {
            tab_name: Some("自定义".into()),
            is_general_tab: Some(false),
            ..Default::default()
        }));
        assert!(!should_skip_general_tab_list(&ForumThreadsQuery {
            tab_name: Some("史料专区".into()),
            is_general_tab: Some(true),
            ..Default::default()
        }));
        assert!(!is_auth_error_msg("登录页活动已结束"));
        assert!(is_auth_error_msg("登录状态失效，请重新登录"));
        assert!(!is_stale_tbs_error(&TiebaError::remote_msg(
            999,
            "二维码已过期"
        )));
        assert!(is_stale_tbs_error(&TiebaError::remote_msg(
            999,
            "参数已过期"
        )));
    }

    #[test]
    fn checked_preserves_remote_error_message_for_unknown_codes() {
        let err = checked(serde_json::json!({
            "error_code": "1211068",
            "error_msg": "小吧主不能封禁同吧吧务"
        }))
        .unwrap_err();
        assert_eq!(err.to_string(), "小吧主不能封禁同吧吧务（错误码 1211068）");

        let web_err = checked(serde_json::json!({
            "no": 1211068,
            "error": "该用户当前未处于封禁状态"
        }))
        .unwrap_err();
        assert_eq!(
            web_err.to_string(),
            "该用户当前未处于封禁状态（错误码 1211068）"
        );

        let empty_err = checked(serde_json::json!({
            "error_code": 1211068,
            "error_msg": ""
        }))
        .unwrap_err();
        assert_eq!(
            empty_err.to_string(),
            "贴吧未能完成此操作（错误码 1211068）"
        );
    }
