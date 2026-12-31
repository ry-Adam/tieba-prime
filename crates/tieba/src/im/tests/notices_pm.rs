use super::*;
use crate::im::transport::next_record_id;
use tokio::net::TcpListener;
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};


#[test]
fn official_notices_parse_json_cards_plain_text_and_classify() {
    let now_ts = Utc::now().timestamp() as i32;
    let res = GetGroupMsgRes {
        error: Some(ImErrorProto {
            errorno: 0,
            errmsg: String::new(),
        }),
        data: Some(GetGroupMsgResData {
            group_info: vec![
                // 私信组应被忽略
                GroupMsgBlock {
                    group_info: Some(ImGroupInfo {
                        group_id: 1,
                        group_type: GROUP_TYPE_PRIVATE_MSG,
                        last_msg_id: 10,
                    }),
                    msg_list: vec![ImMsgInfo {
                        msg_id: 10,
                        msg_type: 1,
                        user_info: None,
                        content: "普通私信内容".into(),
                        create_time: now_ts,
                        to_user_info: None,
                    }],
                },
                // 官方通知组：包含 JSON 卡片和纯文本
                GroupMsgBlock {
                    group_info: Some(ImGroupInfo {
                        group_id: 2001,
                        group_type: 8,
                        last_msg_id: 104,
                    }),
                    msg_list: vec![
                        ImMsgInfo {
                            msg_id: 101,
                            msg_type: 1,
                            user_info: None,
                            content: serde_json::json!({
                                "title": "吧主关键词提醒",
                                "desc": "您在示例讨论吧有一条含有关键词内容待处理",
                                "forum_name": "示例讨论",
                                "fid": "1001",
                                "tid": 88001,
                                "pic": "https://tiebapic.baidu.com/card.jpg",
                                "link": "https://tieba.baidu.com/p/88001",
                                "unread": 1
                            })
                            .to_string(),
                            create_time: now_ts - 60,
                                to_user_info: None,
                        },
                        ImMsgInfo {
                            msg_id: 102,
                            msg_type: 1,
                            user_info: None,
                            content: serde_json::json!({
                                "title": "吧广播：周末活动开启",
                                "text": "欢迎吧友参与本周图文征集",
                                "fname": "摄影",
                                "cover": "https://tiebapic.baidu.com/bcast.jpg",
                                "url": "https://tieba.baidu.com/f?kw=摄影",
                                "is_read": 0
                            })
                            .to_string(),
                            create_time: now_ts - 120,
                                to_user_info: None,
                        },
                        ImMsgInfo {
                            msg_id: 103,
                            msg_type: 1,
                            user_info: None,
                            content: "站务消息：贴吧社区公约已更新，请注意遵守发帖规范。".into(),
                            create_time: now_ts - 180,
                            to_user_info: None,
                        },
                        ImMsgInfo {
                            msg_id: 104,
                            msg_type: 1,
                            user_info: None,
                            content: serde_json::json!({
                                "title": "系统消息",
                                "content": "您的账号安全保护已开启"
                            })
                            .to_string(),
                            create_time: now_ts - 10,
                                to_user_info: None,
                        },
                    ],
                },
            ],
        }),
    };

    let mut meta = HashMap::new();
    meta.insert(
        2001,
        OfficialGroupMeta {
            group_id: 2001,
            group_type: 8,
            last_msg_id: 104,
        },
    );
    let parsed = parse_official_notices_res(&res.encode_to_vec(), &meta).unwrap();
    assert_eq!(parsed.len(), 4);

    let bazhu = parsed.iter().find(|n| n.category == "bazhu").unwrap();
    assert_eq!(bazhu.forum_name, "示例讨论");
    assert_eq!(bazhu.fid, 1001);
    assert_eq!(bazhu.tid, 88001);
    assert_eq!(bazhu.cover_url, "https://tiebapic.baidu.com/card.jpg");
    assert_eq!(bazhu.link_url, "https://tieba.baidu.com/p/88001");
    assert!(bazhu.unread);

    let broadcast = parsed.iter().find(|n| n.category == "broadcast").unwrap();
    assert_eq!(broadcast.forum_name, "摄影");
    assert_eq!(broadcast.cover_url, "https://tiebapic.baidu.com/bcast.jpg");
    assert!(broadcast.unread);

    let station = parsed.iter().find(|n| n.category == "station").unwrap();
    assert_eq!(station.title, "站务消息");
    assert!(!station.unread);

    let system = parsed.iter().find(|n| n.category == "system").unwrap();
    assert_eq!(system.title, "系统消息");
    assert!(system.unread);

    let page = build_official_notices_page(parsed);
    assert_eq!(page.unread_bazhu, 1);
    assert_eq!(page.unread_broadcast, 1);
    assert_eq!(page.unread_station, 0);
    assert_eq!(page.unread_system, 1);
}

#[test]
fn official_notices_parse_real_json_array_bazhu_keyword_and_skip_badge_sync() {
    let now_ts = Utc::now().timestamp() as i32;
    let res = GetGroupMsgRes {
        error: Some(ImErrorProto {
            errorno: 0,
            errmsg: String::new(),
        }),
        data: Some(GetGroupMsgResData {
            group_info: vec![
                // group_id=9 / msg_type=10 红点心跳包必须被过滤
                GroupMsgBlock {
                    group_info: Some(ImGroupInfo {
                        group_id: 9,
                        group_type: 8,
                        last_msg_id: 0,
                    }),
                    msg_list: vec![ImMsgInfo {
                        msg_id: 0,
                        msg_type: MSG_TYPE_BADGE_SYNC,
                        user_info: None,
                        content: serde_json::json!({
                            "fans": 0,
                            "replyme": 0,
                            "atme": 0,
                            "zan": 0
                        })
                        .to_string(),
                        create_time: now_ts,
                            to_user_info: None,
                    }],
                },
                // 真实贴吧精选群（group_type=30）JSON 数组卡片
                GroupMsgBlock {
                    group_info: Some(ImGroupInfo {
                        group_id: 100001,
                        group_type: 30,
                        last_msg_id: 388520355910,
                    }),
                    msg_list: vec![
                        ImMsgInfo {
                            msg_id: 388475408592,
                            msg_type: 7,
                            user_info: Some(ImUserInfo {
                                user_id: 5044059141,
                                user_name: "吧主通知".into(),
                                portrait: String::new(),
                            }),
                            content: serde_json::json!([{
                                "isShow": "1",
                                "service_id": "72",
                                "src": "https://tieba-ares.cdn.bcebos.com/mis/example/icon.png",
                                "task_id": "000000",
                                "text": "您在示例测试吧有12条含有关键词内容待处理, 点击查看详情并处理~",
                                "title": "您有12条吧内关键词识别结果待处理",
                                "url": "https://tieba.baidu.com/mo/q/wise-bawu-core/bazhu-identify-results?customfullscreen=1&nonavigationbar=1&forum_id=123456"
                            }])
                            .to_string(),
                            create_time: now_ts - 600,
                                to_user_info: None,
                        },
                        ImMsgInfo {
                            msg_id: 388489485205,
                            msg_type: 7,
                            user_info: Some(ImUserInfo {
                                user_id: 5044059141,
                                user_name: "吧主通知".into(),
                                portrait: String::new(),
                            }),
                            content: serde_json::json!([{
                                "isShow": "1",
                                "service_id": "71",
                                "src": "https://tieba-ares.cdn.bcebos.com/mis/example/icon.png",
                                "task_id": "000000",
                                "text": "您在示例测试吧有一条含有关键词内容待处理, 点击查看详情并处理~",
                                "title": "您有一条吧内关键词识别结果待处理",
                                "url": "https://tieba.baidu.com/mo/q/wise-bawu-core/bazhu-identify-results?customfullscreen=1&nonavigationbar=1&forum_id=123456"
                            }])
                            .to_string(),
                            create_time: now_ts - 120,
                                to_user_info: None,
                        },
                        ImMsgInfo {
                            msg_id: 388520355910,
                            msg_type: 7,
                            user_info: Some(ImUserInfo {
                                user_id: 10002,
                                user_name: "官方活动号".into(),
                                portrait: String::new(),
                            }),
                            content: serde_json::json!([{
                                "isShow": "1",
                                "service_id": "97",
                                "src": "https://pushmis.bj.bcebos.com/push/example.png",
                                "task_id": "205223",
                                "text": "带话题参与新年活动",
                                "title": "新年活动通知",
                                "url": "https://tieba.baidu.com/p/99887766"
                            }])
                            .to_string(),
                            create_time: now_ts - 30,
                                to_user_info: None,
                        },
                    ],
                },
            ],
        }),
    };

    let mut meta = HashMap::new();
    meta.insert(
        100001,
        OfficialGroupMeta {
            group_id: 100001,
            group_type: 30,
            last_msg_id: 388520355910,
        },
    );
    let parsed = parse_official_notices_res(&res.encode_to_vec(), &meta).unwrap();
    assert_eq!(parsed.len(), 3);

    // 按时间倒序排列
    assert_eq!(parsed[0].category, "system");
    assert_eq!(parsed[0].tid, 99887766);
    assert_eq!(
        parsed[0].cover_url,
        "https://pushmis.bj.bcebos.com/push/example.png"
    );

    let bazhu_items: Vec<&OfficialNoticeItem> =
        parsed.iter().filter(|n| n.category == "bazhu").collect();
    assert_eq!(bazhu_items.len(), 2);
    assert_eq!(bazhu_items[0].title, "您有一条吧内关键词识别结果待处理");
    assert_eq!(bazhu_items[0].forum_name, "示例测试");
    assert_eq!(bazhu_items[0].fid, 123456);
    assert_eq!(
        bazhu_items[0].cover_url,
        "https://tieba-ares.cdn.bcebos.com/mis/example/icon.png"
    );
    assert!(
        bazhu_items[0]
            .link_url
            .contains("bazhu-identify-results")
    );
    assert_eq!(bazhu_items[1].title, "您有12条吧内关键词识别结果待处理");
}

#[tokio::test]
async fn official_notices_per_group_fallback_retries_only_missing_non_newpush_group() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("ws://{addr}");
    let now_ts = Utc::now().timestamp() as i32;

    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = accept_hdr_async(stream, |req: &Request, mut resp: Response| {
            let proto = req
                .headers()
                .get("Sec-WebSocket-Protocol")
                .and_then(|v| v.to_str().ok());
            assert_eq!(proto, Some(IM_SUBPROTOCOL_HEADER));
            resp.headers_mut().insert(
                "Sec-WebSocket-Protocol",
                HeaderValue::from_static(IM_SUBPROTOCOL_HEADER),
            );
            Ok(resp)
        })
        .await
        .unwrap();

        // 1) UpdateClientInfo
        let Some(Ok(WsMessage::Binary(hs_frame))) = ws.next().await else {
            panic!("missing handshake");
        };
        let (cmd, req_id, body) = unpack_frame(&hs_frame, None).unwrap();
        assert_eq!(cmd, CMD_UPDATE_CLIENT_INFO);
        let req = UpdateClientInfoReq::decode(body.as_slice()).unwrap();
        let key = derive_aes_key(&req.data.unwrap().secret_key);
        let hs_res = UpdateClientInfoRes {
            error: Some(ImErrorProto {
                errorno: 0,
                errmsg: String::new(),
            }),
            data: Some(UpdateClientInfoResData {
                group_info: vec![
                    ImGroupInfo {
                        group_id: 3001,
                        group_type: 1,
                        last_msg_id: 500,
                    },
                    ImGroupInfo {
                        group_id: 3002,
                        group_type: 8,
                        last_msg_id: 900,
                    },
                    ImGroupInfo {
                        group_id: 200_000_001_082,
                        group_type: 30,
                        last_msg_id: 999_999,
                    },
                ],
                user_info: Some(ImUserInfo {
                    user_id: 111,
                    user_name: "self".into(),
                    portrait: String::new(),
                }),
                is_user_available: 111,
            }),
        }
        .encode_to_vec();
        let out = pack_frame(CMD_UPDATE_CLIENT_INFO, req_id, &hs_res, None, false).unwrap();
        ws.send(WsMessage::Binary(out.into())).await.unwrap();

        // 2) First GetGroupMsg: returns only group 3001 (simulating 3002 returning empty)
        let Some(Ok(WsMessage::Binary(f1))) = ws.next().await else {
            panic!("missing first get_group_msg");
        };
        let (c1, r1, b1) = unpack_frame(&f1, Some(&key)).unwrap();
        assert_eq!(c1, CMD_GET_GROUP_MSG);
        let g1 = GetGroupMsgReq::decode(b1.as_slice()).unwrap();
        assert_eq!(g1.data.unwrap().group_mids.len(), 3);
        let res1 = GetGroupMsgRes {
            error: Some(ImErrorProto {
                errorno: 0,
                errmsg: String::new(),
            }),
            data: Some(GetGroupMsgResData {
                group_info: vec![GroupMsgBlock {
                    group_info: Some(ImGroupInfo {
                        group_id: 3001,
                        group_type: 1,
                        last_msg_id: 500,
                    }),
                    msg_list: vec![ImMsgInfo {
                        msg_id: 500,
                        msg_type: 1,
                        user_info: None,
                        content: "系统消息：欢迎回来".into(),
                        create_time: now_ts - 100,
                        to_user_info: None,
                    }],
                }],
            }),
        }
        .encode_to_vec();
        let out1 = pack_frame(c1, r1, &res1, Some(&key), true).unwrap();
        ws.send(WsMessage::Binary(out1.into())).await.unwrap();

        // 3) Fallback GetGroupMsg: must retry ONLY group 3002 with last_msg_id=0
        let Some(Ok(WsMessage::Binary(f2))) = ws.next().await else {
            panic!("missing fallback get_group_msg");
        };
        let (c2, r2, b2) = unpack_frame(&f2, Some(&key)).unwrap();
        assert_eq!(c2, CMD_GET_GROUP_MSG);
        let g2 = GetGroupMsgReq::decode(b2.as_slice()).unwrap();
        let mids = g2.data.unwrap().group_mids;
        assert_eq!(mids.len(), 1);
        assert_eq!(mids[0].group_id, 3002);
        assert_eq!(mids[0].last_msg_id, 0);
        let res2 = GetGroupMsgRes {
            error: Some(ImErrorProto {
                errorno: 0,
                errmsg: String::new(),
            }),
            data: Some(GetGroupMsgResData {
                group_info: vec![GroupMsgBlock {
                    group_info: Some(ImGroupInfo {
                        group_id: 3002,
                        group_type: 8,
                        last_msg_id: 900,
                    }),
                    msg_list: vec![ImMsgInfo {
                        msg_id: 900,
                        msg_type: 7,
                        user_info: Some(ImUserInfo {
                            user_id: 5044059141,
                            user_name: "吧主通知".into(),
                            portrait: String::new(),
                        }),
                        content: serde_json::json!([{
                            "service_id": "71",
                            "title": "您有一条吧内关键词识别结果待处理",
                            "text": "您在示例吧有一条含有关键词内容待处理"
                        }])
                        .to_string(),
                        create_time: now_ts - 10,
                            to_user_info: None,
                    }],
                }],
            }),
        }
        .encode_to_vec();
        let out2 = pack_frame(c2, r2, &res2, Some(&key), true).unwrap();
        ws.send(WsMessage::Binary(out2.into())).await.unwrap();
    });

    let items = fetch_official_notices_at(&url, "fake_bduss", Some("fake_stoken"), false)
        .await
        .unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].category, "bazhu");
    assert_eq!(items[0].title, "您有一条吧内关键词识别结果待处理");
    assert_eq!(items[1].category, "system");

    server.await.unwrap();
}

#[test]
fn private_messages_skip_read_receipt_events() {
    let res = GetGroupMsgRes {
        error: Some(ImErrorProto {
            errorno: 0,
            errmsg: String::new(),
        }),
        data: Some(GetGroupMsgResData {
            group_info: vec![GroupMsgBlock {
                group_info: Some(ImGroupInfo {
                    group_id: 1,
                    group_type: GROUP_TYPE_PRIVATE_MSG,
                    last_msg_id: 20,
                }),
                msg_list: vec![
                    ImMsgInfo {
                        msg_id: 19,
                        msg_type: MSG_TYPE_READ_RECEIPT,
                        content: r#"{"eventId":22001,"eventParam":{"groupId":1,"readMsgId":18}}"#
                            .into(),
                        create_time: 1_700_000_010,
                        user_info: Some(ImUserInfo {
                            user_id: 200,
                            user_name: "peer".into(),
                            portrait: String::new(),
                        }),
                            to_user_info: None,
                    },
                    ImMsgInfo {
                        msg_id: 20,
                        msg_type: MSG_TYPE_PRIVATE_TEXT,
                        content: "正常私信".into(),
                        create_time: 1_700_000_020,
                        user_info: Some(ImUserInfo {
                            user_id: 200,
                            user_name: "peer".into(),
                            portrait: String::new(),
                        }),
                            to_user_info: None,
                    },
                ],
            }],
        }),
    };
    let hist = parse_group_msg_history(&res.encode_to_vec(), 200, 100, 0).unwrap();
    assert_eq!(hist.messages.len(), 1);
    assert_eq!(hist.messages[0].msg_id, 20);
    assert_eq!(hist.messages[0].content, "正常私信");
}

#[test]
fn private_messages_include_both_directions_and_isolate_other_peers() {
    let user = |id: i64, name: &str| {
        Some(ImUserInfo {
            user_id: id,
            user_name: name.into(),
            portrait: String::new(),
        })
    };
    let res = GetGroupMsgRes {
        error: Some(ImErrorProto {
            errorno: 0,
            errmsg: String::new(),
        }),
        data: Some(GetGroupMsgResData {
            group_info: vec![GroupMsgBlock {
                group_info: Some(ImGroupInfo {
                    group_id: 1,
                    group_type: GROUP_TYPE_PRIVATE_MSG,
                    last_msg_id: 50,
                }),
                msg_list: vec![
                    // 对方发给我 -> 保留，is_self = false
                    ImMsgInfo {
                        msg_id: 10,
                        msg_type: MSG_TYPE_PRIVATE_TEXT,
                        content: "你好".into(),
                        create_time: 1_700_000_010,
                        user_info: user(200, "peer"),
                        to_user_info: user(100, "self"),
                    },
                    // 我发给对方 -> 保留，is_self = true
                    ImMsgInfo {
                        msg_id: 20,
                        msg_type: MSG_TYPE_PRIVATE_TEXT,
                        content: "你好呀".into(),
                        create_time: 1_700_000_020,
                        user_info: user(100, "self"),
                        to_user_info: user(200, "peer"),
                    },
                    // 我发给第三方 -> 排除，不能串话
                    ImMsgInfo {
                        msg_id: 30,
                        msg_type: MSG_TYPE_PRIVATE_TEXT,
                        content: "给别人的消息".into(),
                        create_time: 1_700_000_030,
                        user_info: user(100, "self"),
                        to_user_info: user(300, "other"),
                    },
                    // 第三方发给我 -> 排除，不能串话
                    ImMsgInfo {
                        msg_id: 40,
                        msg_type: MSG_TYPE_PRIVATE_TEXT,
                        content: "别人发的消息".into(),
                        create_time: 1_700_000_040,
                        user_info: user(300, "other"),
                        to_user_info: user(100, "self"),
                    },
                ],
            }],
        }),
    };
    let hist = parse_group_msg_history(&res.encode_to_vec(), 200, 100, 0).unwrap();
    assert_eq!(hist.messages.len(), 2);
    assert_eq!(hist.messages[0].msg_id, 10);
    assert!(!hist.messages[0].is_self);
    assert_eq!(hist.messages[0].content, "你好");
    assert_eq!(hist.messages[1].msg_id, 20);
    assert!(hist.messages[1].is_self);
    assert_eq!(hist.messages[1].content, "你好呀");
}

#[test]
fn private_messages_skip_badge_sync_events() {
    let res = GetGroupMsgRes {
        error: Some(ImErrorProto {
            errorno: 0,
            errmsg: String::new(),
        }),
        data: Some(GetGroupMsgResData {
            group_info: vec![GroupMsgBlock {
                group_info: Some(ImGroupInfo {
                    group_id: 1,
                    group_type: GROUP_TYPE_PRIVATE_MSG,
                    last_msg_id: 30,
                }),
                msg_list: vec![
                    ImMsgInfo {
                        msg_id: 29,
                        msg_type: MSG_TYPE_BADGE_SYNC,
                        content: r#"{"replyme":1,"atme":0}"#.into(),
                        create_time: 1_700_000_010,
                        user_info: Some(ImUserInfo {
                            user_id: 200,
                            user_name: "peer".into(),
                            portrait: String::new(),
                        }),
                            to_user_info: None,
                    },
                    ImMsgInfo {
                        msg_id: 30,
                        msg_type: MSG_TYPE_PRIVATE_TEXT,
                        content: "正常消息".into(),
                        create_time: 1_700_000_020,
                        user_info: Some(ImUserInfo {
                            user_id: 200,
                            user_name: "peer".into(),
                            portrait: String::new(),
                        }),
                            to_user_info: None,
                    },
                ],
            }],
        }),
    };
    let hist = parse_group_msg_history(&res.encode_to_vec(), 200, 100, 0).unwrap();
    assert_eq!(hist.messages.len(), 1);
    assert_eq!(hist.messages[0].msg_id, 30);
}

#[test]
fn parse_private_content_handles_raw_and_html_escaped_image_arrays() {
    // Variant A: raw JSON array with escaped slashes
    let raw_a = serde_json::json!(
        r#"[{"bsize":"500,640","big_src":"http:\/\/tiebapic.baidu.com\/forum\/demo_big.jpg","type":"3","src":"http:\/\/tiebapic.baidu.com\/forum\/demo_small.jpg","picId":12345,"big_size":"703,900"}]"#
    );
    let parsed_a = parse_private_message_content(&raw_a, 1);
    assert_eq!(parsed_a.kind, PrivateMessageKind::Image);
    assert_eq!(parsed_a.content, "[图片]");
    let media_a = parsed_a.media.expect("media should be populated");
    assert_eq!(
        media_a.thumb_url.as_deref(),
        Some("https://tiebapic.baidu.com/forum/demo_small.jpg")
    );
    assert_eq!(
        media_a.url.as_deref(),
        Some("https://tiebapic.baidu.com/forum/demo_big.jpg")
    );
    assert_eq!(media_a.width, Some(500));
    assert_eq!(media_a.height, Some(640));
    assert_eq!(
        parsed_a.image_url.as_deref(),
        Some("https://tiebapic.baidu.com/forum/demo_big.jpg")
    );

    // Variant B: HTML-entity-escaped JSON array (&quot;)
    let raw_b = serde_json::json!(
        r#"[{&quot;bsize&quot;:&quot;1080,1382&quot;,&quot;big_src&quot;:&quot;http:\/\/tiebapic.baidu.com\/forum\/escaped_big.png&quot;,&quot;type&quot;:&quot;3&quot;,&quot;src&quot;:&quot;http:\/\/tiebapic.baidu.com\/forum\/escaped_thumb.png&quot;,&quot;picId&quot;:67890}]"#
    );
    let parsed_b = parse_private_message_content(&raw_b, 1);
    assert_eq!(parsed_b.kind, PrivateMessageKind::Image);
    assert_eq!(parsed_b.content, "[图片]");
    let media_b = parsed_b.media.expect("escaped media should be populated");
    assert_eq!(
        media_b.thumb_url.as_deref(),
        Some("https://tiebapic.baidu.com/forum/escaped_thumb.png")
    );
    assert_eq!(
        media_b.url.as_deref(),
        Some("https://tiebapic.baidu.com/forum/escaped_big.png")
    );
    assert_eq!(media_b.width, Some(1080));
    assert_eq!(media_b.height, Some(1382));
}

#[test]
fn parse_private_content_handles_all_rich_types() {
    // Plain text with emoticon
    let text = parse_private_message_content(&serde_json::json!("你好 #(滑稽)"), 1);
    assert_eq!(text.kind, PrivateMessageKind::Text);
    assert_eq!(text.content, "你好 #(滑稽)");

    // Mixed array (text + image)
    let mixed = serde_json::json!(
        r#"[{"type":"0","text":"看这张图"},{"type":"3","src":"https://imgsa.baidu.com/forum/t.jpg","big_src":"https://imgsa.baidu.com/forum/b.jpg","bsize":"400,300"}]"#
    );
    let mixed_parsed = parse_private_message_content(&mixed, 1);
    assert_eq!(mixed_parsed.kind, PrivateMessageKind::Image);
    assert_eq!(
        mixed_parsed.media.as_ref().and_then(|m| m.summary.as_deref()),
        Some("看这张图")
    );

    // Sticker with image URL
    let sticker = serde_json::json!({
        "type": "2",
        "img": "https://tb2.bdstatic.com/tb/editor/images/demo_sticker.png",
        "text": "开心"
    });
    let sticker_parsed = parse_private_message_content(&sticker, 4);
    assert_eq!(sticker_parsed.kind, PrivateMessageKind::Sticker);
    assert_eq!(sticker_parsed.content, "开心");
    assert!(sticker_parsed.media.unwrap().url.is_some());

    // Sticker text-only fallback
    let sticker_txt = serde_json::json!({"c": "滑稽", "text": "滑稽"});
    let sticker_txt_parsed = parse_private_message_content(&sticker_txt, 1);
    assert_eq!(sticker_txt_parsed.kind, PrivateMessageKind::Text);
    assert_eq!(sticker_txt_parsed.content, "[滑稽]");

    // Thread share card
    let share = serde_json::json!({
        "tid": 987654321,
        "fid": 12345,
        "forum_name": "测试",
        "title": "一篇合成测试帖子",
        "summary": "摘要内容",
        "pic": "https://tiebapic.baidu.com/forum/share_cover.jpg"
    });
    let share_parsed = parse_private_message_content(&share, 1);
    assert_eq!(share_parsed.kind, PrivateMessageKind::ThreadShare);
    assert_eq!(share_parsed.content, "[分享] 一篇合成测试帖子");
    let share_media = share_parsed.media.unwrap();
    assert_eq!(share_media.tid, Some(987654321));
    assert_eq!(share_media.fid, Some(12345));
    assert_eq!(share_media.forum_name.as_deref(), Some("测试"));

    // Voice message
    let voice = serde_json::json!({
        "voice_md5": "abc123",
        "during_time": 12
    });
    let voice_parsed = parse_private_message_content(&voice, 3);
    assert_eq!(voice_parsed.kind, PrivateMessageKind::Voice);
    assert_eq!(voice_parsed.content, "[语音 12\"]");
    assert_eq!(voice_parsed.media.unwrap().duration_sec, Some(12));

    // Video message
    let video = serde_json::json!({
        "video_url": "https://tb-video.bdstatic.com/demo.mp4",
        "first_frame_cover": "https://tiebapic.baidu.com/forum/v_cover.jpg",
        "video_duration": 35
    });
    let video_parsed = parse_private_message_content(&video, 5);
    assert_eq!(video_parsed.kind, PrivateMessageKind::Video);
    assert_eq!(video_parsed.content, "[视频 35\"]");
    assert_eq!(video_parsed.media.unwrap().duration_sec, Some(35));

    // Recall message
    let recall = parse_private_message_content(&serde_json::json!("对方撤回了一条消息"), 1);
    assert_eq!(recall.kind, PrivateMessageKind::Recall);
    assert_eq!(recall.content, "对方撤回了一条消息");

    // Unknown JSON object without readable fields must NOT leak raw JSON
    let unknown = serde_json::json!(r#"{"opaque_code":999,"internal_flag":true}"#);
    let unknown_parsed = parse_private_message_content(&unknown, 99);
    assert_eq!(unknown_parsed.kind, PrivateMessageKind::Unknown);
    assert_eq!(unknown_parsed.content, "[暂不支持的消息类型]");
    assert!(!unknown_parsed.content.contains("opaque_code"));
}

#[test]
fn unescape_html_entities_handles_common_entities() {
    assert_eq!(
        unescape_html_entities(r#"[{&quot;a&quot;:&quot;1&amp;2&quot;,&apos;b&apos;:&lt;3&gt;}]"#),
        r#"[{"a":"1&2",'b':<3>}]"#
    );
    assert_eq!(unescape_html_entities("plain text"), "plain text");
}

#[test]
fn first_page_history_reports_has_more_when_earlier_messages_can_exist() {
    let res = GetGroupMsgRes {
        error: None,
        data: Some(GetGroupMsgResData {
            group_info: vec![GroupMsgBlock {
                group_info: Some(ImGroupInfo {
                    group_id: 1,
                    group_type: GROUP_TYPE_PRIVATE_MSG,
                    last_msg_id: 205,
                }),
                msg_list: vec![ImMsgInfo {
                    msg_id: 205,
                    msg_type: MSG_TYPE_PRIVATE_TEXT,
                    content: "首屏较早消息".into(),
                    create_time: 1_700_000_020,
                    user_info: Some(ImUserInfo {
                        user_id: 200,
                        user_name: "peer".into(),
                        portrait: String::new(),
                    }),
                    to_user_info: None,
                }],
            }],
        }),
    };
    let hist = parse_group_msg_history(&res.encode_to_vec(), 200, 100, 0).unwrap();
    assert!(hist.has_more);
    assert_eq!(hist.next_cursor, 205);

    let earliest = GetGroupMsgRes {
        error: None,
        data: Some(GetGroupMsgResData {
            group_info: vec![GroupMsgBlock {
                group_info: Some(ImGroupInfo {
                    group_id: 1,
                    group_type: GROUP_TYPE_PRIVATE_MSG,
                    last_msg_id: 1,
                }),
                msg_list: vec![ImMsgInfo {
                    msg_id: 1,
                    msg_type: MSG_TYPE_PRIVATE_TEXT,
                    content: "最早期消息".into(),
                    create_time: 1_700_000_020,
                    user_info: Some(ImUserInfo {
                        user_id: 200,
                        user_name: "peer".into(),
                        portrait: String::new(),
                    }),
                    to_user_info: None,
                }],
            }],
        }),
    };
    let hist_earliest = parse_group_msg_history(&earliest.encode_to_vec(), 200, 100, 0).unwrap();
    assert!(!hist_earliest.has_more);
}

#[test]
fn next_record_id_avoids_i64_max_saturation_for_large_ids() {
    assert_eq!(next_record_id(42), 4201);
    let large_17 = 100_000_000_000_000_000_i64;
    let next = next_record_id(large_17);
    assert_eq!(next, large_17 + 1);
    assert!(next < i64::MAX);

    let huge_19 = 1_000_000_000_000_000_000_i64;
    let next_huge = next_record_id(huge_19);
    assert_eq!(next_huge, huge_19 + 1);
    assert!(next_huge < i64::MAX);

    let at_max = next_record_id(i64::MAX);
    assert!(at_max > 0 && at_max < i64::MAX);
}
