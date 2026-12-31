use super::*;
use tokio::net::TcpListener;
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};


#[test]
fn frame_roundtrip_plain_gzip_aes_and_both() {
    let key = derive_aes_key(b"0123456789abcdef0123456789abcde");
    let payload = "你好，贴吧 Prime 私信通道！".repeat(8);
    for (encrypt, compress) in [(false, false), (false, true), (true, false), (true, true)] {
        let packed = pack_frame(
            CMD_GET_GROUP_MSG,
            42,
            payload.as_bytes(),
            encrypt.then_some(&key),
            compress,
        )
        .expect("pack frame");
        let expected_flag = FLAG_BASE
            | if compress { FLAG_GZIP } else { 0 }
            | if encrypt { FLAG_AES } else { 0 };
        assert_eq!(packed[0], expected_flag);
        let (cmd, req_id, body) = unpack_frame(&packed, encrypt.then_some(&key))
            .expect("unpack frame");
        assert_eq!(cmd, CMD_GET_GROUP_MSG);
        assert_eq!(req_id, 42);
        assert_eq!(body, payload.as_bytes());
    }
}

#[test]
fn frame_rejects_short_or_missing_key_or_bad_padding() {
    assert!(unpack_frame(&[0x08, 0, 0], None).is_err());
    let key = derive_aes_key(b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let enc = pack_frame(CMD_SEND_MSG, 7, b"secret", Some(&key), false).unwrap();
    assert!(unpack_frame(&enc, None).is_err());
    let mut bad = enc.clone();
    *bad.last_mut().unwrap() ^= 0xff;
    assert!(unpack_frame(&bad, Some(&key)).is_err());
}

#[test]
fn pbkdf2_key_is_deterministic_32_bytes() {
    let k1 = derive_aes_key(b"tieba-prime-test-seed-31-bytes!");
    let k2 = derive_aes_key(b"tieba-prime-test-seed-31-bytes!");
    let k3 = derive_aes_key(b"tieba-prime-other-seed-31-bytes");
    assert_eq!(k1, k2);
    assert_ne!(k1, k3);
    assert_eq!(k1.len(), 32);
}

#[test]
fn proto_update_client_info_encode_and_parse() {
    let raw_req = encode_update_client_info("demo_bduss", Some("demo_stoken"), vec![1, 2, 3]);
    let decoded = UpdateClientInfoReq::decode(raw_req.as_slice()).unwrap();
    assert_eq!(decoded.cuid, "-|com.baidu.tieba22.15.1.0");
    let d = decoded.data.unwrap();
    assert_eq!(d.bduss, "demo_bduss");
    assert_eq!(d.stoken, "demo_stoken");
    assert_eq!(d.secret_key, vec![1, 2, 3]);

    let raw_res = UpdateClientInfoRes {
        error: Some(ImErrorProto {
            errorno: 0,
            errmsg: String::new(),
        }),
        data: Some(UpdateClientInfoResData {
            group_info: vec![
                ImGroupInfo {
                    group_id: 99,
                    group_type: 8,
                    last_msg_id: 500,
                },
                ImGroupInfo {
                    group_id: 88888,
                    group_type: GROUP_TYPE_PRIVATE_MSG,
                    last_msg_id: 12345,
                },
            ],
            user_info: Some(ImUserInfo {
                user_id: 42,
                user_name: "me".into(),
                portrait: "tb.1.me".into(),
            }),
            is_user_available: 42,
        }),
    }
    .encode_to_vec();
    let hs = parse_update_client_info(&raw_res).unwrap();
    assert_eq!(hs.self_uid, 42);
    assert_eq!(hs.priv_group_id, 88888);
    assert_eq!(hs.priv_last_msg_id, 12345);
}

#[test]
fn proto_get_group_msg_filters_target_and_sorts() {
    let raw_req = encode_get_group_msg(88888, 0, 1);
    let req = GetGroupMsgReq::decode(raw_req.as_slice()).unwrap();
    assert_eq!(req.data.as_ref().unwrap().group_mids[0].group_id, 88888);
    assert_eq!(req.data.as_ref().unwrap().gettype, "1");

    let raw_res = GetGroupMsgRes {
        error: Some(ImErrorProto {
            errorno: 0,
            errmsg: String::new(),
        }),
        data: Some(GetGroupMsgResData {
            group_info: vec![GroupMsgBlock {
                group_info: Some(ImGroupInfo {
                    group_id: 88888,
                    group_type: GROUP_TYPE_PRIVATE_MSG,
                    last_msg_id: 102,
                }),
                msg_list: vec![
                    ImMsgInfo {
                        msg_id: 102,
                        msg_type: 1,
                        content: "第二条".into(),
                        create_time: 1_700_000_020,
                        user_info: Some(ImUserInfo {
                            user_id: 200,
                            user_name: "peer".into(),
                            portrait: String::new(),
                        }),
                            to_user_info: None,
                    },
                    ImMsgInfo {
                        msg_id: 100,
                        msg_type: 1,
                        content: "别的联系人".into(),
                        create_time: 1_700_000_005,
                        user_info: Some(ImUserInfo {
                            user_id: 999,
                            user_name: "other".into(),
                            portrait: String::new(),
                        }),
                            to_user_info: None,
                    },
                    ImMsgInfo {
                        msg_id: 101,
                        msg_type: 1,
                        content: "第一条".into(),
                        create_time: 1_700_000_010,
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
    }
    .encode_to_vec();

    let history = parse_group_msg_history(&raw_res, 200, 100, 0).unwrap();
    assert_eq!(history.chat_uid, 200);
    assert_eq!(history.messages.len(), 2);
    assert_eq!(history.messages[0].msg_id, 101);
    assert_eq!(history.messages[0].content, "第一条");
    assert!(!history.messages[0].is_self);
    assert_eq!(history.messages[1].msg_id, 102);
    assert_eq!(history.next_cursor, 101);
    assert!(history.limited_notice.is_none());
}

#[test]
fn proto_send_msg_encode_success_and_block_error() {
    let raw_req = encode_send_msg(200, "你好", 777);
    let req = CommitPersonalMsgReq::decode(raw_req.as_slice()).unwrap();
    let d = req.data.unwrap();
    assert_eq!(d.to_uid, 200);
    assert_eq!(d.msg_type, 1);
    assert_eq!(d.content, "你好");
    assert_eq!(d.record_id, 777);

    let ok_res = CommitPersonalMsgRes {
        error: Some(ImErrorProto {
            errorno: 0,
            errmsg: String::new(),
        }),
        data: Some(CommitPersonalMsgResData {
            msg_id: 5566,
            group_id: 88888,
            record_id: 777,
            to_uid: 200,
            to_user_type: 1,
            block_info: Some(ImBlockInfo {
                block_errno: 0,
                block_errmsg: String::new(),
            }),
        }),
    }
    .encode_to_vec();
    let sent = parse_send_msg_response(&ok_res).unwrap();
    assert!(sent.sent);
    assert_eq!(sent.msg_id, Some(5566));
    assert!(!sent.degraded);
    assert!(sent.reason.is_none());

    let blocked_res = CommitPersonalMsgRes {
        error: None,
        data: Some(CommitPersonalMsgResData {
            msg_id: 0,
            group_id: 0,
            record_id: 777,
            to_uid: 200,
            to_user_type: 0,
            block_info: Some(ImBlockInfo {
                block_errno: 2001,
                block_errmsg: "对方已关闭陌生人私信".into(),
            }),
        }),
    }
    .encode_to_vec();
    let err = parse_send_msg_response(&blocked_res).unwrap_err();
    assert_eq!(
        err,
        ImError::Rejected {
            code: 2001,
            message: "对方已关闭陌生人私信".into(),
        }
    );
}

#[test]
fn sanitize_im_message_strips_internal_jargon() {
    assert_eq!(
        sanitize_im_message("Protobuf decode failed", "默认提示"),
        "默认提示"
    );
    assert_eq!(
        sanitize_im_message("WebSocket closed", "默认提示"),
        "默认提示"
    );
    assert_eq!(sanitize_im_message("对方未关注你", "默认提示"), "对方未关注你");
}

#[test]
fn rsa_public_key_parses_and_encrypts() {
    let encrypted = rsa_encrypt_sec_key(&[7u8; WS_SEC_KEY_LEN]).expect("rsa encrypt");
    assert_eq!(encrypted.len(), 256);
}

#[tokio::test]
async fn local_mock_im_server_fetch_and_send_end_to_end() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("ws://{addr}");

    let server = tokio::spawn(async move {
        for _ in 0..2 {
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

            // 1) UpdateClientInfo (unencrypted)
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
                    group_info: vec![ImGroupInfo {
                        group_id: 7777,
                        group_type: GROUP_TYPE_PRIVATE_MSG,
                        last_msg_id: 300,
                    }],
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

            // 2) Either GetGroupMsg or SendMsg (encrypted)
            let Some(Ok(WsMessage::Binary(op_frame))) = ws.next().await else {
                panic!("missing op frame");
            };
            let (op_cmd, op_req_id, _op_body) = unpack_frame(&op_frame, Some(&key)).unwrap();
            match op_cmd {
                CMD_GET_GROUP_MSG => {
                    let res = GetGroupMsgRes {
                        error: Some(ImErrorProto {
                            errorno: 0,
                            errmsg: String::new(),
                        }),
                        data: Some(GetGroupMsgResData {
                            group_info: vec![GroupMsgBlock {
                                group_info: Some(ImGroupInfo {
                                    group_id: 7777,
                                    group_type: GROUP_TYPE_PRIVATE_MSG,
                                    last_msg_id: 300,
                                }),
                                msg_list: vec![ImMsgInfo {
                                    msg_id: 300,
                                    msg_type: 1,
                                    content: "来自原生通道".into(),
                                    create_time: 1_700_000_100,
                                    user_info: Some(ImUserInfo {
                                        user_id: 222,
                                        user_name: "peer".into(),
                                        portrait: String::new(),
                                    }),
                                        to_user_info: None,
                                }],
                            }],
                        }),
                    }
                    .encode_to_vec();
                    let out = pack_frame(op_cmd, op_req_id, &res, Some(&key), true).unwrap();
                    ws.send(WsMessage::Binary(out.into())).await.unwrap();
                }
                CMD_SEND_MSG => {
                    let res = CommitPersonalMsgRes {
                        error: Some(ImErrorProto {
                            errorno: 0,
                            errmsg: String::new(),
                        }),
                        data: Some(CommitPersonalMsgResData {
                            msg_id: 9001,
                            group_id: 7777,
                            record_id: 1,
                            to_uid: 222,
                            to_user_type: 1,
                            block_info: None,
                        }),
                    }
                    .encode_to_vec();
                    let out = pack_frame(op_cmd, op_req_id, &res, Some(&key), false).unwrap();
                    ws.send(WsMessage::Binary(out.into())).await.unwrap();
                }
                other => panic!("unexpected cmd {other}"),
            }
        }
    });

    let history =
        fetch_private_messages_at(&url, "fake_bduss", Some("fake_stoken"), 111, 222, 0, false)
            .await
            .unwrap();
    assert_eq!(history.messages.len(), 1);
    assert_eq!(history.messages[0].content, "来自原生通道");
    assert_eq!(history.messages[0].msg_id, 300);

    let sent = send_private_message_at(&url, "fake_bduss", None, 222, "收到！", false)
        .await
        .unwrap();
    assert!(sent.sent);
    assert_eq!(sent.msg_id, Some(9001));
    assert!(!sent.degraded);

    server.await.unwrap();
}

#[tokio::test]
async fn unreachable_endpoint_degrades_gracefully_without_jargon() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let err = fetch_private_messages_at(
        &format!("ws://127.0.0.1:{port}"),
        "fake",
        None,
        1,
        2,
        0,
        false,
    )
    .await
    .unwrap_err();
    let msg = err.to_string().to_ascii_lowercase();
    assert!(!msg.contains("websocket"));
    assert!(!msg.contains("protobuf"));
    assert!(!msg.contains("aes"));
}

