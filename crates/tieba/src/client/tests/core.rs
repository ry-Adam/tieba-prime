use super::*;
use crate::client::browse_user::history_with_fallback;
use serde_json::json;
#[test]

    fn search_query_and_referer_encode_the_same_keyword() -> Result<()> {
        let c = RealTiebaClient::new()?;
        let keyword = "小 月&?#";
        let req = c.search_request(keyword, "")?.build().unwrap();
        assert_eq!(req.url().path(), "/mo/q/search/user");
        assert_eq!(
            req.url().query_pairs().next().unwrap(),
            ("word".into(), keyword.into())
        );
        let referer = url::Url::parse(req.headers()["Referer"].to_str().unwrap()).unwrap();
        assert_eq!(referer.path(), "/mo/q/hybrid/search");
        assert_eq!(
            referer.query_pairs().next().unwrap(),
            ("keyword".into(), keyword.into())
        );
        assert!(!req.headers().contains_key(COOKIE));
        Ok(())
    }

    #[tokio::test]
    async fn history_retries_only_successful_empty_pages_once() -> Result<()> {
        let mut user = parse::card(&w::User {
            id: 21,
            portrait: "tb.1.a".into(),
            ..Default::default()
        })?;
        let page = || w::History {
            post_list: vec![w::Record {
                thread_id: 31,
                content: vec![w::Entry {
                    post_id: 53,
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        for empty in [true, false] {
            let mut calls = vec![];
            let posts = history_with_fallback(&user, |version, rn| {
                calls.push((version, rn));
                std::future::ready(Ok(if empty && calls.len() == 1 {
                    w::History::default()
                } else {
                    page()
                }))
            })
            .await?;
            assert_eq!(posts.len(), 1);
            if empty {
                assert_eq!(calls, [(VERSION, 20), ("8", 74)]);
                assert_eq!(posts[0].source, "legacy_history_fallback");
            } else {
                assert_eq!(calls, [(VERSION, 20)]);
                assert_eq!(posts[0].source, "remote");
            }
        }
        let mut calls = 0;
        for hidden in [false, true] {
            user.is_hide_posts = hidden;
            let result = history_with_fallback(&user, |_, _| {
                calls += 1;
                std::future::ready(Err(TiebaError::remote(403)))
            })
            .await;
            if hidden {
                assert!(result?.is_empty());
            } else {
                assert!(result.is_err());
            }
            assert_eq!(calls, 1);
        }
        Ok(())
    }

    #[test]
    fn block_channels_and_airdrop_fields() {
        use LoopBanFlagMode::*;
        for (day, mode, flag) in [
            (1, Auto, 0),
            (3, Auto, 0),
            (10, Auto, 0),
            (2, Auto, 1),
            (30, Auto, 1),
            (90, Auto, 1),
            (90, ForceStandard, 0),
            (1, ForceSvip, 1),
        ] {
            let form = block_form(1001, "tb.1.test_alt", day, "测试", mode).unwrap();
            assert_eq!(
                form,
                form!["day"=>day,"fid"=>1001,"is_loop_ban"=>flag,"ntn"=>"banid","portrait"=>"tb.1.test_alt","reason"=>"测试","word"=>"-","z"=>6]
            );
        }
        assert!(loop_ban_flag(0, Auto).is_err());
        assert!(loop_ban_flag(91, Auto).is_err());
    }
    #[test]
    fn rpc_rejects_missing_or_malformed_status_and_redacts_messages() {
        for value in [
            json!({"no":"invalid"}),
            json!({"ok":true}),
            json!({"no":0,"error_code":"403","error_msg":"private data"}),
        ] {
            assert!(
                !checked(value)
                    .unwrap_err()
                    .to_string()
                    .contains("private data")
            );
        }
        assert!(checked(json!({"error_code":"0"})).is_ok());
        assert!(checked(json!({"no":0})).is_ok());
        assert!(token("test; bad", None).is_err());
        assert!(token("test", Some("x\ny")).is_err());
        assert!(token("test", None).unwrap().is_sensitive());
    }
    #[test]
    fn protobuf_ad_flag_and_reversed_team_envelope() {
        // 独立于 prost 编码器的线格式样本。字段 59 表示信息流广告。
        let ad = w::Thread::decode(&[8, 42, 216, 3, 1][..]).unwrap();
        assert_eq!(ad.id, 42);
        assert!(parse::thread(&ad, 1001, "城市漫游", &[]).is_none());
        let res = decode::<w::Team>(&[10, 2, 10, 0, 18, 0], true, 301007).unwrap();
        assert!(res.bawu_team_info.bawu_team_list.is_empty());
        assert!(matches!(
            decode::<w::Team>(&[18, 3, 8, 147, 3], true, 301007),
            Err(TiebaError::Remote { code: 403, .. })
        ));
        assert!(decode::<w::Posts>(&[], false, 302001).is_err());
    }
    #[tokio::test]
    async fn all_guarded_writes_fail_before_http() {
        let c = RealTiebaClient::with_guard(TestWriteGuard {
            enabled: true,
            ..Default::default()
        })
        .unwrap();
        for r in [
            c.block("", -1, "", "tb.1.other", 1, "", LoopBanFlagMode::Auto)
                .await,
            c.unblock("", None, -1, 1, "tb.1.other").await,
            c.del_thread("", None, -1, 1).await,
            c.del_post("", None, -1, 1, 2).await,
            c.recover_thread("", None, -1, 1).await,
            c.recover_post("", None, -1, 1, 2).await,
            c.handle_unblock_appeals("", None, -1, &[1], true).await,
        ] {
            assert!(matches!(r, Err(TiebaError::Guard(_))))
        }
    }

    #[test]
    fn delete_ledger_scopes_by_actor_and_blocks_concurrent_or_unconfirmed_recover() {
        let guard = TestWriteGuard {
            enabled: true,
            allowed_fids: [1001].into_iter().collect(),
            allowed_targets: ["2002".to_string()].into_iter().collect(),
        };
        let key: ContentKey = (1001, 3001, Some(5001));
        let actor_a = actor_digest("fake_bduss_account_a");
        let actor_b = actor_digest("fake_bduss_account_b");
        assert_ne!(actor_a, "fake_bduss_account_a");
        assert_ne!(actor_a, actor_b);

        let mut ledger = DeleteLedger::default();
        // 未确认删除成功时禁止恢复
        assert!(ledger.begin_recover(&actor_a, key, &guard).is_err());

        ledger.record_deleted(&actor_a, key, 2002, "tb.1.test_alt".into());
        // 另一执行账号不能恢复账号 A 删除的内容
        assert!(ledger.begin_recover(&actor_b, key, &guard).is_err());

        // 账号 A 开始恢复后，并发重复恢复必须被拒绝
        assert!(ledger.begin_recover(&actor_a, key, &guard).is_ok());
        assert!(ledger.begin_recover(&actor_a, key, &guard).is_err());

        // 恢复失败回退为可重试状态
        ledger.abort_recover(&actor_a, key);
        assert!(ledger.begin_recover(&actor_a, key, &guard).is_ok());

        // 恢复成功后移除登记，后续不可再次恢复
        ledger.finish_recover(&actor_a, key);
        assert!(ledger.begin_recover(&actor_a, key, &guard).is_err());
    }

    #[test]
    fn app_read_form_is_signed_and_requires_login() {
        let form = app_form(form!["pn"=>2], "sentinel-token").unwrap();
        let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("_client_type"), Some("2"));
        assert_eq!(get("_client_version"), Some(LEGACY));
        assert_eq!(get("BDUSS"), Some("sentinel-token"));
        assert_eq!(get("pn"), Some("2"));
        assert_eq!(sign_app(form.clone()), form);
        assert!(app_form(vec![], "").is_err());
        assert!(app_form(vec![], "bad;token").is_err());
    }

    #[test]
    fn message_unread_keeps_private_count_unknown() {
        let v = json!({"error_code":"0","message":{"replyme":"3","atme":1,"fans":"2"}});
        let s = parse::message_unread(&v).unwrap();
        assert_eq!((s.reply_me, s.at_me, s.agree, s.fans, s.total), (3, 1, 0, 2, 6));
        assert_eq!(s.private_msg, None);
        let v = json!({"message":{"pletter":"0"}});
        assert_eq!(parse::message_unread(&v).unwrap().private_msg, Some(0));
        // 空响应不能冒充「没有未读」
        assert!(parse::message_unread(&Value::Null).is_err());
        assert!(parse::message_unread(&json!({"error_code":0})).is_err());
    }

    #[test]
    fn message_pages_parse_tolerantly_without_guessing_floor() {
        let v = json!({
            "reply_list": [
                {"thread_id":"3001","post_id":30012,"forum_id":"1001","fname":"城市漫游",
                 "title":"雨后的老街","content":"图二真好看","quote_content":"原文","is_floor":"1",
                 "time":"1790003121",
                 "replyer":{"name":"luna","name_show":"","portrait":"tb.1.luna?t=1"}},
                {"thread_id":"","post_id":"","content":"","replyer":{}},
                {"thread_id":"","post_id":"","content":"原帖已不可见的回复","replyer":{"name_show":"叶子"}}
            ],
            "page": {"has_more":"1"}
        });
        let page = parse::message_page(&v, "reply", 1).unwrap();
        assert!(page.has_more);
        assert!(page.fetched_at > 0);
        assert_eq!(page.items.len(), 2);
        let first = &page.items[0];
        assert_eq!(first.author_name, "luna");
        assert_eq!(first.author_portrait, "tb.1.luna");
        assert_eq!(first.floor, None);
        assert!(first.is_floor);
        assert_eq!(first.created_at, 1_790_003_121);
        assert_eq!(page.items[1].thread_id, 0);
        let empty = parse::message_page(&json!({"at_list":"","page":{"has_more":0}}), "at", 1);
        assert!(empty.unwrap().items.is_empty());
        assert!(parse::message_page(&Value::Null, "at", 1).is_err());
    }

    #[test]
    fn failed_moderator_lookup_is_never_reported_as_not_moderator() {
        // 以离线方式构造失败：真实网关用 role_check 汇总同一判断
        let failed = ModeratorCheck::Failed(TiebaError::Network("连接超时"));
        assert_eq!(failed.confirmed_role(), None);
        assert_eq!(
            ModeratorCheck::Confirmed(BawuRole::None).confirmed_role(),
            Some(BawuRole::None)
        );
    }

    #[test]
    fn decode_web_text_handles_gbk_gb18030_utf8_and_truncated_bytes() {
        let sample = "<table><tr><td>吧务删帖</td><td>小吧主测试</td></tr></table>";
        let (gbk_bytes, _, _) = encoding_rs::GB18030.encode(sample);
        // 带 charset=gbk 头
        assert_eq!(
            decode_web_text(&gbk_bytes, Some("text/html; charset=gbk")).unwrap(),
            sample
        );
        // 带 charset=gb2312 头
        assert_eq!(
            decode_web_text(&gbk_bytes, Some("text/html; charset=\"GB2312\"")).unwrap(),
            sample
        );
        // 无 charset 头回退 GB18030
        assert_eq!(decode_web_text(&gbk_bytes, None).unwrap(), sample);
        // UTF-8 零拷贝路径
        assert_eq!(
            decode_web_text(sample.as_bytes(), Some("text/html; charset=utf-8")).unwrap(),
            sample
        );
        assert_eq!(decode_web_text(sample.as_bytes(), None).unwrap(), sample);
        // GB18030 截断残字节：不 panic、不泄漏原始 HTML
        let truncated = &gbk_bytes[..gbk_bytes.len() - 1];
        let decoded = decode_web_text(truncated, Some("text/html; charset=gb18030")).unwrap();
        assert!(decoded.contains("吧务删帖"));
        // 明确声称 UTF-8 但给了非法字节：返回不含 HTML 片段的协议错误
        let err = decode_web_text(&gbk_bytes, Some("text/html; charset=utf-8")).unwrap_err();
        assert!(!err.to_string().contains("<table"));
    }

    #[tokio::test]
    async fn interactive_reads_never_wait_for_exhausted_total_quota() -> Result<()> {
        let client = RealTiebaClient::with_guard(TestWriteGuard::default())?;
        while client.reads_total.check().is_ok() {}
        tokio::time::timeout(
            Duration::from_millis(20),
            with_read_lane(ReadLane::Interactive, client.wait_read_n(30)),
        )
        .await
        .expect("交互通道不应被总额度拖慢");

        while client.reads_total.check().is_ok() {}
        let started = Instant::now();
        with_background_read_lane(client.wait_read_n(4)).await;
        assert!(
            started.elapsed() >= Duration::from_millis(60),
            "后台通道必须继续受总额度约束"
        );
        Ok(())
    }

    /// 手动核对真实接口（匿名只读）：`cargo test -p tieba-prime-tieba live_hot_topics -- --ignored`
    #[tokio::test]
    #[ignore = "需要访问外网"]
    async fn live_hot_topics_and_detail_are_populated() -> Result<()> {
        let client = RealTiebaClient::with_guard(TestWriteGuard::default())?;
        let topics = client.get_hot_topics(None).await?;
        assert!(topics.len() >= 10);
        assert!(topics.windows(2).all(|w| w[0].rank <= w[1].rank));
        for topic in topics.iter().take(3) {
            let started = Instant::now();
            let detail = client
                .get_hot_topic_detail(&topic.topic_name, Some(topic.topic_id), 1, None)
                .await?;
            println!(
                "{} 帖 / {} 吧，耗时 {:?}",
                detail.threads.len(),
                detail.related_forums.len(),
                started.elapsed()
            );
            assert_eq!(detail.topic.topic_id, topic.topic_id);
            assert!(!detail.threads.is_empty());
            assert!(!detail.related_forums.is_empty());
        }
        Ok(())
    }

    #[tokio::test]
    async fn forum_name_cache_serves_seeded_entries_without_network() -> Result<()> {
        let c = RealTiebaClient::new()?;
        c.seed_forum_name_cache(424242, "测试缓存吧");
        assert_eq!(c.forum_name(424242).await?, "测试缓存吧");
        Ok(())
    }

    #[test]
    fn svip_detection_covers_real_baidu_and_legacy_signals() {
        let now = 1_760_000_000_i64;
        // 真实百度线上返回：无 v_type / is_svip，仅 v_status="3" + 未来 e_time + 皇冠图标
        assert!(svip_at(
            &serde_json::json!({
                "vipInfo": {
                    "v_status": "3",
                    "e_time": "2099999999",
                    "n_score": 7800,
                    "icon_url": "https://tb2.bdstatic.com/tb/static-common/img/icon_crown_year_v2.png"
                }
            }),
            now
        ));
        // 扁平结构与 vip / user_info.vip 变体
        assert!(svip_at(
            &serde_json::json!({
                "v_status": "3",
                "e_time": "2099999999",
                "icon_url": "https://example.invalid/icon_crown_year_v2.png"
            }),
            now
        ));
        assert!(svip_at(
            &serde_json::json!({ "vip": { "v_status": 3, "end_time": 2_099_999_999_i64 } }),
            now
        ));
        assert!(svip_at(
            &serde_json::json!({ "user_info": { "vipInfo": { "v_type": 3, "expire_time": "2099999999" } } }),
            now
        ));
        // 已过期一律判定为非 SVIP
        assert!(!svip_at(
            &serde_json::json!({
                "v_status": "3",
                "e_time": "1600000000",
                "icon_url": "https://example.invalid/icon_crown_year_v2.png"
            }),
            now
        ));
        assert!(!svip_at(
            &serde_json::json!({
                "vipInfo": {
                    "v_status": "3",
                    "e_time": "1600000000",
                    "v_type": 2,
                    "is_svip": 1
                }
            }),
            now
        ));
        assert!(!svip_at(
            &serde_json::json!({ "vipInfo": { "is_svip": true, "end_time": now } }),
            now
        ));
        // 旧版与多种布尔/字符串标记
        assert!(svip_at(&serde_json::json!({ "vipInfo": { "v_type": 2 } }), now));
        assert!(svip_at(&serde_json::json!({ "is_svip": 1 }), now));
        assert!(svip_at(&serde_json::json!({ "is_svip": "1" }), now));
        assert!(svip_at(&serde_json::json!({ "is_super_vip": "true" }), now));
        assert!(svip_at(&serde_json::json!({ "super_vip": true }), now));
        // v_status=1 且图标/名称含皇冠/年费/super/svip
        assert!(svip_at(
            &serde_json::json!({
                "vipInfo": {
                    "v_status": "1",
                    "e_time": "2099999999",
                    "icon_url": "https://example.invalid/icon_crown_year.png"
                }
            }),
            now
        ));
        assert!(svip_at(
            &serde_json::json!({
                "vipInfo": { "v_status": 1, "vip_name": "SVIP年费" }
            }),
            now
        ));
        // 普通用户与空对象
        assert!(!svip_at(&serde_json::json!({ "vipInfo": { "v_status": "0" } }), now));
        assert!(!svip_at(
            &serde_json::json!({
                "vipInfo": {
                    "v_status": "1",
                    "e_time": "2099999999",
                    "icon_url": "https://example.invalid/icon_member_normal.png"
                }
            }),
            now
        ));
        assert!(!svip_at(&serde_json::json!({}), now));
    }

    #[test]
    fn checked_block_response_surfaces_svip_limit_error_only_above_10_days() {
        let err = checked_block_response(
            serde_json::json!({
                "error_code": "2280019",
                "error_msg": "仅超级会员可封禁30天以上"
            }),
            30,
        )
        .unwrap_err();
        assert!(err.to_string().contains("需有效贴吧超级会员"));
        // 10 天以内或登录失效错误码保持原有错误映射，避免误降级
        let auth_err = checked_block_response(
            serde_json::json!({
                "error_code": "1",
                "error_msg": "用户未登录"
            }),
            30,
        )
        .unwrap_err();
        assert!(auth_err.is_auth_expired());
        let short_err = checked_block_response(
            serde_json::json!({
                "error_code": "2280019",
                "error_msg": "仅超级会员可封禁30天以上"
            }),
            10,
        )
        .unwrap_err();
        assert!(!short_err.to_string().contains("需有效贴吧超级会员"));
    }

    #[test]
    fn parse_private_contacts_extracts_fields_and_pagination() {
        let raw = serde_json::json!({
            "errno": 0,
            "data": {
                "pageSize": 2,
                "contacts": [
                    {
                        "uid": 4986117562i64,
                        "uname": "demo_a",
                        "show_nickname": "昵称甲",
                        "portrait": "tb.1.abc",
                        "unread": 3,
                        "lastMsgId": 359943136077i64,
                        "lastReadMsgId": 359943136050i64
                    },
                    {
                        "uid": 5000000001i64,
                        "uname": "demo_b",
                        "portrait": "tb.1.def",
                        "unread": 0,
                        "lastMsgId": 359943135000i64,
                        "lastReadMsgId": 359943135000i64
                    }
                ]
            }
        });
        let res = parse_private_contacts(&raw, 3, 0).unwrap();
        assert_eq!(res.contacts.len(), 2);
        assert_eq!(res.total_unread, 3);
        assert!(res.has_more);
        assert_eq!(res.next_offset, 2);
        assert_eq!(res.contacts[0].nick_name, "昵称甲");
        assert_eq!(res.contacts[1].nick_name, "demo_b");
        assert_eq!(res.contacts[0].avatar_url, "https://himg.bdimg.com/sys/portrait/item/tb.1.abc");
    }

    #[test]
    fn parse_private_messages_sorts_normalizes_and_handles_media() {
        let raw = serde_json::json!({
            "errno": 0,
            "data": [
                {
                    "msgId": 200,
                    "fromUid": 1,
                    "isCurrentUser": true,
                    "msgType": 1,
                    "content": "后发的消息",
                    "createTime": 1700000200000i64
                },
                {
                    "msgId": 100,
                    "fromUid": 2,
                    "isCurrentUser": 0,
                    "msgType": 2,
                    "content": "{\"url\":\"https://imgsrc.baidu.com/a.jpg\"}",
                    "createTime": 1700000100i64
                },
                {
                    "msgId": 150,
                    "fromUid": 2,
                    "isCurrentUser": false,
                    "msgType": 3,
                    "content": "",
                    "createTime": 1700000150i64
                }
            ]
        });
        let res = parse_private_messages(2, &raw).unwrap();
        assert_eq!(res.messages.len(), 3);
        assert_eq!(res.messages[0].msg_id, 100);
        assert_eq!(res.messages[0].content, "[图片]");
        assert_eq!(
            res.messages[0].image_url.as_deref(),
            Some("https://imgsrc.baidu.com/a.jpg")
        );
        assert!(!res.messages[0].is_self);
        assert_eq!(res.messages[1].msg_id, 150);
        assert_eq!(res.messages[1].content, "[语音]");
        assert_eq!(res.messages[2].msg_id, 200);
        assert!(res.messages[2].is_self);
        assert_eq!(res.messages[2].created_at, 1700000200);
        assert_eq!(res.next_cursor, 100);
        assert!(!res.has_more);
    }

    #[test]
    fn private_limited_response_sets_friendly_notice() {
        let res = private_limited_response(12345);
        assert_eq!(res.chat_uid, 12345);
        assert!(res.messages.is_empty());
        assert!(!res.has_more);
        assert_eq!(res.next_cursor, 0);
        assert!(res.limited_notice.is_some());
    }

    #[test]
    fn pm_cookie_header_rejects_control_chars_and_marks_sensitive() {
        assert!(pm_cookie_header("", None).is_err());
        assert!(pm_cookie_header("abc\r\nX-Injected: 1", None).is_err());
        assert!(pm_cookie_header("abc\0def", None).is_err());
        assert!(pm_cookie_header("abc;STOKEN=evil", None).is_err());
        assert!(pm_cookie_header("valid_bduss", Some("bad\nstoken")).is_err());
        assert!(pm_cookie_header("valid_bduss", Some("bad\rstoken")).is_err());
        assert!(pm_cookie_header("valid_bduss", Some("bad\0stoken")).is_err());

        let hdr = pm_cookie_header("valid_bduss", Some("valid_stoken")).unwrap();
        assert!(hdr.is_sensitive());
        assert_eq!(hdr.to_str().unwrap(), "BDUSS=valid_bduss; STOKEN=valid_stoken");

        let hdr_no_st = pm_cookie_header("valid_bduss", Some("")).unwrap();
        assert!(hdr_no_st.is_sensitive());
        assert_eq!(hdr_no_st.to_str().unwrap(), "BDUSS=valid_bduss");
    }

    #[test]
    fn pm_http_client_initializes_and_status_check_rejects_non_2xx() {
        assert!(pm_http_client().is_ok());
        assert!(check_pm_http_status(reqwest::StatusCode::OK, "私信测试").is_ok());
        assert!(check_pm_http_status(reqwest::StatusCode::FOUND, "私信测试").is_err());
        assert!(check_pm_http_status(reqwest::StatusCode::UNAUTHORIZED, "私信测试").is_err());
        assert!(check_pm_http_status(reqwest::StatusCode::FORBIDDEN, "私信测试").is_err());
        assert!(check_pm_http_status(reqwest::StatusCode::INTERNAL_SERVER_ERROR, "私信测试").is_err());
    }

    #[tokio::test]
    async fn round9_guarded_writes_reject_before_http() {
        let client = RealTiebaClient::with_guard(TestWriteGuard {
            enabled: true,
            allowed_fids: [1001].into_iter().collect(),
            allowed_targets: ["4986117562".to_string()].into_iter().collect(),
        })
        .unwrap();

        // msign_forums: 含任意越界 fid 必须立即拒绝
        assert!(matches!(
            client.msign_forums(&[1001, 9999], "fake", None).await,
            Err(TiebaError::Guard(_))
        ));
        assert!(matches!(
            client.msign_forums(&[9999], "fake", None).await,
            Err(TiebaError::Guard(_))
        ));

        // send_private_message: 空内容 / 超长内容 / 越界目标均在发包前被拒绝
        assert!(matches!(
            client.send_private_message("fake", None, 4986117562, "   ").await,
            Err(TiebaError::Invalid(_))
        ));
        let overlong = "a".repeat(1001);
        assert!(matches!(
            client.send_private_message("fake", None, 4986117562, &overlong).await,
            Err(TiebaError::Invalid(_))
        ));
        assert!(matches!(
            client.send_private_message("fake", None, 8888888888, "你好").await,
            Err(TiebaError::Guard(_))
        ));

        // R8-P2-05: 含控制字符的 Cookie 必须在发包前被拒绝
        assert!(matches!(
            client.get_private_contacts("bad\r\nbduss", None, 0).await,
            Err(TiebaError::Invalid(_))
        ));
        assert!(matches!(
            client
                .get_private_messages("good", Some("bad\nstoken"), 1, 2, 100)
                .await,
            Err(TiebaError::Invalid(_))
        ));
    }

    #[test]
    fn parse_private_messages_supports_record_msglist_and_empty_history() {
        let via_record = serde_json::json!({
            "errno": 0,
            "data": {
                "record": [
                    {
                        "msg_id": 501,
                        "from_uid": 2,
                        "is_self": false,
                        "msg_type": 1,
                        "content": "来自 record",
                        "create_time": 1700000501
                    }
                ]
            }
        });
        let r1 = parse_private_messages(2, &via_record).unwrap();
        assert_eq!(r1.messages.len(), 1);
        assert_eq!(r1.messages[0].msg_id, 501);
        assert_eq!(r1.messages[0].content, "来自 record");
        assert!(r1.limited_notice.is_none());

        let via_msg_list = serde_json::json!({
            "errno": 0,
            "data": {
                "msgList": [
                    {
                        "msgId": 601,
                        "fromUid": 1,
                        "isCurrentUser": true,
                        "msgType": 1,
                        "content": "来自 msgList",
                        "createTime": 1700000601
                    }
                ]
            }
        });
        let r2 = parse_private_messages(2, &via_msg_list).unwrap();
        assert_eq!(r2.messages.len(), 1);
        assert_eq!(r2.messages[0].msg_id, 601);
        assert!(r2.messages[0].is_self);

        let empty_ok = serde_json::json!({
            "errno": 0,
            "data": {
                "record": []
            }
        });
        let r3 = parse_private_messages(2, &empty_ok).unwrap();
        assert!(r3.messages.is_empty());
        assert!(r3.limited_notice.is_none());
    }

    #[test]
    fn combine_private_histories_merges_and_falls_back() {
        let im_msg = PrivateMessageItem {
            msg_id: 200,
            from_uid: 2,
            is_self: false,
            msg_type: 1,
            kind: tieba_prime_domain::PrivateMessageKind::Text,
            content: "对方 App 消息".into(),
            image_url: None,
            media: None,
            created_at: 200,
        };
        let web_msg = PrivateMessageItem {
            msg_id: 199,
            from_uid: 1,
            is_self: true,
            msg_type: 1,
            kind: tieba_prime_domain::PrivateMessageKind::Text,
            content: "自己网页消息".into(),
            image_url: None,
            media: None,
            created_at: 199,
        };
        let im = PrivateMessageHistoryResponse {
            chat_uid: 2,
            messages: vec![im_msg.clone()],
            has_more: false,
            next_cursor: 200,
            limited_notice: None,
        };
        let web = PrivateMessageHistoryResponse {
            chat_uid: 2,
            messages: vec![web_msg, im_msg],
            has_more: true,
            next_cursor: 199,
            limited_notice: None,
        };
        let merged = combine_private_histories(2, Some(im.clone()), Ok(web)).unwrap();
        assert_eq!(merged.messages.len(), 2);
        assert_eq!(merged.messages[0].msg_id, 199);
        assert_eq!(merged.messages[1].msg_id, 200);
        assert_eq!(merged.next_cursor, 199);
        assert!(merged.has_more);
        assert!(merged.limited_notice.is_none());

        // 主通道成功 + 回退通道失败 -> 保留主通道结果
        let im_only = combine_private_histories(2, Some(im), Err(TiebaError::Network("网页不可用"))).unwrap();
        assert_eq!(im_only.messages.len(), 1);
        assert_eq!(im_only.messages[0].content, "对方 App 消息");

        // 主通道返回空数组 + 回退通道失败 -> 返回真实错误，禁止静默返空
        let im_empty_web_err = combine_private_histories(
            2,
            Some(PrivateMessageHistoryResponse {
                chat_uid: 2,
                messages: vec![],
                has_more: false,
                next_cursor: 0,
                limited_notice: None,
            }),
            Err(TiebaError::Network("网页不可用")),
        );
        assert!(matches!(im_empty_web_err, Err(TiebaError::Network("网页不可用"))));

        // 主通道失败 + 回退通道空历史 -> 返回空历史而非报错
        let empty_web = combine_private_histories(
            2,
            None,
            Ok(PrivateMessageHistoryResponse {
                chat_uid: 2,
                messages: vec![],
                has_more: false,
                next_cursor: 0,
                limited_notice: None,
            }),
        )
        .unwrap();
        assert!(empty_web.messages.is_empty());
        assert!(empty_web.limited_notice.is_none());

        // 双通道皆失败 -> 返回真实错误，禁止静默返空
        let both_failed = combine_private_histories(2, None, Err(TiebaError::Network("网页不可用")));
        assert!(matches!(both_failed, Err(TiebaError::Network("网页不可用"))));
    }

    #[test]
    fn extract_contact_last_msg_id_finds_matching_uid() {
        let contacts = serde_json::json!({
            "errno": 0,
            "data": {
                "contacts": [
                    {"uid": 100, "lastMsgId": 555},
                    {"uid": 200, "lastMsgId": 888}
                ]
            }
        });
        assert_eq!(extract_contact_last_msg_id(&contacts, 200), Some(888));
        assert_eq!(extract_contact_last_msg_id(&contacts, 999), None);
    }

    #[test]
    fn thread_good_and_top_request_protocols_match_tieba_endpoints() {
        fn get<'a>(form: &'a Form, key: &str) -> Option<&'a str> {
            form.iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        }

        // 加精
        let (good_path, good_form) =
            build_thread_good_request(1001, "测试吧", 9001, "tbs_abc", true);
        assert_eq!(good_path, "/c/c/bawu/commitgood");
        assert_eq!(get(&good_form, "ntn"), Some("set"));
        assert_eq!(get(&good_form, "cid"), Some("0"));
        assert_eq!(get(&good_form, "fid"), Some("1001"));
        assert_eq!(get(&good_form, "word"), Some("测试吧"));
        assert_eq!(get(&good_form, "z"), Some("9001"));
        assert_eq!(get(&good_form, "tbs"), Some("tbs_abc"));

        // 取消加精：必须请求 /c/c/bawu/commitgood + ntn=ungood（绝不是只读 goodlist）
        let (ungood_path, ungood_form) =
            build_thread_good_request(1001, "测试吧", 9001, "tbs_abc", false);
        assert_eq!(ungood_path, "/c/c/bawu/commitgood");
        assert_eq!(get(&ungood_form, "ntn"), Some("ungood"));
        assert_eq!(get(&ungood_form, "fid"), Some("1001"));
        assert_eq!(get(&ungood_form, "word"), Some("测试吧"));
        assert_eq!(get(&ungood_form, "z"), Some("9001"));
        assert_eq!(get(&ungood_form, "tbs"), Some("tbs_abc"));
        assert_eq!(get(&ungood_form, "cid"), None);

        // 置顶
        let (top_path, top_form) =
            build_thread_top_request(1001, "测试吧", 9001, "tbs_abc", true);
        assert_eq!(top_path, "/c/c/bawu/settop");
        assert_eq!(get(&top_form, "ntn"), Some("set"));
        assert_eq!(get(&top_form, "fid"), Some("1001"));
        assert_eq!(get(&top_form, "word"), Some("测试吧"));
        assert_eq!(get(&top_form, "z"), Some("9001"));
        assert_eq!(get(&top_form, "tbs"), Some("tbs_abc"));

        // 取消置顶：/c/c/bawu/deltop 严禁携带 ntn=set
        let (untop_path, untop_form) =
            build_thread_top_request(1001, "测试吧", 9001, "tbs_abc", false);
        assert_eq!(untop_path, "/c/c/bawu/deltop");
        assert_eq!(get(&untop_form, "ntn"), None);
        assert_eq!(get(&untop_form, "fid"), Some("1001"));
        assert_eq!(get(&untop_form, "word"), Some("测试吧"));
        assert_eq!(get(&untop_form, "z"), Some("9001"));
        assert_eq!(get(&untop_form, "tbs"), Some("tbs_abc"));
    }

    #[test]
    fn keyword_history_query_normalizes_days_clamps_type_and_repeats_keywords() {
        use crate::client::keywords::{
            build_keyword_results_query, normalize_keyword_history_days,
        };
        for valid in [3, 7, 30, 90, 180, 365] {
            assert_eq!(normalize_keyword_history_days(Some(valid)), valid);
        }
        assert_eq!(normalize_keyword_history_days(None), 7);
        assert_eq!(normalize_keyword_history_days(Some(14)), 7);
        assert_eq!(normalize_keyword_history_days(Some(999)), 7);

        let kws = vec![" 广告 ".to_string(), "不选择".to_string(), "广告".to_string(), "代练".to_string()];
        let q = build_keyword_results_query(123, 2, 20, 2, &kws, true, Some(30));
        let get = |k: &str| q.iter().find(|(qk, _)| qk == k).map(|(_, v)| v.as_str());
        assert_eq!(get("forum_id"), Some("123"));
        assert_eq!(get("pn"), Some("2"));
        assert_eq!(get("rn"), Some("20"));
        assert_eq!(get("type"), Some("0"));
        assert_eq!(get("time"), Some("30"));
        let sent_kws: Vec<&str> = q
            .iter()
            .filter(|(k, _)| k == "keywords[]")
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(sent_kws, vec!["广告", "代练"]);

        let q_pending = build_keyword_results_query(123, 1, 20, 2, &kws, false, Some(30));
        assert_eq!(
            q_pending.iter().find(|(k, _)| k == "type").map(|(_, v)| v.as_str()),
            Some("2")
        );
        assert!(q_pending.iter().all(|(k, _)| k != "time"));
    }
