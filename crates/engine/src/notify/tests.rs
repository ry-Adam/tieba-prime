use std::sync::Mutex;

use serde_json::json;

use super::*;

#[derive(Default)]
struct RecordingTransport {
    http_reqs: Mutex<Vec<OutboundRequest>>,
    desktop_events: Mutex<Vec<NotificationPayload>>,
    smtp_events: Mutex<Vec<NotificationPayload>>,
}

#[async_trait]
impl NotificationTransport for RecordingTransport {
    async fn send_http(&self, req: OutboundRequest) -> Result<(), EngineError> {
        self.http_reqs.lock().unwrap().push(req);
        Ok(())
    }
    async fn send_desktop(
        &self,
        _channel: &ResolvedNotificationChannel,
        payload: &NotificationPayload,
    ) -> Result<(), EngineError> {
        self.desktop_events.lock().unwrap().push(payload.clone());
        Ok(())
    }
    async fn send_smtp(
        &self,
        _channel: &ResolvedNotificationChannel,
        payload: &NotificationPayload,
    ) -> Result<(), EngineError> {
        self.smtp_events.lock().unwrap().push(payload.clone());
        Ok(())
    }
}

fn make_channel(id: &str, ch_type: NotificationChannelType) -> ResolvedNotificationChannel {
    ResolvedNotificationChannel {
        channel: NotificationChannel {
            id: id.into(),
            name: id.into(),
            channel_type: ch_type,
            enabled: true,
            config: json!({}),
            updated_at: Utc::now(),
        },
        webhook_url: Some("https://hook.example/send".into()),
        secret: Some("sec-123".into()),
        bot_token: Some("bot-tok".into()),
        target_id: Some("123456".into()),
        send_key: Some("send-key".into()),
        smtp_host: Some("smtp.example".into()),
        smtp_port: Some(587),
        smtp_username: Some("u".into()),
        smtp_password: Some("p".into()),
        smtp_from: Some("a@example.com".into()),
        smtp_to: Some("b@example.com".into()),
        extra_headers: vec![("X-Env".into(), "test".into())],
    }
}

fn sample_payload(event_type: NotificationEventType) -> NotificationPayload {
    NotificationPayload {
        event_type,
        fid: 10,
        fname: "测试吧".into(),
        title: "疑似广告帖".into(),
        body: "正文摘要".into(),
        deep_link: Some(json!({"tid": 1})),
        review_item_id: Some("rev-99".into()),
        created_at: Utc::now(),
    }
}

#[test]
fn quiet_hours_handles_same_day_and_overnight() {
    assert!(is_in_quiet_hours("02:30", Some("01:00"), Some("06:00")));
    assert!(!is_in_quiet_hours("06:00", Some("01:00"), Some("06:00")));
    assert!(is_in_quiet_hours("23:30", Some("23:00"), Some("07:30")));
    assert!(is_in_quiet_hours("07:00", Some("23:00"), Some("07:30")));
    assert!(!is_in_quiet_hours("12:00", Some("23:00"), Some("07:30")));
    assert!(!is_in_quiet_hours("12:00", None, Some("07:30")));
}

#[test]
fn builds_and_signs_all_http_channels() {
    let payload = sample_payload(NotificationEventType::ReviewPending);
    let ts = 1_700_000_000i64;

    let feishu = build_channel_request(
        &make_channel("fs", NotificationChannelType::Feishu),
        &payload,
        ts,
    )
    .unwrap();
    assert_eq!(feishu.json_body["timestamp"], ts.to_string());
    assert_eq!(feishu.json_body["sign"], sign_feishu(ts, "sec-123"));

    let ding = build_channel_request(
        &make_channel("dt", NotificationChannelType::Dingtalk),
        &payload,
        ts,
    )
    .unwrap();
    assert!(ding.url.contains(&format!("timestamp={}", ts * 1000)));
    assert!(ding.url.contains(&format!("sign={}", sign_dingtalk(ts * 1000, "sec-123"))));

    let wecom = build_channel_request(
        &make_channel("wc", NotificationChannelType::Wecom),
        &payload,
        ts,
    )
    .unwrap();
    assert_eq!(wecom.json_body["msgtype"], "markdown");

    let mut tg_ch = make_channel("tg", NotificationChannelType::Telegram);
    tg_ch.webhook_url = None;
    let tg = build_channel_request(&tg_ch, &payload, ts).unwrap();
    assert_eq!(tg.url, "https://api.telegram.org/botbot-tok/sendMessage");
    assert_eq!(
        tg.json_body["reply_markup"]["inline_keyboard"][0][0]["callback_data"],
        "approve:rev-99"
    );
    assert_eq!(
        tg.json_body["reply_markup"]["inline_keyboard"][0][1]["callback_data"],
        "dismiss:rev-99"
    );

    let mut onebot_ch = make_channel("ob", NotificationChannelType::OneBot);
    onebot_ch.target_id = Some("group:8888".into());
    let ob = build_channel_request(&onebot_ch, &payload, ts).unwrap();
    assert_eq!(ob.url, "https://hook.example/send/send_group_msg");
    assert_eq!(ob.json_body["group_id"], 8888);

    let sc = build_channel_request(
        &make_channel("sc", NotificationChannelType::ServerChan),
        &payload,
        ts,
    )
    .unwrap();
    assert_eq!(sc.url, "https://sctapi.ftqq.com/send-key.send");

    let pp = build_channel_request(
        &make_channel("pp", NotificationChannelType::PushPlus),
        &payload,
        ts,
    )
    .unwrap();
    assert_eq!(pp.url, "https://www.pushplus.plus/send");
    assert_eq!(pp.json_body["token"], "bot-tok");

    let mut bark_ch = make_channel("bk", NotificationChannelType::Bark);
    bark_ch.webhook_url = Some("https://bark.example".into());
    let bk = build_channel_request(&bark_ch, &payload, ts).unwrap();
    assert_eq!(bk.url, "https://bark.example/send-key");

    let cw = build_channel_request(
        &make_channel("cw", NotificationChannelType::CustomWebhook),
        &payload,
        ts,
    )
    .unwrap();
    assert!(
        cw.headers
            .iter()
            .any(|(k, _)| k == "X-Tieba-Prime-Signature")
    );
}

#[tokio::test]
async fn dispatcher_routes_quiet_hours_aggregation_and_test_send() {
    let transport = Arc::new(RecordingTransport::default());
    let dispatcher = NotificationDispatcher::new(transport.clone());

    let channels = vec![
        make_channel("desktop", NotificationChannelType::DesktopNative),
        make_channel("smtp", NotificationChannelType::SmtpEmail),
        make_channel("feishu", NotificationChannelType::Feishu),
    ];
    let routes = vec![
        NotificationRoute {
            id: "r1".into(),
            name: "即时桌面与邮件".into(),
            enabled: true,
            event_types: vec![NotificationEventType::ReviewPending],
            forum_fids: vec![10],
            channel_ids: vec!["desktop".into(), "smtp".into()],
            aggregate_window_secs: 0,
            quiet_hours_start: Some("23:00".into()),
            quiet_hours_end: Some("07:00".into()),
            sound_enabled: true,
        },
        NotificationRoute {
            id: "r2".into(),
            name: "飞书聚合".into(),
            enabled: true,
            event_types: vec![NotificationEventType::ReviewPending],
            forum_fids: Vec::new(),
            channel_ids: vec!["feishu".into()],
            aggregate_window_secs: 60,
            quiet_hours_start: None,
            quiet_hours_end: None,
            sound_enabled: false,
        },
    ];

    let p1 = sample_payload(NotificationEventType::ReviewPending);
    let rep1 = dispatcher.dispatch(&p1, &routes, &channels, "23:30").await;
    assert_eq!(rep1.sent, 0);
    assert_eq!(rep1.aggregated, 1);
    assert_eq!(rep1.skipped_quiet_or_unmatched, 1);

    let p2 = sample_payload(NotificationEventType::ReviewPending);
    let rep2 = dispatcher.dispatch(&p2, &routes, &channels, "10:00").await;
    assert_eq!(rep2.sent, 2);
    assert_eq!(rep2.aggregated, 1);
    assert_eq!(dispatcher.aggregator().pending_count("r2", "feishu"), 2);

    let flushed = dispatcher.flush_aggregated(&channels, Utc::now()).await;
    assert_eq!(flushed.sent, 1);
    {
        let http = transport.http_reqs.lock().unwrap();
        assert!(http[0].json_body["content"]["text"]
            .as_str()
            .unwrap()
            .contains("2 条合并提醒"));
    }

    dispatcher.send_test(&channels[0]).await.unwrap();
    assert_eq!(transport.desktop_events.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn cr36_cr52_aggregator_bounds_requeue_and_redacted_debug() {
    let agg = NotificationAggregator::with_limits(2, 2);
    let t0 = Utc::now();
    for i in 0..4 {
        let mut p = sample_payload(NotificationEventType::ReviewPending);
        p.title = format!("事件-{i}");
        p.created_at = t0;
        agg.push("r1", "c1", p);
    }
    assert_eq!(agg.pending_count("r1", "c1"), 2);
    let merged = agg.flush_key("r1", "c1", t0).unwrap();
    assert!(merged.title.contains("4 条合并提醒"));
    assert!(merged.body.contains("超出队列上限已折叠"));

    // 桶数上限验证
    for k in 0..5 {
        agg.push(&format!("r-{k}"), "c", sample_payload(NotificationEventType::ReviewPending));
    }
    assert_eq!(agg.bucket_count(), 2);

    // 调试输出脱敏验证
    let mut ch = make_channel("d-dbg", NotificationChannelType::Dingtalk);
    ch.secret = Some("dingtalk-secret-xyz".into());
    ch.bot_token = Some("tg-token-xyz".into());
    ch.send_key = Some("SCT-secret-xyz".into());
    ch.smtp_password = Some("smtp-pass-xyz".into());
    ch.webhook_url = Some("https://example.invalid/hook?access_token=abc".into());
    let dbg = format!("{ch:?}");
    assert!(!dbg.contains("dingtalk-secret-xyz"));
    assert!(!dbg.contains("tg-token-xyz"));
    assert!(!dbg.contains("SCT-secret-xyz"));
    assert!(!dbg.contains("smtp-pass-xyz"));
    assert!(!dbg.contains("access_token=abc"));
}

#[tokio::test]
async fn default_transport_retries_on_429_and_5xx_then_succeeds() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits_srv = hits.clone();

    let srv = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let n = hits_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let resp = if n == 0 {
                "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: 4\r\n\r\nbusy"
            } else if n == 1 {
                "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 0\r\nContent-Length: 4\r\n\r\ndown"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"
            };
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let transport = DefaultNotificationTransport::new_for_loopback_test();
    transport
        .send_http(OutboundRequest {
            url: format!("http://{addr}/hook"),
            headers: vec![],
            json_body: serde_json::json!({ "text": "alert" }),
        })
        .await
        .unwrap();
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 3);
    srv.abort();
}

#[test]
fn r3_p0_2_validate_channel_config_blocks_ssrf_and_path_injection() {
    let bad_urls = [
        "http://127.0.0.1/hook",
        "http://127.0.0.1:8080/hook",
        "http://169.254.169.254/latest/meta-data/",
        "http://[::ffff:127.0.0.1]/hook",
        "http://[::1]/hook",
        "http://10.0.0.1/hook",
        "http://172.16.0.1/hook",
        "http://192.168.1.1/hook",
        "http://100.64.0.1/hook",
        "http://[fc00::1]/hook",
        "http://[fe80::1]/hook",
        "http://0.0.0.0/hook",
        "http://224.0.0.1/hook",
        "http://localhost/hook",
        "http://metadata.google.internal/computeMetadata/v1/",
        "http://127.1/hook",
        "http://2130706433/hook",
        "file:///etc/passwd",
        "ftp://example.com/hook",
        "https://user:pass@example.com/hook",
    ];
    for kind in [
        NotificationChannelType::Feishu,
        NotificationChannelType::Dingtalk,
        NotificationChannelType::Wecom,
        NotificationChannelType::OneBot,
        NotificationChannelType::CustomWebhook,
        NotificationChannelType::Bark,
        NotificationChannelType::Telegram,
    ] {
        for url in bad_urls {
            let res = validate_notification_channel_config(
                &kind,
                &json!({ "webhook_url": url }),
            );
            assert!(
                res.is_err(),
                "渠道 {kind:?} 必须拒绝危险 URL: {url}"
            );
        }
    }

    // Telegram / ServerChan / Bark 路径注入拦截
    let bad_tokens = [
        "../evil",
        "tok/sendPhoto",
        "tok?foo=bar",
        "tok#frag",
        "tok%2fadmin",
        "tok with space",
        "tok\nnewline",
        "a..b",
        "",
    ];
    for bad in bad_tokens {
        if !bad.is_empty() {
            assert!(
                validate_notification_channel_config(
                    &NotificationChannelType::Telegram,
                    &json!({ "bot_token": bad }),
                )
                .is_err(),
                "Telegram 必须拒绝非法 token: {bad:?}"
            );
            assert!(
                validate_notification_channel_config(
                    &NotificationChannelType::ServerChan,
                    &json!({ "send_key": bad }),
                )
                .is_err(),
                "ServerChan 必须拒绝非法 send_key: {bad:?}"
            );
            assert!(
                validate_notification_channel_config(
                    &NotificationChannelType::Bark,
                    &json!({ "send_key": bad }),
                )
                .is_err(),
                "Bark 必须拒绝非法 device_key: {bad:?}"
            );
        }
    }

    // SMTP 内网 / 变形 IP / 保留域名拦截
    for bad_host in [
        "127.0.0.1",
        "127.1",
        "2130706433",
        "0x7f000001",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.10",
        "100.64.0.5",
        "169.254.169.254",
        "::1",
        "::ffff:127.0.0.1",
        "fe80::1",
        "fc00::1",
        "localhost",
        "internal.local",
        "smtp.example.com:25",
        "http://smtp.example.com",
    ] {
        assert!(
            validate_notification_channel_config(
                &NotificationChannelType::SmtpEmail,
                &json!({ "smtp_host": bad_host }),
            )
            .is_err(),
            "SMTP 必须拒绝危险主机: {bad_host}"
        );
    }

    // 合法配置应通过校验
    assert!(validate_notification_channel_config(
        &NotificationChannelType::Feishu,
        &json!({ "webhook_url": "https://open.feishu.cn/open-apis/bot/v2/hook/abc" }),
    )
    .is_ok());
    assert!(validate_notification_channel_config(
        &NotificationChannelType::Dingtalk,
        &json!({ "webhook_url": "https://oapi.dingtalk.com/robot/send?access_token=abc" }),
    )
    .is_ok());
    assert!(validate_notification_channel_config(
        &NotificationChannelType::Telegram,
        &json!({ "bot_token": "123456:ABC-DEF_ghi" }),
    )
    .is_ok());
    assert!(validate_notification_channel_config(
        &NotificationChannelType::ServerChan,
        &json!({ "send_key": "SCT12345abcDEF" }),
    )
    .is_ok());
    assert!(validate_notification_channel_config(
        &NotificationChannelType::Bark,
        &json!({ "server": "https://api.day.app", "send_key": "abcDEF123" }),
    )
    .is_ok());
    assert!(validate_notification_channel_config(
        &NotificationChannelType::SmtpEmail,
        &json!({ "smtp_host": "smtp.qq.com", "smtp_port": 465 }),
    )
    .is_ok());

    // build_channel_request 同样拦截路径注入与 SSRF URL
    let payload = sample_payload(NotificationEventType::ReviewPending);
    let mut tg_bad = make_channel("tg-bad", NotificationChannelType::Telegram);
    tg_bad.webhook_url = None;
    tg_bad.bot_token = Some("123/../../evil".into());
    assert!(build_channel_request(&tg_bad, &payload, 1_700_000_000).is_err());

    let mut sc_bad = make_channel("sc-bad", NotificationChannelType::ServerChan);
    sc_bad.send_key = Some("SCT?redirect=evil".into());
    assert!(build_channel_request(&sc_bad, &payload, 1_700_000_000).is_err());

    let mut bk_bad = make_channel("bk-bad", NotificationChannelType::Bark);
    bk_bad.webhook_url = Some("https://api.day.app".into());
    bk_bad.send_key = Some("key#frag".into());
    assert!(build_channel_request(&bk_bad, &payload, 1_700_000_000).is_err());

    let mut hook_bad = make_channel("hk-bad", NotificationChannelType::CustomWebhook);
    hook_bad.webhook_url = Some("http://169.254.169.254/latest/meta-data/".into());
    assert!(build_channel_request(&hook_bad, &payload, 1_700_000_000).is_err());
}

#[tokio::test]
async fn r3_p0_2_default_transport_rejects_ssrf_and_does_not_follow_redirects() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let transport = DefaultNotificationTransport::new();
    for url in [
        "http://127.0.0.1:9/hook",
        "http://169.254.169.254/latest/meta-data/",
        "http://[::ffff:127.0.0.1]/hook",
        "file:///etc/passwd",
    ] {
        let err = transport
            .send_http(OutboundRequest {
                url: url.into(),
                headers: vec![],
                json_body: json!({}),
            })
            .await;
        assert!(err.is_err(), "默认传输必须拒绝 {url}");
    }

    // SMTP 拒绝内网/回环地址
    let mut smtp_ch = make_channel("smtp-bad", NotificationChannelType::SmtpEmail);
    smtp_ch.smtp_host = Some("127.0.0.1".into());
    smtp_ch.smtp_port = Some(25);
    assert!(
        transport
            .send_smtp(&smtp_ch, &sample_payload(NotificationEventType::ReviewPending))
            .await
            .is_err()
    );
    smtp_ch.smtp_host = Some("169.254.169.254".into());
    assert!(
        transport
            .send_smtp(&smtp_ch, &sample_payload(NotificationEventType::ReviewPending))
            .await
            .is_err()
    );

    // 重定向防泄露：302 不得被跟随
    let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target_addr = target_listener.local_addr().unwrap();
    let target_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let target_hits_srv = target_hits.clone();
    let target_srv = tokio::spawn(async move {
        if let Ok((mut sock, _)) = target_listener.accept().await {
            target_hits_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .await;
        }
    });

    let redir_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let redir_addr = redir_listener.local_addr().unwrap();
    let redir_srv = tokio::spawn(async move {
        if let Ok((mut sock, _)) = redir_listener.accept().await {
            let mut buf = vec![0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/steal\r\nContent-Length: 0\r\n\r\n"
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let loop_transport = DefaultNotificationTransport::new_for_loopback_test();
    let res = loop_transport
        .send_http(OutboundRequest {
            url: format!("http://{redir_addr}/hook"),
            headers: vec![("Authorization".into(), "Bearer secret-token".into())],
            json_body: json!({ "msg": "hi" }),
        })
        .await;
    assert!(res.is_err(), "302 重定向必须报错而非静默跟随");
    assert_eq!(
        target_hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "重定向目标不得收到任何请求"
    );
    redir_srv.abort();
    target_srv.abort();
}

#[test]
fn redact_smtp_error_text_strips_sensitive_details() {
    let cases = [
        (
            "535 Authentication failed for admin@internal.example from 10.0.0.42:465 secret=pw123",
            "身份认证",
        ),
        (
            "TLS handshake failed with 192.168.1.9:465 invalid certificate CN=mail.internal",
            "加密连接",
        ),
        (
            "connection timed out while talking to [fe80::1]:587",
            "超时",
        ),
        (
            "Connection refused connecting to 127.0.0.1:2525",
            "连接失败",
        ),
        (
            "weird banner 220 mx-internal-01.corp ESMTP user=ops@corp.local",
            "SMTP 邮件发送失败",
        ),
    ];
    for (raw, expected_keyword) in cases {
        let safe = redact_smtp_error_text(raw);
        assert!(safe.contains(expected_keyword), "got: {safe}");
        for leaked in [
            "10.0.0.42",
            "192.168.1.9",
            "fe80::1",
            "127.0.0.1",
            "admin@internal.example",
            "ops@corp.local",
            "pw123",
            "mx-internal-01.corp",
            ":465",
            ":587",
            ":2525",
        ] {
            assert!(
                !safe.contains(leaked),
                "sanitized error leaked {leaked}: {safe}"
            );
        }
    }
}
