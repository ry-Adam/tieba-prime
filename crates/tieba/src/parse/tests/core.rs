use super::*;

    #[test]
    fn history_keeps_distinct_ids_for_posts_and_comments() {
        let user = card(&w::User {
            id: 21,
            portrait: "tb.1.a".into(),
            name_show: "小月".into(),
            ..Default::default()
        })
        .unwrap();
        let records = vec![w::Record {
            forum_id: 1001,
            thread_id: 3001,
            forum_name: "城市漫游".into(),
            title: "测试贴".into(),
            content: vec![
                w::Entry {
                    post_type: 0,
                    post_id: 500,
                    create_time: 1_790_000_000,
                    ..Default::default()
                },
                w::Entry {
                    post_type: 1,
                    post_id: 500,
                    create_time: 1_790_000_001,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }];
        let snaps = history(records, &user);
        assert_eq!(snaps.len(), 2);
        assert_ne!(snaps[0].id, snaps[1].id);
        assert_eq!(snaps[0].id, "1001:3001:p:500");
        assert_eq!(snaps[0].pid, Some(500));
        assert_eq!(snaps[0].cid, None);
        assert_eq!(snaps[1].id, "1001:3001:c:500");
        assert_eq!(snaps[1].pid, None);
        assert_eq!(snaps[1].cid, Some(500));
    }

    #[test]
    fn history_classifies_threads_by_is_thread_first_post_id_or_floor() {
        let user = card(&w::User {
            id: 21,
            portrait: "tb.1.a".into(),
            name_show: "小月".into(),
            ..Default::default()
        })
        .unwrap();
        let records = vec![
            w::Record {
                forum_id: 1001,
                thread_id: 3001,
                is_thread: 1,
                forum_name: "城市漫游".into(),
                title: "主题贴A".into(),
                content: vec![w::Entry {
                    post_type: 0,
                    post_id: 601,
                    create_time: 1_790_000_000,
                    ..Default::default()
                }],
                ..Default::default()
            },
            w::Record {
                forum_id: 1001,
                thread_id: 3002,
                first_post_id: 701,
                forum_name: "城市漫游".into(),
                title: "主题贴B".into(),
                content: vec![
                    w::Entry {
                        post_type: 0,
                        post_id: 701,
                        create_time: 1_790_000_010,
                        ..Default::default()
                    },
                    w::Entry {
                        post_type: 0,
                        post_id: 702,
                        floor: 3,
                        create_time: 1_790_000_020,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ];
        let snaps = history(records, &user);
        assert_eq!(snaps.len(), 3);
        assert_eq!(snaps[0].pid, None);
        assert_eq!(snaps[0].floor, Some(1));
        assert_eq!(snaps[1].pid, None);
        assert_eq!(snaps[1].floor, Some(1));
        assert_eq!(snaps[2].pid, Some(702));
        assert_eq!(snaps[2].floor, Some(3));
    }

    #[test]
    fn real_tieba_avatar_url_parsing_stays_intact() {
        assert_eq!(
            avatar("tb.1.real_user"),
            "https://himg.bdimg.com/sys/portrait/item/tb.1.real_user"
        );
        assert_eq!(avatar(""), "");
    }

    #[test]
    fn messages_parse_cid_honestly_without_fabricating_from_post_id() {
        let payload = serde_json::json!({
            "reply_list": [
                {
                    "thread_id": 3001,
                    "post_id": 30012,
                    "comment_id": 50001,
                    "is_floor": 1,
                    "forum_id": 1001,
                    "fname": "城市漫游",
                    "title": "标题",
                    "content": "楼中楼回复",
                    "replyer": { "name_show": "小月", "portrait": "tb.1.luna" },
                    "time": 1790080600
                },
                {
                    "thread_id": 3001,
                    "post_id": 30012,
                    "comment_id": 30012,
                    "is_floor": 0,
                    "forum_id": 1001,
                    "fname": "城市漫游",
                    "title": "标题",
                    "content": "与 post_id 相同不应伪造",
                    "replyer": { "name_show": "小月", "portrait": "tb.1.luna" },
                    "time": 1790080601
                },
                {
                    "thread_id": 3001,
                    "post_id": 30012,
                    "quote_pid": 50002,
                    "is_floor": 1,
                    "forum_id": 1001,
                    "fname": "城市漫游",
                    "title": "标题",
                    "content": "quote_pid 在楼中楼有效",
                    "replyer": { "name_show": "小月", "portrait": "tb.1.luna" },
                    "time": 1790080602
                },
                {
                    "thread_id": 3001,
                    "post_id": 30012,
                    "quote_pid": 30010,
                    "is_floor": 0,
                    "forum_id": 1001,
                    "fname": "城市漫游",
                    "title": "标题",
                    "content": "普通楼层引用不当作楼中楼 cid",
                    "replyer": { "name_show": "小月", "portrait": "tb.1.luna" },
                    "time": 1790080603
                }
            ],
            "page": { "has_more": 0 }
        });
        let page = message_page(&payload, "reply", 1).unwrap();
        assert_eq!(page.items.len(), 4);
        assert_eq!(page.items[0].cid, Some(50001));
        assert_eq!(page.items[0].id, "reply:3001:30012:50001");
        assert_eq!(page.items[1].cid, None);
        assert_eq!(page.items[1].id, "reply:3001:30012");
        assert_eq!(page.items[2].cid, Some(50002));
        assert_eq!(page.items[3].cid, None);
    }

    #[test]
    fn thread_filters_cross_forum_and_live_injections_without_dropping_normal_or_pinned() {
        let base_thread = |id: i64| w::Thread {
            id,
            title: format!("帖子 {id}"),
            fid: 9900001,
            ..Default::default()
        };

        // 正常本吧帖与置顶帖（上游常规帖子 fname 常为空串）必须保留
        assert!(thread(&base_thread(101), 9900001, "示例讨论", &[]).is_some());
        let mut pinned = base_thread(102);
        pinned.is_top = 1;
        pinned.fname = "示例讨论".into();
        assert!(thread(&pinned, 9900001, "示例讨论", &[]).is_some());

        // 大小写不敏感匹配 fname（例如 nba / NBA）
        let mut same_ci = w::Thread {
            id: 103,
            title: "same ci".into(),
            fid: 46,
            fname: "NBA".into(),
            ..Default::default()
        };
        assert!(thread(&same_ci, 46, "nba", &[]).is_some());

        // 跨吧 fid 不一致（例如 other_forum=9900099 出现在 示例讨论=9900001）必须丢弃
        let mut cross_fid = base_thread(201);
        cross_fid.fid = 9900099;
        assert!(thread(&cross_fid, 9900001, "示例讨论", &[]).is_none());

        // 跨吧 fname 不一致（即使 fid=0 或匹配）必须丢弃
        same_ci.fname = "dota2".into();
        same_ci.fid = 9900001;
        assert!(thread(&same_ci, 9900001, "示例讨论", &[]).is_none());

        // 语音房 / 直播引流注入帖（实抓 tag 113 ala_info 存在且 tag 27 被伪装为本吧 fid）必须丢弃
        let mut ala_spam = base_thread(202);
        ala_spam.ala_info = Some(w::AlaInfo {
            live_id: 11762342356,
        });
        assert!(thread(&ala_spam, 9900001, "示例讨论", &[]).is_none());

        // livepost 直播帖与广告帖必须丢弃
        let mut livepost = base_thread(203);
        livepost.is_livepost = 1;
        assert!(thread(&livepost, 9900001, "示例讨论", &[]).is_none());
        let mut ad = base_thread(204);
        ad.is_ad = 1;
        assert!(thread(&ad, 9900001, "示例讨论", &[]).is_none());
    }

    #[test]
    fn content_renders_emoticons_and_strips_raw_video_urls() {
        let parts = vec![
            w::Fragment {
                kind: 0,
                text: "前文".into(),
                ..Default::default()
            },
            // kind=2 有上游中文 c 字段时优先使用
            w::Fragment {
                kind: 2,
                text: "image_emoticon25".into(),
                c: "滑稽".into(),
                ..Default::default()
            },
            // kind=2 缺失 c 时回退查内置表
            w::Fragment {
                kind: 2,
                text: "image_emoticon22".into(),
                ..Default::default()
            },
            w::Fragment {
                kind: 2,
                text: "image_emoticon".into(),
                ..Default::default()
            },
            // kind=2 未知编号兜底 [表情]
            w::Fragment {
                kind: 2,
                text: "image_emoticon999".into(),
                ..Default::default()
            },
            // 普通文本里残留的裸表情代码也要还原
            w::Fragment {
                kind: 0,
                text: " 哈哈image_emoticon3呵呵 foo_image_emoticon22 ".into(),
                ..Default::default()
            },
            // 普通图片先收入，随后相同封面 URL 的视频片段应去重
            w::Fragment {
                kind: 3,
                src: "https://tiebapic.baidu.com/cover.jpg".into(),
                origin_src: "https://tiebapic.baidu.com/cover.jpg".into(),
                width: 640,
                height: 360,
                ..Default::default()
            },
            w::Fragment {
                kind: 5,
                text: "https://tieba.baidu.com/mo/q/movideo/page?thumbnail=abc".into(),
                link: "http://tb-video.bdstatic.com/tieba-smallvideo-transcode-cae/demo.mp4?t=1"
                    .into(),
                src: "https://tiebapic.baidu.com/cover.jpg".into(),
                origin_src: "https://tiebapic.baidu.com/cover.jpg".into(),
                ..Default::default()
            },
            // 另一个视频带不同封面图，应追加封面图
            w::Fragment {
                kind: 5,
                link: "http://tb-video.bdstatic.com/tieba-smallvideo-transcode-crf/demo2.mp4"
                    .into(),
                src: "https://tiebapic.baidu.com/cover2.jpg".into(),
                ..Default::default()
            },
            // 非视频段裸露的转码直链也应规范化为 [视频]
            w::Fragment {
                kind: 0,
                text: " 看这里 http://tb-video.bdstatic.com/tieba-smallvideo-transcode-cae/raw.mp4?a=1&b=2 结束".into(),
                ..Default::default()
            },
        ];

        let (rendered, images, videos) = content(&parts);
        assert_eq!(
            rendered,
            "前文[滑稽][笑眼][呵呵][表情] 哈哈[吐舌]呵呵 foo_image_emoticon22  看这里 [视频] 结束"
        );
        assert!(!rendered.contains("tb-video.bdstatic.com"));
        assert!(!rendered.contains("movideo/page"));
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].origin_url, "https://tiebapic.baidu.com/cover.jpg");
        assert_eq!(videos.len(), 2);
        assert_eq!(
            videos[0].url,
            "http://tb-video.bdstatic.com/tieba-smallvideo-transcode-cae/demo.mp4?t=1"
        );
        assert_eq!(
            videos[0].cover_url,
            "https://tiebapic.baidu.com/cover.jpg"
        );
        assert_eq!(
            videos[1].url,
            "http://tb-video.bdstatic.com/tieba-smallvideo-transcode-crf/demo2.mp4"
        );
        assert_eq!(
            videos[1].cover_url,
            "https://tiebapic.baidu.com/cover2.jpg"
        );
    }

    #[test]
    fn message_unread_includes_bookmark_without_changing_total() {
        let raw = serde_json::json!({
            "message": {
                "replyme": "2",
                "atme": 1,
                "agree": 3,
                "fans": "4",
                "bookmark": "5",
                "pletter": 6
            }
        });
        let summary = message_unread(&raw).unwrap();
        assert_eq!(summary.reply_me, 2);
        assert_eq!(summary.at_me, 1);
        assert_eq!(summary.agree, 3);
        assert_eq!(summary.fans, 4);
        assert_eq!(summary.bookmark, 5);
        assert_eq!(summary.private_msg, Some(6));
        assert_eq!(summary.total, 16);
    }

    #[test]
    fn feed_forum_preserves_real_counters() {
        let wire = w::FeedForum {
            id: 9900001,
            name: "示例讨论".into(),
            level_name: String::new(),
            member_num: 32213,
            thread_num: 7152,
            post_num: 345717,
            cur_score: 0,
            levelup_score: 0,
            good_classify: vec![],
            slogan: String::new(),
            level_id: 0,
        };
        let f = feed_forum(&wire);
        assert_eq!(f.fid, 9900001);
        assert_eq!(f.fname, "示例讨论");
        assert_eq!(f.member_num, 32213);
        assert_eq!(f.thread_num, 7152);
        assert_eq!(f.post_num, 345717);
    }

    #[test]
    fn sign_forum_list_parses_string_and_number_fields_and_clamps_step() {
        let raw = serde_json::json!({
            "error_code": "0",
            "can_use": "1",
            "msign_step_num": "120",
            "svip_is_sign": 1,
            "today_exp": "42",
            "forum_info": [
                {
                    "forum_id": "1001",
                    "forum_name": "测试一",
                    "is_sign_in": "1",
                    "user_level": "12",
                    "user_exp": "6000",
                    "need_exp": "10000",
                    "cont_sign_num": "15",
                    "avatar": "https://img.example/a.png",
                    "user_level_name": "中级粉丝"
                },
                {
                    "forum_id": 1002,
                    "forum_name": "测试二",
                    "is_sign_in": 0,
                    "user_level": 3,
                    "user_exp": 20,
                    "need_exp": 50,
                    "cont_sign_num": 0,
                    "avatar": "",
                    "user_level_name": "初级粉丝"
                },
                {
                    "forum_id": 0,
                    "forum_name": "无效吧"
                }
            ]
        });
        let snap = sign_forum_list(&raw).unwrap();
        assert!(snap.can_use);
        assert_eq!(snap.msign_step_num, 50);
        assert!(snap.svip_is_sign);
        assert_eq!(snap.today_exp, 42);
        assert_eq!(snap.forums.len(), 2);
        assert!(snap.forums[0].is_sign_in);
        assert_eq!(snap.forums[0].fid, 1001);
        assert_eq!(snap.forums[0].user_level, 12);
        assert_eq!(snap.forums[0].cont_sign_num, 15);
        assert!(!snap.forums[1].is_sign_in);
        assert_eq!(snap.forums[1].fid, 1002);

        let default_step = sign_forum_list(&serde_json::json!({"error_code": 0})).unwrap();
        assert_eq!(default_step.msign_step_num, 50);
        assert!(!default_step.can_use);
    }

    #[test]
    fn msign_outcomes_distinguishes_signed_already_and_errors() {
        let raw = serde_json::json!({
            "error_code": 0,
            "info": [
                {
                    "forum_id": "1001",
                    "forum_name": "吧A",
                    "signed": "1",
                    "is_on": "1",
                    "is_filter": "0",
                    "sign_bonus_point": "8",
                    "error": {"errno": "0", "errmsg": "success"}
                },
                {
                    "forum_id": 1002,
                    "forum_name": "吧B",
                    "signed": 1,
                    "is_on": 1,
                    "error": {"errno": "160002", "usermsg": "已经签过了"}
                },
                {
                    "forum_id": 1003,
                    "forum_name": "吧C",
                    "signed": "0",
                    "is_on": "0",
                    "error": {"errno": "0"}
                },
                {
                    "forum_id": 1004,
                    "forum_name": "吧D",
                    "signed": "0",
                    "is_on": "1",
                    "error": {"errno": "340006", "usermsg": "需要验证"}
                }
            ]
        });
        let outcomes = msign_outcomes(&raw, &[1001, 1002, 1003, 1004, 1005]).unwrap();
        assert_eq!(outcomes.len(), 5);
        assert!(outcomes[0].ok && !outcomes[0].already_signed && outcomes[0].exp_gained == 8);
        assert!(outcomes[1].ok && outcomes[1].already_signed);
        assert!(!outcomes[2].ok && !outcomes[2].already_signed);
        assert!(!outcomes[3].ok && outcomes[3].message.contains("需要验证"));
        assert!(!outcomes[4].ok && outcomes[4].fid == 1005);
    }

    #[test]
    fn forum_meta_fallback_parses_counts_and_nav_tabs() {
        let raw = serde_json::json!({
            "no": 0,
            "data": {
                "forum": {
                    "member_num": "32213",
                    "post_num": 345717,
                    "thread_num": "7152"
                },
                "nav_tab_info": {
                    "tab_list": [
                        {"tab_id": "0", "tab_name": "全部", "tab_type": 0},
                        {"tab_id": 1, "tab_name": "精华", "tab_type": 1},
                        {"tab_id": 1, "tab_name": "精华", "tab_type": 1}
                    ]
                }
            }
        });
        let (m, p, t, tabs) = forum_meta_fallback(&raw).unwrap();
        assert_eq!((m, p, t), (32213, 345717, 7152));
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[1].tab_name, "精华");

        let menu_raw = serde_json::json!({
            "data": {
                "forum": {"member_num": 100, "post_num": 500},
                "nav_tab_info": {
                    "menu": [{"id": 2, "name": "视频"}]
                }
            }
        });
        let (m2, p2, t2, tabs2) = forum_meta_fallback(&menu_raw).unwrap();
        assert_eq!((m2, p2, t2), (100, 500, 0));
        assert_eq!(tabs2[0].tab_name, "视频");
    }

    #[test]
    fn search_posts_strips_html_highlight_and_respects_pagination() {
        let raw = serde_json::json!({
            "post_list": [
                {
                    "tid": "9001",
                    "pid": "9002",
                    "cid": "9003",
                    "fid": "1001",
                    "fname": "测试吧",
                    "title": "关于<em>Rust</em>与贴吧 &amp; 开发",
                    "content": "<b>高亮</b>内容&lt;ok&gt;",
                    "author": {"name_show": "小甲", "portrait": "tb.1.a?t=1"},
                    "is_floor": "1",
                    "is_replay": "1",
                    "time": "1700000000"
                }
            ],
            "page": {"has_more": 1, "total_num": 42}
        });
        let page = search_posts(&raw, 1, 20, None).unwrap();
        assert_eq!(page.items.len(), 1);
        assert!(page.has_more);
        assert_eq!(page.total_num, 42);
        let it = &page.items[0];
        assert_eq!(it.tid, 9001);
        assert_eq!(it.pid, 9002);
        assert_eq!(it.cid, Some(9003));
        assert_eq!(it.title, "关于Rust与贴吧 & 开发");
        assert_eq!(it.content, "高亮内容<ok>");
        assert_eq!(it.author_portrait, "tb.1.a");
        assert!(it.is_floor && it.is_reply);
    }

    #[test]
    fn agree_messages_uses_portrait_avatar_helper() {
        let raw = serde_json::json!({
            "has_more": "1",
            "agree_list": [
                {
                    "agreeer": {
                        "id": "555",
                        "name": "fallback_name",
                        "name_show": "展示昵称",
                        "portrait": "tb.1.demo?t=99"
                    },
                    "thread_info": {
                        "fid": "1001",
                        "fname": "测试吧",
                        "id": "777",
                        "title": "好帖子"
                    },
                    "thread_id": "777",
                    "post_id": "888",
                    "time": "1700000123",
                    "type": "1"
                }
            ]
        });
        let page = agree_messages(&raw, 1).unwrap();
        assert!(page.has_more);
        assert_eq!(page.items.len(), 1);
        let item = &page.items[0];
        assert_eq!(item.fid, 1001);
        assert_eq!(item.tid, 777);
        assert_eq!(item.pid, Some(888));
        assert_eq!(item.agreeer_name, "展示昵称");
        assert_eq!(item.agreeer_portrait, "tb.1.demo");
        assert_eq!(
            item.agreeer_avatar,
            "https://himg.bdimg.com/sys/portrait/item/tb.1.demo"
        );
    }

    #[test]
    fn official_bookmarks_parses_store_thread_and_flags() {
        let raw = serde_json::json!({
            "has_more": 0,
            "store_thread": [
                {
                    "thread_id": "12345",
                    "forum_id": "1001",
                    "forum_name": "测试吧",
                    "title": "收藏帖",
                    "author": {"name_show": "楼主甲", "portrait": "tb.1.lz?x=1"},
                    "last_pid": "67890",
                    "mark_status": "1",
                    "is_deleted": "0",
                    "last_time": "1700001000"
                },
                {
                    "thread_id": 12346,
                    "forum_name": "已删吧",
                    "title": "已删除收藏",
                    "author": "楼主乙",
                    "mark_status": 0,
                    "is_deleted": 1,
                    "last_time": 1700002000
                }
            ]
        });
        let page = official_bookmarks(&raw, 0, 20).unwrap();
        assert!(!page.has_more);
        assert_eq!(page.items.len(), 2);
        assert!(page.items[0].is_updated && !page.items[0].is_deleted);
        assert_eq!(page.items[0].author_portrait, "tb.1.lz");
        assert_eq!(page.items[0].last_pid, Some(67890));
        assert!(!page.items[1].is_updated && page.items[1].is_deleted);
        assert_eq!(page.items[1].author_name, "楼主乙");
    }

    #[test]
    fn send_private_message_response_handles_success_and_honest_degradation() {
        let ok = send_private_message_response(
            4986117562,
            &serde_json::json!({"errno": 0, "data": {"msgId": 999, "createTime": 1700000200000i64}}),
        );
        assert!(ok.sent && !ok.degraded);
        assert_eq!(ok.msg_id, Some(999));
        assert_eq!(ok.created_at, Some(1700000200));
        assert!(ok.fallback_url.is_none());

        let degraded = send_private_message_response(
            4986117562,
            &serde_json::json!({"errno": 110004, "errmsg": "need web session"}),
        );
        assert!(!degraded.sent && degraded.degraded);
        assert!(degraded.reason.unwrap().contains("独立账号空间"));
        assert_eq!(
            degraded.fallback_url.as_deref(),
            Some("https://tieba.baidu.com/im/pcmsg/index?chatUid=4986117562")
        );
    }

    #[test]
    fn personalized_feed_filters_ads_live_and_deleted_items() {
        let payload = serde_json::json!({
            "has_more": 1,
            "thread_list": [
                {
                    "tid": 1001,
                    "fid": 50,
                    "fname": "摄影",
                    "title": "广告帖",
                    "is_tiebaplus_ad": 1,
                    "author": { "name_show": "商家", "portrait": "tb.1.ad" }
                },
                {
                    "tid": 1002,
                    "fid": 50,
                    "fname": "摄影",
                    "title": "信息流推广",
                    "is_ad": 1
                },
                {
                    "tid": 1003,
                    "fid": 50,
                    "fname": "摄影",
                    "title": "正在直播",
                    "is_livepost": 1
                },
                {
                    "tid": 1004,
                    "fid": 50,
                    "fname": "摄影",
                    "title": "主播开播啦",
                    "author": { "name_show": "主播", "ala_info": { "live_status": 1 } }
                },
                {
                    "tid": 1005,
                    "fid": 50,
                    "fname": "摄影",
                    "title": "作者直播中",
                    "author": { "name_show": "主播2", "ala_live_info": { "live_status": 2 } }
                },
                {
                    "tid": 1006,
                    "fid": 50,
                    "fname": "摄影",
                    "title": "已删帖",
                    "is_deleted": 1
                },
                {
                    "tid": 1007,
                    "fid": 50,
                    "fname": "摄影",
                    "title": "   ",
                    "first_post_content": []
                },
                {
                    "tid": 2001,
                    "fid": 66,
                    "fname": "摄影",
                    "title": "晨光下的老街道",
                    "first_post_content": [
                        { "type": 0, "text": "35mm 定焦" },
                        { "type": 0, "text": "直出色彩太舒服了" }
                    ],
                    "author": { "name_show": "林间快门", "portrait": "tb.1.real1" },
                    "reply_num": 42,
                    "agree": { "agree_num": 199 },
                    "view_num": 3200,
                    "create_time": 1700000000,
                    "last_time_int": 1700003600,
                    "is_good": 1,
                    "media": [
                        { "src_pic": "https://img.example/1.jpg" },
                        { "big_pic": "https://img.example/2.jpg" },
                        { "origin_pic": "https://img.example/3.jpg" },
                        { "origin_pic": "https://img.example/4.jpg" }
                    ]
                }
            ]
        });

        let page = personalized_feed(&payload, 1).unwrap();
        assert!(page.has_more);
        assert_eq!(page.page, 1);
        assert_eq!(page.items.len(), 1);
        let item = &page.items[0];
        assert_eq!(item.tid, 2001);
        assert_eq!(item.fid, 66);
        assert_eq!(item.fname, "摄影");
        assert_eq!(item.title, "晨光下的老街道");
        assert_eq!(item.excerpt, "35mm 定焦直出色彩太舒服了");
        assert_eq!(item.author_name, "林间快门");
        assert_eq!(item.author_portrait, "tb.1.real1");
        assert!(item.author_avatar.contains("tb.1.real1"));
        assert_eq!(item.reply_num, 42);
        assert_eq!(item.agree_num, 199);
        assert_eq!(item.view_num, 3200);
        assert!(item.is_good);
        assert_eq!(item.images.len(), 3);
    }

    #[test]
    fn enrich_user_card_reads_profile_stats_intro_and_svip() {
        let mut card = UserCard {
            portrait: "tb.1.me".into(),
            user_id: 1,
            tieba_uid: 100,
            user_name: "tester".into(),
            nick_name: "测试君".into(),
            avatar_url: String::new(),
            tb_age: "5.2".into(),
            ip_location: "上海".into(),
            intro: String::new(),
            post_num: 10,
            fan_num: 2,
            follow_num: 3,
            like_forum_num: 0,
            total_agree_num: 0,
            is_followed: false,
            sex: 0,
            is_svip: false,
            is_hide_posts: false,
            local_note: None,
            managed_forum_statuses: vec![],
            recent_posts: vec![],
            local_snapshots: vec![],
        };
        enrich_user_card_from_profile_json(
            &mut card,
            &serde_json::json!({
                "user": {
                    "intro": "保持热爱，奔赴山海",
                    "concern_num": "18",
                    "fans_num": 256,
                    "my_like_num": "42",
                    "post_num": "1024",
                    "total_agree_num": "9527",
                    "has_concerned": "1",
                    "sex": 2,
                    "vipInfo": { "v_status": "3", "v_type": "2" },
                    "is_vip": "1"
                }
            }),
        );
        assert_eq!(card.intro, "保持热爱，奔赴山海");
        assert_eq!(card.follow_num, 18);
        assert_eq!(card.fan_num, 256);
        assert_eq!(card.like_forum_num, 42);
        assert_eq!(card.post_num, 1024);
        assert_eq!(card.total_agree_num, 9527);
        assert!(card.is_followed);
        assert_eq!(card.sex, 2);
        assert!(card.is_svip);

        // 只有「对方是我的粉丝」时，不能误判为我已关注对方
        card.is_followed = false;
        enrich_user_card_from_profile_json(&mut card, &serde_json::json!({ "user": { "is_fans": 1 } }));
        assert!(!card.is_followed);
        enrich_user_card_from_profile_json(
            &mut card,
            &serde_json::json!({ "user": { "has_concerned": 0, "is_fans": 1 } }),
        );
        assert!(!card.is_followed);
        enrich_user_card_from_profile_json(&mut card, &serde_json::json!({ "user": { "is_like": "1" } }));
        assert!(card.is_followed);
    }

    #[test]
    fn movideo_page_url_is_cleaned_and_thumbnail_extracted() {
        let movideo_url = "https://tieba.baidu.com/mo/q/movideo/page?thumbnail=8618367adab44aed036e16eef51c8701a18bfb";
        assert!(is_tieba_video_url(movideo_url));
        assert!(is_tieba_video_url("http://M.TIEBA.COM/mo/q/movideo/page?a=1"));
        assert!(is_tieba_video_url("https://v.tieba.baidu.com/play/123"));
        assert!(is_tieba_video_url("http://vdn.baidu.com/stream/abc.mp4"));
        assert_eq!(replace_tieba_video_urls(movideo_url), "[视频]");

        // 1) personalized_feed: 纯 movideo/page 链接 -> 提取封面并清空孤立 [视频]
        let feed_json = serde_json::json!({
            "thread_list": [
                {
                    "id": 9001,
                    "fid": 100,
                    "fname": "测试吧",
                    "title": "精彩视频分享",
                    "abstract": [{ "type": 0, "text": movideo_url }],
                    "author": { "id": 1, "name_show": "作者甲", "portrait": "tb.1.a" }
                },
                {
                    "id": 9002,
                    "fid": 100,
                    "fname": "测试吧",
                    "title": "带URL缩略图的视频",
                    "abstract": [{ "type": 0, "text": "前文 https://m.tieba.com/mo/q/movideo/page?thumbnail=https%3A%2F%2Ftiebapic.baidu.com%2Fcover.jpg" }],
                    "author": { "id": 2, "name_show": "作者乙", "portrait": "tb.1.b" }
                },
                {
                    "id": 9003,
                    "fid": 100,
                    "fname": "测试吧",
                    "title": "仅 video_info 封面",
                    "abstract": [{ "type": 0, "text": "https://v.tieba.baidu.com/video/777" }],
                    "video_info": { "first_frame_cover": "https://tiebapic.baidu.com/first-frame.jpg" },
                    "author": { "id": 3, "name_show": "作者丙", "portrait": "tb.1.c" }
                }
            ]
        });
        let page = personalized_feed(&feed_json, 1).expect("feed should parse");
        assert_eq!(page.items.len(), 3);
        assert!(page.items[0].excerpt.is_empty());
        assert!(!page.items[0].excerpt.contains("movideo/page"));
        assert_eq!(
            page.items[0].images,
            vec!["https://tiebapic.baidu.com/forum/pic/item/8618367adab44aed036e16eef51c8701a18bfb.jpg"]
        );
        assert_eq!(page.items[1].excerpt, "前文 [视频]");
        assert_eq!(page.items[1].images, vec!["https://tiebapic.baidu.com/cover.jpg"]);
        assert!(page.items[2].excerpt.is_empty());
        assert_eq!(page.items[2].images, vec!["https://tiebapic.baidu.com/first-frame.jpg"]);

        // 2) thread(): protobuf 帖子列表片段中出现 movideo/page
        let proto_thread = w::Thread {
            id: 9004,
            fid: 100,
            title: "吧内视频帖".into(),
            first_post_content: vec![w::Fragment {
                kind: 1,
                text: movideo_url.into(),
                link: movideo_url.into(),
                ..Default::default()
            }],
            author: Some(w::User {
                id: 7,
                name: "u7".into(),
                name_show: "贴友七".into(),
                portrait: "tb.1.u7".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let summary = thread(&proto_thread, 100, "测试吧", &[]).expect("thread should parse");
        assert!(summary.snippet.is_empty());
        assert!(!summary.snippet.contains("movideo/page"));
        assert_eq!(summary.images.len(), 1);
        assert_eq!(
            summary.images[0].origin_url,
            "https://tiebapic.baidu.com/forum/pic/item/8618367adab44aed036e16eef51c8701a18bfb.jpg"
        );
    }

    #[test]
    fn agree_messages_supports_data_agree_list_and_agree_info_variants() {
        let v1 = serde_json::json!({
            "data": {
                "agree_list": [
                    {
                        "id": "501",
                        "type": 1,
                        "op_time": "1710000100",
                        "user_info": {
                            "user_id": "88",
                            "nick_name": "点赞网友",
                            "portrait": "tb.1.liker?t=1"
                        },
                        "post_info": {
                            "thread_id": "7001",
                            "post_id": "8001",
                            "forum_id": "100",
                            "forum_name": "示例吧",
                            "content": [{ "type": 0, "text": "回复内容片段" }]
                        }
                    }
                ],
                "has_more": 1
            }
        });
        let p1 = agree_messages(&v1, 1).expect("data.agree_list should parse");
        assert_eq!(p1.items.len(), 1);
        assert!(p1.has_more);
        assert_eq!(p1.items[0].tid, 7001);
        assert_eq!(p1.items[0].pid, Some(8001));
        assert_eq!(p1.items[0].fid, 100);
        assert_eq!(p1.items[0].fname, "示例吧");
        assert_eq!(p1.items[0].title, "回复内容片段");
        assert_eq!(p1.items[0].agreeer_uid, 88);
        assert_eq!(p1.items[0].agreeer_name, "点赞网友");
        assert_eq!(p1.items[0].agreeer_portrait, "tb.1.liker");

        let v2 = serde_json::json!({
            "agree_info": [
                {
                    "id": 502,
                    "agreeer": { "id": 99, "name_show": "老铁", "portrait": "tb.1.iron" },
                    "thread_info": { "id": 7002, "fid": 101, "fname": "次吧", "title": "主帖标题" },
                    "create_time": 1710000200
                }
            ],
            "has_more": 0
        });
        let p2 = agree_messages(&v2, 2).expect("agree_info should parse");
        assert_eq!(p2.items.len(), 1);
        assert!(!p2.has_more);
        assert_eq!(p2.items[0].tid, 7002);
        assert_eq!(p2.items[0].title, "主帖标题");
        assert_eq!(p2.items[0].agreeer_name, "老铁");
    }

