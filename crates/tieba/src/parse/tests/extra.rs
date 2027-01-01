use super::*;

    #[test]
    fn user_follow_and_fans_list_parse_variants() {
        let follows = user_follow_list(&serde_json::json!({
            "data": {
                "follow_list": [
                    { "id": "101", "name": "alice", "name_show": "爱丽丝", "portrait": "tb.1.alice?t=1", "intro": "你好", "fans_num": 12 }
                ],
                "has_more": 1
            }
        }))
        .expect("follow list");
        assert_eq!(follows.items.len(), 1);
        assert!(follows.has_more);
        assert_eq!(follows.items[0].portrait, "tb.1.alice");
        assert_eq!(follows.items[0].nick_name, "爱丽丝");

        let fans = user_fans_list(&serde_json::json!({
            "fans_list": [
                { "user_id": 202, "name": "bob", "nick_name": "鲍勃", "portrait": "tb.1.bob", "fans_num": "5" }
            ],
            "page": { "has_more": 0 }
        }))
        .expect("fans list");
        assert_eq!(fans.items.len(), 1);
        assert!(!fans.has_more);
        assert_eq!(fans.items[0].user_id, 202);
        assert_eq!(fans.items[0].fans_num, 5);
    }

    #[test]
    fn sign_forum_list_parses_object_groups_and_field_aliases() {
        let raw = serde_json::json!({
            "error_code": 0,
            "forum_info": {
                "non-gconforum": [
                    {
                        "id": "101",
                        "name": "测试一吧",
                        "is_sign": "1",
                        "level_id": "12",
                        "cur_score": "8800",
                        "levelup_score": "10000",
                        "sign_days": "15",
                        "level_name": "鎏金元老"
                    }
                ],
                "gconforum": [
                    {
                        "forum_id": 202,
                        "forum_name": "测试二吧",
                        "is_sign_in": 0,
                        "user_level": 6,
                        "user_exp": 820,
                        "need_exp": 1000,
                        "cont_sign_num": 3,
                        "user_level_name": "常驻吧友"
                    }
                ]
            }
        });
        let snap = sign_forum_list(&raw).unwrap();
        assert_eq!(snap.forums.len(), 2);
        let f1 = snap.forums.iter().find(|f| f.fid == 101).unwrap();
        assert!(f1.is_sign_in);
        assert_eq!(f1.user_level, 12);
        assert_eq!(f1.user_exp, 8800);
        assert_eq!(f1.need_exp, 10000);
        assert_eq!(f1.cont_sign_num, 15);
        assert_eq!(f1.user_level_name, "鎏金元老");
        let f2 = snap.forums.iter().find(|f| f.fid == 202).unwrap();
        assert!(!f2.is_sign_in);
        assert_eq!(f2.user_level, 6);
    }

    #[test]
    fn personalized_feed_reads_forum_and_hot_topic_fields() {
        let page = personalized_feed(
            &serde_json::json!({ "thread_list": [
                {
                    "tid": 1, "title": "甲", "is_liked": 1, "thread_share_num": "12",
                    "forum_info": { "avatar": "https://a/1.jpg", "member_num": "4.1W", "post_num": 88 },
                    "hot_topic": { "topic_id": "9", "topic_name": "话题", "idx_num": 3, "tag": 2 }
                },
                {
                    "tid": 2, "title": "乙", "forum_avatar": "https://a/2.jpg", "member_num": 5,
                    "agree_info": { "id": 77, "name": "点赞的人" }
                }
            ]}),
            1,
        )
        .unwrap();
        let first = &page.items[0];
        assert_eq!(first.forum_avatar, "https://a/1.jpg");
        assert_eq!((first.forum_member_num, first.forum_post_num), (41_000, 88));
        assert_eq!(first.share_num, 12);
        assert!(first.is_forum_followed);
        assert_eq!(
            (first.hot_topic_id, first.hot_topic_name.as_str(), first.hot_topic_rank),
            (9, "话题", 3)
        );
        assert_eq!(first.hot_topic_tag, "热议");
        let second = &page.items[1];
        assert_eq!(second.forum_avatar, "https://a/2.jpg");
        assert_eq!(second.forum_member_num, 5);
        assert!(!second.is_forum_followed);
        assert!(second.hot_topic_name.is_empty(), "点赞信息不得误当成话题");
    }

    #[test]
    fn hot_topics_support_both_layouts_and_sort_by_rank() {
        let nested = hot_topics(&serde_json::json!({ "errno": 0, "data": { "bang_topic": { "topic_list": [
            { "topic_id": 2, "topic_name": "第二", "idx_num": 2, "tag": 0, "discuss_num": 10 },
            { "topic_id": 1, "topic_name": "第一", "idx_num": 1, "tag": 1, "discuss_num": 20,
              "topic_pic": "https://a/p.jpg", "topic_desc": "简介" },
            { "topic_id": 3, "topic_name": "" }
        ]}}}));
        assert_eq!(nested.len(), 2);
        assert_eq!(nested[0].topic_name, "第一");
        assert_eq!(nested[0].tag, "最新上榜");
        assert_eq!(nested[0].cover_url, "https://a/p.jpg");
        assert!(nested[1].tag.is_empty());

        let many: Vec<_> = (0..40)
            .map(|i| serde_json::json!({ "topic_id": i + 1, "topic_name": format!("t{i}") }))
            .collect();
        let flat = hot_topics(&serde_json::json!({ "data": { "topic_list": many } }));
        assert_eq!(flat.len(), 30);
        assert_eq!(flat[0].rank, 1);
        assert!(hot_topics(&Value::Null).is_empty());
    }

    #[test]
    fn topic_detail_and_search_rows_fill_feed_cards() {
        let parts = hot_topic_parts(&serde_json::json!({ "data": {
            "topic_info": { "topic_id": "9", "topic_name": "话题", "topic_image": "https://a/c.jpg", "idx_num": 0 },
            "relate_forum": [{ "forum_id": 5, "forum_name": "测试", "member_num": 45085, "post_num": 632724 }],
            "relate_thread": {
                "page": { "has_more": 1 },
                "thread_list": [{ "thread_info": { "tid": 7, "title": "热议贴" } }],
                "feed_list": [{ "thread": { "tid": 8, "title": "话题流贴" } }, { "thread_info": { "tid": 7, "title": "重复贴" } }]
            },
            "feed_list": [{ "tid": 9, "title": "顶层流贴" }]
        }}));
        assert_eq!(parts.topic.unwrap().cover_url, "https://a/c.jpg");
        assert_eq!(parts.related_forums[0].member_num, 45085);
        assert_eq!(
            parts.threads.iter().map(|t| t.tid).collect::<Vec<_>>(),
            vec![7, 8, 9]
        );
        assert!(parts.has_more);

        let rows = serde_json::json!({ "data": { "post_list": [{
            "tid": "7011713355", "title": "<em>标题</em>", "content": "正文\n第二行", "create_time": 100,
            "modified_time": 200, "post_num": 33, "like_num": 88, "share_num": 1,
            "forum_id": 5, "forum_name": "测试",
            "forum_info": { "avatar": "https://a/f.jpg", "post_num": "63.3W", "concern_num": "4.5W" },
            "user": { "show_nickname": "昵称", "portrait": "https://h/sys/portrait/item/tb.1.abc?t=1" },
            "media": [{ "type": "pic", "small_pic": "https://a/s.jpg", "big_pic": "https://a/b.jpg" }]
        }]}});
        let card = &search_threads_as_feed(&rows)[0];
        assert_eq!(card.title, "标题");
        assert_eq!(card.excerpt, "正文 第二行");
        assert_eq!(card.author_portrait, "tb.1.abc");
        assert_eq!(card.images, ["https://a/s.jpg"]);
        assert_eq!((card.forum_member_num, card.forum_post_num), (45_000, 633_000));
        assert_eq!((card.reply_num, card.agree_num, card.last_time), (33, 88, 200));
        let found = &thread_search_results(&rows, None, None)[0];
        assert_eq!((found.fid, found.fname.as_str(), found.reply_num), (5, "测试", 33));
        assert_eq!(found.author_name, "昵称");
    }

    #[test]
    fn extract_feed_excerpt_normalizes_raw_image_emoticon_tokens() {
        let item = serde_json::json!({
            "first_post_content": [
                { "text": "下列选项中，你更支持哪一个？image_emoticon5 " },
                { "text": "（天帝镇楼）image_emoticon22 [image_emoticon1]" }
            ]
        });
        let excerpt = clean_feed_excerpt(&extract_raw_feed_excerpt(&item));
        assert!(!excerpt.contains("image_emoticon"), "excerpt={excerpt}");
        assert_eq!(excerpt, "下列选项中，你更支持哪一个？[酷] （天帝镇楼）[笑眼] [呵呵]");
    }

    #[test]
    fn extract_feed_excerpt_handles_bare_and_adjacent_image_emoticon() {
        // 复现真实贴吧信息流：`type: 2` 同时带 `text: "image_emoticon"` 与 `c: "呵呵"`，
        // 以及裸 `image_emoticon` 与连续 `image_emoticonimage_emoticon`
        let item_typed = serde_json::json!({
            "first_post_content": [
                { "type": 2, "text": "image_emoticon", "c": "呵呵" },
                { "type": 0, "text": "牢鹿真是小丑完了" },
                { "type": 2, "text": "image_emoticon", "c": "呵呵" },
                { "type": 2, "text": "image_emoticon25", "c": "滑稽" }
            ]
        });
        let excerpt_typed = clean_feed_excerpt(&extract_raw_feed_excerpt(&item_typed));
        assert!(!excerpt_typed.contains("image_emoticon"), "excerpt={excerpt_typed}");
        assert_eq!(excerpt_typed, "[呵呵]牢鹿真是小丑完了[呵呵][滑稽]");

        let item_raw = serde_json::json!({
            "abstract": "image_emoticon牢鹿真是小丑完了\nimage_emoticonimage_emoticon，实力不行"
        });
        let excerpt_raw = clean_feed_excerpt(&extract_raw_feed_excerpt(&item_raw));
        assert!(!excerpt_raw.contains("image_emoticon"), "excerpt={excerpt_raw}");
        assert_eq!(excerpt_raw, "[呵呵]牢鹿真是小丑完了 [呵呵][呵呵]，实力不行");
    }

    #[test]
    fn video_info_and_merge_deduplicate_cover_and_placeholder() {
        let info = w::VideoInfo {
            video_md5: Some("deadbeef".into()),
            video_url: Some("https://tb-video.bdstatic.com/tieba-smallvideo-transcode-crf/a.mp4".into()),
            thumbnail_url: Some("https://tiebapic.baidu.com/a-cover.jpg".into()),
            frame_thumbnail_url: None,
            video_duration: Some(42),
            video_width: Some(1280),
            video_height: Some(720),
        };
        let v = video_info_to_media(&info).expect("video_info should parse");
        assert_eq!(v.cover_url, "https://tiebapic.baidu.com/a-cover.jpg");
        assert_eq!(v.duration, Some(42));
        assert_eq!(v.width, Some(1280));
        assert_eq!(v.height, Some(720));

        let mut first = PostItem {
            pid: 1,
            tid: 1,
            fid: 1,
            floor: 1,
            author: AuthorBrief {
                portrait: "tb.1.a".into(),
                user_id: 1,
                tieba_uid: 1,
                user_name: "a".into(),
                nick_name: "a".into(),
                avatar_url: String::new(),
                level: 1,
                ip_location: String::new(),
                is_bawu: false,
                local_note: None,
            },
            content: "[视频]".into(),
            images: vec![MediaItem {
                thumb_url: "https://tiebapic.baidu.com/a-cover.jpg".into(),
                origin_url: "https://tiebapic.baidu.com/a-cover.jpg".into(),
                width: Some(1280),
                height: Some(720),
            }],
            videos: vec![],
            create_time: 1_700_000_000,
            agree_num: 0,
            sub_comment_num: 0,
            comments: vec![],
            is_thread_author: true,
            badges: vec![],
            display_mode: DisplayMode::Normal,
        };
        merge_thread_video_into_first_post(&mut first, &v);
        assert_eq!(first.videos.len(), 1);
        assert!(first.images.is_empty());
        assert!(first.content.is_empty());

        let jv = serde_json::json!({
            "video_info": {
                "video_url": "https://tb-video.bdstatic.com/b.m3u8",
                "thumbnail_url": "https://tiebapic.baidu.com/b-cover.jpg",
                "video_duration": 15,
                "video_width": 720,
                "video_height": 1280
            }
        });
        let parsed_j = video_from_json(&jv).expect("json video_info should parse");
        assert_eq!(parsed_j.url, "https://tb-video.bdstatic.com/b.m3u8");
        assert_eq!(parsed_j.duration, Some(15));
    }

    #[test]
    fn strip_upload_placeholders_removes_tieba_internal_tokens() {
        assert_eq!(
            clean_feed_excerpt("看看这个图 (_ImageToUpload_) 还有视频(_VideoToUpload_) 哈哈"),
            "看看这个图 还有视频 哈哈"
        );
        assert_eq!(
            sanitize_inline_tokens("正文(_ImageToUpload_)继续"),
            "正文继续"
        );
        // 合法括号内容不受影响
        assert_eq!(clean_feed_excerpt("测试 (_hello_) 保留"), "测试 (_hello_) 保留");
    }

    #[test]
    fn normalize_bawu_log_item_splits_glued_author_time_and_hides_raw_portrait() {
        let mut item = BawuLogItem {
            id: "post-1-1-0".into(),
            log_type: "post".into(),
            operator: "小吧主A".into(),
            target: "tb.1.abcdef123456".into(),
            action: "删帖".into(),
            detail: "用户名：郝晓庆99昵称：botty12月30日 12:58ai赋予了大家新的能力 (_ImageToUpload_)"
                .into(),
            operated_at: 1_700_000_000,
        };
        normalize_bawu_log_item(&mut item);
        assert_eq!(item.target, "botty（郝晓庆99）");
        assert!(!item.target.contains("tb.1."));
        assert_eq!(item.detail, "ai赋予了大家新的能力 · 12月30日 12:58");
    }

    #[test]
    fn clean_user_name_strips_dash_placeholder_and_panel_restores_real_name() {
        let u = w::User {
            id: 4242,
            portrait: "tb.1.deadbeef.DemoPortrait00001?t=123".into(),
            name: "-".into(),
            name_show: "示例昵称".into(),
            tieba_uid: "987654321".into(),
            priv_sets: Some(w::Privacy { post: 3 }),
            ..Default::default()
        };
        let parsed = card(&u).expect("card should parse");
        assert_eq!(parsed.user_name, "");
        assert!(!parsed.is_hide_posts, "不得再用 priv_sets.post == 3 误判隐藏动态");

        let panel_json = serde_json::json!({
            "no": 0,
            "error": "success",
            "data": {
                "portrait": "tb.1.deadbeef.DemoPortrait00001",
                "name": "demo_real_user",
                "show_nickname": "示例昵称",
                "name_show": "示例昵称"
            }
        });
        let panel = user_panel(&panel_json).expect("panel should parse");
        assert_eq!(panel.user_name, "demo_real_user");
        assert_eq!(panel.nick_name, "示例昵称");

        assert!(userpost_json_indicates_hidden(&serde_json::json!({
            "hide_post": 1,
            "post_list": []
        })));
        assert!(!userpost_json_indicates_hidden(&serde_json::json!({
            "hide_post": 0,
            "post_list": []
        })));
        assert!(!userpost_json_indicates_hidden(&serde_json::json!({
            "hide_post": 1,
            "post_list": [{"tid": 1}]
        })));
    }

    #[test]
    fn visually_blank_name_detects_variation_selectors_and_invisible_fillers() {
        for blank in [
            "",
            "   \t\n",
            "\u{FE01}\u{FE0F}\u{FE0E}\u{FE0F}",
            "\u{200B}\u{2800}",
            "\u{FEFF}\u{034F}\u{180E}",
            "\u{3164}\u{FFA0}\u{00AD}",
            "\u{E0100}\u{E01EF}",
        ] {
            assert!(is_visually_blank_name(blank), "expected blank: {blank:?}");
        }
        for visible in ["示例用户", "🔥", "A", "示例\u{FE0F}", "demo_user"] {
            assert!(
                !is_visually_blank_name(visible),
                "expected visible: {visible:?}"
            );
        }
        assert_eq!(
            display_name_fallback(
                "\u{FE01}\u{FE0F}\u{FE0E}\u{FE0F}",
                "demo_real_user",
                "tb.1.deadbeef.DemoPortrait00001",
                12345
            ),
            "demo_real_user"
        );
        assert_eq!(
            display_name_fallback(
                "\u{200B}\u{2800}",
                "-",
                "tb.1.deadbeef.DemoPortrait00001",
                12345
            ),
            "tb.1.deadbeef.DemoPortrait00001"
        );
        assert_eq!(display_name_fallback("", "", "", 12345), "12345");
    }

    #[test]
    fn video_info_decodes_real_wire_layout_and_falls_back_to_frame_thumbnail() {
        use prost::Message;

        fn push_ld_field(buf: &mut Vec<u8>, tag: u32, s: &str) {
            let key = (tag << 3) | 2;
            let mut k = key;
            while k >= 0x80 {
                buf.push(((k & 0x7F) as u8) | 0x80);
                k >>= 7;
            }
            buf.push(k as u8);
            buf.push(s.len() as u8);
            buf.extend_from_slice(s.as_bytes());
        }

        let mut wire = Vec::new();
        push_ld_field(&mut wire, 1, "abc123md5");
        push_ld_field(&mut wire, 2, "https://tb-video.bdstatic.com/real.mp4");
        // tag 3 = video_duration (varint = 42)
        wire.extend_from_slice(&[0x18, 42]);
        // tag 4 = video_width (varint = 1280)
        wire.extend_from_slice(&[0x20, 0x80, 0x0A]);
        // tag 5 = video_height (varint = 720)
        wire.extend_from_slice(&[0x28, 0xD0, 0x05]);
        // tag 6 = thumbnail_url (length-delimited string)
        push_ld_field(&mut wire, 6, "https://tiebapic.baidu.com/thumb.jpg");
        // tag 22 = frame_thumbnail_url (optional fallback)
        push_ld_field(&mut wire, 22, "https://tiebapic.baidu.com/frame.jpg");

        let decoded = w::VideoInfo::decode(&wire[..]).expect("real wire layout must decode");
        assert_eq!(decoded.video_md5.as_deref(), Some("abc123md5"));
        assert_eq!(
            decoded.video_url.as_deref(),
            Some("https://tb-video.bdstatic.com/real.mp4")
        );
        assert_eq!(decoded.video_duration, Some(42));
        assert_eq!(decoded.video_width, Some(1280));
        assert_eq!(decoded.video_height, Some(720));
        assert_eq!(
            decoded.thumbnail_url.as_deref(),
            Some("https://tiebapic.baidu.com/thumb.jpg")
        );
        assert_eq!(
            decoded.frame_thumbnail_url.as_deref(),
            Some("https://tiebapic.baidu.com/frame.jpg")
        );

        let media = video_info_to_media(&decoded).expect("should convert to VideoMedia");
        assert_eq!(media.cover_url, "https://tiebapic.baidu.com/thumb.jpg");
        assert_eq!(media.duration, Some(42));
        assert_eq!(media.width, Some(1280));
        assert_eq!(media.height, Some(720));

        // thumbnail_url 为空时回退到 tag 22 frame_thumbnail_url
        let mut fallback_wire = Vec::new();
        push_ld_field(&mut fallback_wire, 2, "https://tb-video.bdstatic.com/only-frame.mp4");
        fallback_wire.extend_from_slice(&[0x18, 9]);
        push_ld_field(&mut fallback_wire, 6, "   ");
        push_ld_field(&mut fallback_wire, 22, "https://tiebapic.baidu.com/fallback-frame.jpg");
        let fallback = w::VideoInfo::decode(&fallback_wire[..]).expect("fallback wire must decode");
        let fallback_media = video_info_to_media(&fallback).expect("fallback media should parse");
        assert_eq!(
            fallback_media.cover_url,
            "https://tiebapic.baidu.com/fallback-frame.jpg"
        );
        assert_eq!(fallback_media.duration, Some(9));

        // thread() 列表中 thumbnail_url 为空时也应回退到 frame_thumbnail_url
        let thread_wire = w::Thread {
            id: 777,
            title: "视频帖测试".into(),
            fname: "测试吧".into(),
            video_info: Some(fallback),
            ..Default::default()
        };
        let summary = thread(&thread_wire, 1, "测试吧", &[]).expect("thread summary should build");
        assert_eq!(
            summary.images.first().map(|m| m.origin_url.as_str()),
            Some("https://tiebapic.baidu.com/fallback-frame.jpg")
        );
    }

    #[test]
    fn video_url_and_thumbnail_helpers_never_panic_on_multibyte_utf8() {
        // 1. normalize_movideo_thumbnail: 中文/全角/Emoji 字节长度 >= 7/8
        for s in ["我爱你", "全角，。！", "😀😀", "中文abc", "https:/你"] {
            let _ = normalize_movideo_thumbnail(s);
        }
        assert_eq!(
            normalize_movideo_thumbnail("https://tiebapic.baidu.com/x.jpg"),
            Some("https://tiebapic.baidu.com/x.jpg".into())
        );
        assert_eq!(normalize_movideo_thumbnail("我爱你"), None);

        // 2. extract_movideo_cover_from_text: https:/ 后接中文、thumbnail 参数为中文/全角/Emoji
        for text in [
            "前缀https:/你后面",
            "https://tieba.baidu.com/mo/q/movideo/page?thumbnail=封面图测试啊",
            "https://tieba.baidu.com/mo/q/movideo/page?thumbnail=😀测试全角！",
            "https:/http://tieba.baidu.com/mo/q/movideo/page?thumbnail=http%3A%2F%2Ftiebapic.baidu.com%2Fok.jpg",
            "无协议中文文本！？",
        ] {
            let res = extract_movideo_cover_from_text(text);
            if text.contains("ok.jpg") {
                assert_eq!(res.as_deref(), Some("http://tiebapic.baidu.com/ok.jpg"));
            } else {
                assert!(res.is_none(), "unexpected cover for {text:?}: {res:?}");
            }
        }

        // 3. replace_tieba_video_urls: https:/ 后接中文、https:// 后接多字节中文域名/Emoji
        assert_eq!(replace_tieba_video_urls("前缀https:/中文后缀"), "前缀https:/中文后缀");
        assert_eq!(
            replace_tieba_video_urls("前https://中文视频链接测试啊"),
            "前https://中文视频链接测试啊"
        );
        assert_eq!(
            replace_tieba_video_urls("前https://😀😀😀😀😀😀😀😀😀"),
            "前https://😀😀😀😀😀😀😀😀😀"
        );
        assert_eq!(
            replace_tieba_video_urls("看视频：https://tb-video.bdstatic.com/a.mp4 哈哈"),
            "看视频：[视频] 哈哈"
        );
        assert_eq!(
            replace_tieba_video_urls("https:/http://tb-video.bdstatic.com/b.mp4"),
            "https:/[视频]"
        );
    }

    #[test]
    fn gbk_mojibake_signature_matches_real_operator_and_restores_name() {
        let member = BawuMember {
            user_id: 1,
            portrait: "tb.1.op".into(),
            user_name: "real_user".into(),
            nick_name: "炫狗汤浇地大神".into(),
            role: BawuRole::Manager,
        };
        assert_eq!(
            gbk_lossy_signature("炫狗汤浇地大神"),
            "鐐?嫍姹ゆ祰鍦板ぇ绁"
        );
        assert!(looks_like_gbk_mojibake("鐐?嫍姹ゆ祰鍦板ぇ绁"));
        assert!(!looks_like_gbk_mojibake("炫狗汤浇地大神"));
        assert_eq!(
            restore_operator_name("鐐?嫍姹ゆ祰鍦板ぇ绁", &[member]),
            Some("炫狗汤浇地大神".into())
        );

        // 无损 GBK 误解码 UTF-8 场景
        let (mojibake, _, _) = encoding_rs::GBK.decode("测试吧务".as_bytes());
        assert_eq!(
            recover_lossless_gbk_mojibake(&mojibake),
            Some("测试吧务".into())
        );
    }

    #[test]
    fn extract_forum_name_json_handles_nested_forum_info() {
        assert_eq!(
            extract_forum_name_json(&serde_json::json!({ "forum_name": "测试A" })),
            "测试A"
        );
        assert_eq!(
            extract_forum_name_json(&serde_json::json!({ "fname": "测试B" })),
            "测试B"
        );
        assert_eq!(
            extract_forum_name_json(&serde_json::json!({
                "forum_info": { "forum_name": "测试C", "forum_id": 42 }
            })),
            "测试C"
        );
        assert_eq!(
            extract_forum_id_json(&serde_json::json!({
                "forum_info": { "forum_name": "测试C", "forum_id": 42 }
            })),
            42
        );
    }

    #[test]
    fn keyword_identify_page_and_auto_config_parse_contract() {
        let resp = serde_json::json!({
            "no": 0,
            "error": "success",
            "data": {
                "tbs": "tbs_demo",
                "has_more": 1,
                "total": 2,
                "match_list": [
                    {
                        "type": 2,
                        "is_floor": 1,
                        "thread_id": 1001,
                        "post_id": 2002,
                        "sub_post_id": 3003,
                        "time": "2026-12-30",
                        "keywords": ["违禁词"],
                        "thread_info": { "title": "主题标题", "abstract": "主题摘要", "user_name": "楼主" },
                        "post_info": { "abstract": "楼层内容", "user_name": "层主" },
                        "sub_post_info": { "abstract": "楼中楼内容", "user_name": "回复人", "portrait": "tb.1.rep?t=1" }
                    }
                ]
            }
        });
        let page = keyword_identify_page(&resp, 1).unwrap();
        assert_eq!(page.page, 1);
        assert!(page.has_more);
        assert_eq!(page.total, 2);
        assert_eq!(page.tbs.as_deref(), Some("tbs_demo"));
        assert_eq!(page.items.len(), 1);

        let zero_total_resp = serde_json::json!({
            "no": 0,
            "data": {
                "has_more": 0,
                "total": 0,
                "match_list": [
                    { "type": 1, "thread_id": 5001, "post_id": 6001, "keywords": ["测试"] },
                    { "type": 1, "thread_id": 5002, "post_id": 6002, "keywords": ["测试"] }
                ]
            }
        });
        let zero_total_page = keyword_identify_page(&zero_total_resp, 1).unwrap();
        assert_eq!(zero_total_page.items.len(), 2);
        assert_eq!(zero_total_page.total, 2);
        let item = &page.items[0];
        assert_eq!(item.item_type, 3);
        assert_eq!(item.thread_id, 1001);
        assert_eq!(item.post_id, 2002);
        assert_eq!(item.sub_post_id, 3003);
        assert_eq!(item.title, "主题标题");
        assert_eq!(item.content, "楼中楼内容");
        assert_eq!(item.author_name, "回复人");
        assert_eq!(item.author_portrait, "tb.1.rep");
        assert_eq!(item.keywords, vec!["违禁词"]);

        let cfg = keyword_auto_config(&serde_json::json!({
            "no": 0,
            "data": {
                "keywords_list": ["广告", " ", "诈骗"],
                "low_keywords_list": ["代练"]
            }
        }))
        .unwrap();
        assert_eq!(cfg.keywords_list, vec!["广告", "诈骗"]);
        assert_eq!(cfg.low_keywords_list, vec!["代练"]);
    }

    #[test]
    fn strip_html_tags_keeps_math_comparisons_and_strips_valid_tags() {
        assert_eq!(strip_html_tags("1 < 2"), "1 < 2");
        assert_eq!(strip_html_tags("a < b > c"), "a < b > c");
        assert_eq!(
            strip_html_tags(r#"点击<a href="https://example.com">链接文本</a>查看<br/>详情"#),
            "点击链接文本查看详情"
        );
        assert_eq!(strip_html_tags("<em>关键词</em> 1 < 2"), "关键词 1 < 2");
        assert_eq!(strip_html_tags("前缀<!-- 注释 -->后缀"), "前缀后缀");
    }

    #[test]
    fn fragment_content_preserves_link_anchor_mentions_and_media_fallbacks() {
        let parts = vec![
            w::Fragment {
                kind: 1,
                text: "官网".into(),
                link: "https://example.org/docs".into(),
                ..Default::default()
            },
            w::Fragment {
                kind: 4,
                text: "贴友A".into(),
                uid: 42,
                ..Default::default()
            },
            w::Fragment {
                kind: 4,
                uid: 99,
                ..Default::default()
            },
            w::Fragment {
                kind: 10,
                ..Default::default()
            },
            w::Fragment {
                kind: 20,
                c: "捂脸".into(),
                ..Default::default()
            },
            w::Fragment {
                kind: 21,
                ..Default::default()
            },
        ];
        let (text, _, _) = content(&parts);
        assert!(text.contains("官网 (https://example.org/docs)"));
        assert!(text.contains("@贴友A"));
        assert!(text.contains("@用户(99)"));
        assert!(text.contains("[语音]"));
        assert!(text.contains("[表情:捂脸]"));
        assert!(text.contains("[卡片]"));
    }

    #[test]
    fn fragment_content_marks_titles_of_tieba_site_links_only() {
        let link = |text: &str, link: &str| w::Fragment {
            kind: 1,
            text: text.into(),
            link: link.into(),
            ..Default::default()
        };
        let (text, _, _) = content(&[
            link("某个贴子标题", "https://tieba.baidu.com/p/123456"),
            link("官网", "https://example.org/"),
        ]);
        assert!(text.contains("\u{2063}某个贴子标题 (https://tieba.baidu.com/p/123456)"));
        assert_eq!(text.matches('\u{2063}').count(), 1);
    }

    #[test]
    fn search_posts_sanitizes_bogus_total_and_empty_has_more() {
        let empty = search_posts(
            &serde_json::json!({
                "post_list": [],
                "page": { "total_num": 100_000_000, "has_more": 1 }
            }),
            1,
            20,
            None,
        )
        .unwrap();
        assert!(!empty.has_more);
        assert_eq!(empty.total_num, 0);

        let populated = search_posts(
            &serde_json::json!({
                "post_list": [{
                    "tid": 123,
                    "pid": 456,
                    "forum_id": 88,
                    "fname": "测试吧",
                    "content": "1 < 2 <em>匹配</em>",
                    "author": { "name_show": "甲" },
                    "author_portrait": "tb.1.fallback"
                }],
                "page": { "total_num": 100_000_000 }
            }),
            1,
            20,
            None,
        )
        .unwrap();
        assert!(!populated.has_more);
        assert_eq!(populated.total_num, 1);
        assert_eq!(populated.items[0].fid, 88);
        assert_eq!(populated.items[0].author_portrait, "tb.1.fallback");
        assert_eq!(populated.items[0].content, "1 < 2 匹配");
    }

    #[test]
    fn personalized_feed_and_hot_topic_has_more_are_accurate() {
        let feed = personalized_feed(
            &serde_json::json!({
                "thread_list": [{
                    "id": 901,
                    "title": "普通推荐",
                    "fname": "测试吧"
                }]
            }),
            1,
        )
        .unwrap();
        assert!(feed.has_more);

        let empty_topic = hot_topic_parts(&serde_json::json!({
            "data": {
                "topic_info": { "topic_id": 1, "topic_name": "话题" },
                "relate_thread": { "thread_list": [], "has_more": 1 }
            }
        }));
        assert!(!empty_topic.has_more);
        assert!(empty_topic.threads.is_empty());

        let more_topic = hot_topic_parts(&serde_json::json!({
            "data": {
                "topic_info": { "topic_id": 1, "topic_name": "话题" },
                "relate_thread": {
                    "thread_list": [{ "id": 100, "title": "热议贴" }],
                    "has_more": 1
                }
            }
        }));
        assert!(more_topic.has_more);
        assert_eq!(more_topic.threads.len(), 1);
    }

    #[test]
    fn general_tab_threads_populates_video_vote_and_repost_badges() {
        let (items, has_more, _) = general_tab_threads(
            &serde_json::json!({
                "has_more": 1,
                "general_list": [{
                    "id": 500,
                    "title": "复合帖",
                    "video_info": { "video_url": "https://example.org/v.mp4" },
                    "is_vote": 1,
                    "is_share_thread": 1
                }]
            }),
            12,
            "综合吧",
        );
        assert!(has_more);
        let labels: Vec<&str> = items[0].badges.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, vec!["视频", "投票", "转发"]);
    }

    #[test]
    fn msign_outcomes_preserves_error_code_with_message() {
        let out = msign_outcomes(
            &serde_json::json!({
                "error_code": 0,
                "info": [{
                    "forum_id": 10,
                    "forum_name": "测试吧",
                    "signed": 0,
                    "error": { "errno": 160008, "errmsg": "签到太快了" }
                }]
            }),
            &[10],
        )
        .unwrap();
        assert!(!out[0].ok);
        assert!(out[0].message.contains("签到太快了"));
        assert!(out[0].message.contains("160008"));
    }

    #[test]
    fn reply_list_extracts_fid_fallback() {
        let page = message_page(
            &serde_json::json!({
                "reply_list": [{
                    "thread_id": 11,
                    "post_id": 22,
                    "fid": 77,
                    "fname": "测试吧",
                    "content": "回复"
                }]
            }),
            "reply",
            1,
        )
        .unwrap();
        assert_eq!(page.items[0].forum_id, 77);
    }

    #[test]
    fn wire_decode_accepts_omitted_optional_submessages() {
        use prost::Message;
        let encoded_post = w::Post {
            id: 50,
            floor: 2,
            author_id: 7,
            sub_post_list: None,
            author: None,
            agree: None,
            ..Default::default()
        }
        .encode_to_vec();
        let decoded = w::Post::decode(encoded_post.as_slice()).unwrap();
        assert!(decoded.sub_post_list.is_none());
        assert!(decoded.author.is_none());
        assert!(decoded.agree.is_none());
    }
