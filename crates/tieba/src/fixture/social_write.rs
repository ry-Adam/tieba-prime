use super::*;

impl FixtureTiebaClient {
    pub(super) async fn messages(&self, bduss: &str, kind: &str, p: u32) -> Result<TiebaMessagePage> {
        if bduss.is_empty() {
            return Err(TiebaError::remote(1));
        }
        if p == 0 {
            return Err(TiebaError::Invalid("页码无效"));
        }
        let mut page = TiebaMessagePage::empty(p);
        page.fetched_at = Utc::now().timestamp();
        if p > 1 || !is_primary_demo_account(bduss) {
            return Ok(page);
        }
        let state = self.state.read().await;
        for seed in MESSAGE_SEEDS.iter().filter(|m| m.kind == kind) {
            let author = state
                .users
                .iter()
                .find(|u| u.portrait == seed.author)
                .ok_or(TiebaError::Protocol("回放消息"))?;
            // 原帖已删除的记录仍保留贴吧信息，但标题无法取得
            let (forum_id, forum_name, title) = match state.thread(seed.tid) {
                Ok((board, d)) => (
                    board.info.fid,
                    board.info.fname.clone(),
                    d.thread.title.clone(),
                ),
                Err(_) => {
                    let board = state.board(1001)?;
                    (board.info.fid, board.info.fname.clone(), String::new())
                }
            };
            page.items.push(TiebaMessageItem {
                id: format!("{kind}:{}:{}:{}", seed.tid, seed.pid, author.user_id),
                kind: kind.into(),
                forum_id,
                forum_name,
                thread_id: seed.tid,
                post_id: seed.pid,
                cid: seed.cid,
                floor: None,
                title,
                content: seed.content.into(),
                quote_content: seed.quote.into(),
                quote_author: String::new(),
                author_name: author.nick_name.clone(),
                author_portrait: author.portrait.clone(),
                author_avatar: author.avatar_url.clone(),
                is_floor: seed.cid.is_some() || kind == "reply",
                created_at: seed.time,
                preserved_deleted: false,
                preserved_thread_deleted: false,
                preserved_at: None,
            });
        }
        Ok(page)
    }

    pub(super) async fn get_self_info_impl(&self, bduss: &str, _: Option<&str>) -> Result<SelfInfo> {
        let me = self.state.read().await.me.clone();
        Ok(if is_primary_demo_account(bduss) {
            me
        } else {
            alternate_demo_account(&me)
        })
    }

    pub(super) async fn get_message_unread_impl(&self, bduss: &str, _: bool) -> Result<MessageUnreadSummary> {
        let reply = self.messages(bduss, "reply", 1).await?.items.len() as u32;
        let at = self.messages(bduss, "at", 1).await?.items.len() as u32;
        // 样本与真实接口一致：拿不到私信数时明确保持未知
        Ok(MessageUnreadSummary::from_counts(reply, at, 0, 0, None))
    }

    pub(super) async fn get_reply_me_impl(&self, bduss: &str, p: u32, _: bool) -> Result<TiebaMessagePage> {
        self.messages(bduss, "reply", p).await
    }

    pub(super) async fn get_at_me_impl(&self, bduss: &str, p: u32, _: bool) -> Result<TiebaMessagePage> {
        self.messages(bduss, "at", p).await
    }

    pub(super) async fn get_private_contacts_impl(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        offset: u32,
    ) -> Result<PrivateMessageContactsResponse> {
        if offset > 0 {
            return Ok(PrivateMessageContactsResponse {
                contacts: vec![],
                has_more: false,
                next_offset: offset,
                total_unread: 2,
            });
        }
        let contacts = vec![
            PrivateMessageContact {
                uid: 4986117562,
                user_name: "demo_mod".into(),
                nick_name: "夜航星".into(),
                portrait: "tb.1.mock.pm1".into(),
                avatar_url: String::new(),
                unread: 2,
                last_msg_id: 359943136077,
                last_read_msg_id: 359943136055,
            },
            PrivateMessageContact {
                uid: 5012345678,
                user_name: "photo_share".into(),
                nick_name: "云端旅人".into(),
                portrait: "tb.1.mock.pm2".into(),
                avatar_url: String::new(),
                unread: 0,
                last_msg_id: 359943135010,
                last_read_msg_id: 359943135010,
            },
            PrivateMessageContact {
                uid: 5098765432,
                user_name: "app_only_user".into(),
                nick_name: "旧版受限会话".into(),
                portrait: "tb.1.mock.pm3".into(),
                avatar_url: String::new(),
                unread: 0,
                last_msg_id: 359943134001,
                last_read_msg_id: 359943134001,
            },
        ];
        Ok(PrivateMessageContactsResponse {
            total_unread: 2,
            has_more: false,
            next_offset: contacts.len() as u32,
            contacts,
        })
    }

    pub(super) async fn get_private_messages_impl(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        self_uid: i64,
        chat_uid: i64,
        cursor: i64,
    ) -> Result<PrivateMessageHistoryResponse> {
        if cursor <= 0 {
            return Ok(PrivateMessageHistoryResponse {
                chat_uid,
                messages: vec![],
                has_more: false,
                next_cursor: 0,
                limited_notice: None,
            });
        }
        let now = chrono::Utc::now().timestamp();
        match chat_uid {
            4986117562 => Ok(PrivateMessageHistoryResponse {
                chat_uid,
                messages: vec![
                    PrivateMessageItem {
                        msg_id: 359943136055,
                        from_uid: chat_uid,
                        is_self: false,
                        msg_type: 1,
                        kind: tieba_prime_domain::PrivateMessageKind::Text,
                        content: "你好，刚才发的那篇攻略帖需要补充来源吗？".into(),
                        image_url: None,
                        media: None,
                        created_at: now - 3600,
                    },
                    PrivateMessageItem {
                        msg_id: 359943136066,
                        from_uid: self_uid,
                        is_self: true,
                        msg_type: 1,
                        kind: tieba_prime_domain::PrivateMessageKind::Text,
                        content: "补充一下原始出处会更方便吧友核对，感谢！".into(),
                        image_url: None,
                        media: None,
                        created_at: now - 3000,
                    },
                    PrivateMessageItem {
                        msg_id: 359943136077,
                        from_uid: chat_uid,
                        is_self: false,
                        msg_type: 1,
                        kind: tieba_prime_domain::PrivateMessageKind::Text,
                        content: "好的，我这就去编辑补上。".into(),
                        image_url: None,
                        media: None,
                        created_at: now - 120,
                    },
                ],
                has_more: false,
                next_cursor: 359943136055,
                limited_notice: None,
            }),
            5012345678 => Ok(PrivateMessageHistoryResponse {
                chat_uid,
                messages: vec![
                    PrivateMessageItem {
                        msg_id: 359943135001,
                        from_uid: chat_uid,
                        is_self: false,
                        msg_type: 2,
                        kind: tieba_prime_domain::PrivateMessageKind::Image,
                        content: "[图片]".into(),
                        image_url: Some(fixture_demo_photo("pm_demo_1", "会话配图示例")),
                        media: Some(tieba_prime_domain::PrivateMessageMedia {
                            url: Some(fixture_demo_photo("pm_demo_1", "会话配图示例")),
                            thumb_url: Some(fixture_demo_photo("pm_demo_1", "会话配图示例")),
                            width: Some(640),
                            height: Some(480),
                            ..Default::default()
                        }),
                        created_at: now - 86400,
                    },
                    PrivateMessageItem {
                        msg_id: 359943135010,
                        from_uid: self_uid,
                        is_self: true,
                        msg_type: 1,
                        kind: tieba_prime_domain::PrivateMessageKind::Text,
                        content: "收到，清晰度不错。".into(),
                        image_url: None,
                        media: None,
                        created_at: now - 86000,
                    },
                ],
                has_more: false,
                next_cursor: 359943135001,
                limited_notice: None,
            }),
            5098765432 => Ok(PrivateMessageHistoryResponse {
                chat_uid,
                messages: vec![],
                has_more: false,
                next_cursor: 0,
                limited_notice: Some("该会话的近期消息仅在贴吧 App 端同步，旧版接口暂未返回".into()),
            }),
            _ => Ok(PrivateMessageHistoryResponse {
                chat_uid,
                messages: vec![],
                has_more: false,
                next_cursor: 0,
                limited_notice: None,
            }),
        }
    }

    pub(super) async fn mark_private_read_impl(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _self_uid: i64,
        _chat_uid: i64,
    ) -> Result<()> {
        Ok(())
    }

    pub(super) async fn qr_login_start_impl(&self) -> Result<QrLoginSession> {
        let sign = uuid::Uuid::new_v4().to_string();
        self.state
            .write()
            .await
            .qr
            .insert(sign.clone(), QrLoginStatus::Pending);
        Ok(qr_session(&sign, QrLoginStatus::Pending))
    }

    pub(super) async fn qr_login_poll_impl(&self, sign: &str) -> Result<QrLoginPoll> {
        let mut state = self.state.write().await;
        let mut credentials = None;
        let status = if sign.starts_with("expired-") {
            state.qr.remove(sign);
            QrLoginStatus::Expired
        } else {
            match state.qr.remove(sign) {
                Some(QrLoginStatus::Pending) => {
                    state.qr.insert(sign.into(), QrLoginStatus::Scanned);
                    QrLoginStatus::Scanned
                }
                Some(QrLoginStatus::Scanned) => {
                    credentials = Some(LoginCredentials {
                        bduss: "fixture".into(),
                        stoken: Some("fixture-stoken".into()),
                    });
                    QrLoginStatus::Confirmed
                }
                _ => QrLoginStatus::Expired,
            }
        };
        Ok(QrLoginPoll {
            session: qr_session(sign, status),
            credentials,
        })
    }

    pub(super) async fn sign_forum_impl(
        &self,
        fid: i64,
        _fname: &str,
        b: &str,
        _: Option<&str>,
    ) -> Result<SignForumOutcome> {
        self.guard.check_scope(fid)?;
        let mut s = self.state.write().await;
        let f = s.board_mut(fid)?;
        let key = format!("{b}:{}", chrono::Utc::now().format("%Y-%m-%d"));
        if !f.signed.insert(key) {
            return Ok(SignForumOutcome {
                status: SignForumStatus::AlreadySigned,
                exp_gain: 0,
                continuous_days: 7,
                rank: 128,
                message: "今日已签到".to_string(),
            });
        }
        Ok(SignForumOutcome {
            status: SignForumStatus::Success,
            exp_gain: 8,
            continuous_days: 7,
            rank: 128,
            message: "签到成功".to_string(),
        })
    }

    pub(super) async fn unfollow_forum_impl(&self, _: &str, _: Option<&str>, fid: i64, _: &str) -> Result<()> {
        self.guard.check_scope(fid)?;
        let mut s = self.state.write().await;
        let f = s.board_mut(fid)?;
        f.unfollowed = true;
        Ok(())
    }

    pub(super) async fn reply_thread_impl(
        &self,
        fid: i64,
        _fname: &str,
        tid: i64,
        content: &str,
        bduss: &str,
        _stoken: &str,
    ) -> Result<i64> {
        if fid <= 0 || tid <= 0 {
            return Err(TiebaError::Invalid("贴吧或帖子编号无效"));
        }
        if content.trim().is_empty() {
            return Err(TiebaError::Invalid("回复内容不能为空"));
        }
        self.guard.check_forum_write(fid)?;
        self.guard.check_target_write(fid, &tid.to_string())?;
        let mut s = self.state.write().await;
        if let Some(err) = s.reply_error.clone() {
            return Err(err);
        }
        let author = if is_primary_demo_account(bduss) {
            s.me.clone()
        } else {
            alternate_demo_account(&s.me)
        };
        let pid = s.next_pid;
        s.next_pid += 1;
        let b = s.board_mut(fid)?;
        if b.deleted.contains(&(tid, None)) {
            return Err(TiebaError::remote(310002));
        }
        let Some(detail) = b.threads.iter_mut().find(|t| t.thread.tid == tid) else {
            return Err(TiebaError::remote(310002));
        };
        let next_floor = detail.posts.iter().map(|p| p.floor).max().unwrap_or(0) + 1;
        let is_lz = detail.thread.author.portrait == author.portrait;
        detail.posts.push(PostItem {
            pid,
            tid,
            fid,
            floor: next_floor,
            author: AuthorBrief {
                portrait: author.portrait.clone(),
                user_id: author.user_id,
                tieba_uid: author.tieba_uid,
                user_name: author.user_name.clone(),
                nick_name: author.nick_name.clone(),
                avatar_url: author.avatar_url.clone(),
                level: 10,
                ip_location: "北京".to_string(),
                is_bawu: b.info.bawu_role != BawuRole::None,
                local_note: None,
            },
            content: content.trim().to_string(),
            images: Vec::new(),
            videos: Vec::new(),
            create_time: Utc::now().timestamp(),
            agree_num: 0,
            sub_comment_num: 0,
            comments: Vec::new(),
            is_thread_author: is_lz,
            badges: Vec::new(),
            display_mode: DisplayMode::Normal,
        });
        detail.thread.reply_num += 1;
        detail.total_pages = detail.posts.len().div_ceil(30).max(1) as u32;
        s.reply_calls.push((fid, tid, content.trim().to_string()));
        Ok(pid)
    }

    pub(super) async fn create_thread_impl(
        &self,
        fid: i64,
        fname: &str,
        title: &str,
        content: &str,
        bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<CreateThreadResult> {
        if fid <= 0 {
            return Err(TiebaError::Invalid("贴吧编号无效"));
        }
        if bduss.trim().is_empty() {
            return Err(TiebaError::Invalid("登录状态失效，请重新登录"));
        }
        self.guard.check_scope(fid)?;
        let title_text = title.trim();
        if title_text.is_empty() {
            return Err(TiebaError::Invalid("帖子标题不能为空"));
        }
        if title_text.chars().count() > 60 {
            return Err(TiebaError::Invalid("帖子标题不能超过 60 个字符"));
        }
        let body_text = content.trim();
        if body_text.is_empty() {
            return Err(TiebaError::Invalid("帖子正文不能为空"));
        }
        if body_text.chars().count() > 5000 {
            return Err(TiebaError::Invalid("帖子正文不能超过 5000 个字符"));
        }
        let mut s = self.state.write().await;
        let author = if is_primary_demo_account(bduss) {
            s.me.clone()
        } else {
            alternate_demo_account(&s.me)
        };
        let tid = s.next_tid;
        s.next_tid += 1;
        let pid = s.next_pid;
        s.next_pid += 1;
        let now = Utc::now().timestamp();
        let b = s.board_mut(fid)?;
        let resolved_fname = if fname.trim().trim_end_matches('吧').is_empty() {
            b.info.fname.clone()
        } else {
            fname.trim().trim_end_matches('吧').to_string()
        };
        let author_brief = AuthorBrief {
            portrait: author.portrait.clone(),
            user_id: author.user_id,
            tieba_uid: author.tieba_uid,
            user_name: author.user_name.clone(),
            nick_name: author.nick_name.clone(),
            avatar_url: author.avatar_url.clone(),
            level: 10,
            ip_location: "北京".to_string(),
            is_bawu: b.info.bawu_role != BawuRole::None,
            local_note: None,
        };
        let snippet: String = body_text.chars().take(120).collect();
        let thread = ThreadSummary {
            tid,
            fid,
            fname: resolved_fname.clone(),
            title: title_text.to_string(),
            snippet,
            author: author_brief.clone(),
            reply_num: 0,
            view_num: 1,
            agree_num: 0,
            create_time: now,
            last_time: now,
            is_top: false,
            is_good: false,
            is_ad: false,
            images: Vec::new(),
            badges: Vec::new(),
            display_mode: DisplayMode::Normal,
        };
        let first_post = PostItem {
            pid,
            tid,
            fid,
            floor: 1,
            author: author_brief,
            content: body_text.to_string(),
            images: Vec::new(),
            videos: Vec::new(),
            create_time: now,
            agree_num: 0,
            sub_comment_num: 0,
            comments: Vec::new(),
            is_thread_author: true,
            badges: Vec::new(),
            display_mode: DisplayMode::Normal,
        };
        b.threads.insert(
            0,
            ThreadDetail {
                thread,
                posts: vec![first_post],
                video: None,
                page: 1,
                total_pages: 1,
                has_more: false,
            },
        );
        b.info.thread_num += 1;
        b.info.post_num += 1;
        Ok(CreateThreadResult {
            tid,
            pid,
            fid,
            fname: resolved_fname,
            title: title_text.to_string(),
            message: "发帖成功".to_string(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn agree_impl(
        &self,
        fid: i64,
        tid: i64,
        pid: Option<i64>,
        _is_comment: bool,
        cancel: bool,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<AgreeResult> {
        self.guard.check_scope(fid)?;
        // 首页推荐样例存放在 feed_threads，同步更新点赞数并按成功返回
        {
            let mut s = self.state.write().await;
            if let Some(detail) = s.feed_threads.iter_mut().find(|t| t.thread.tid == tid) {
                let delta = if cancel { -1 } else { 1 };
                if let Some(target_pid) = pid.filter(|p| *p > 0) {
                    if let Some(post) = detail.posts.iter_mut().find(|p| p.pid == target_pid) {
                        post.agree_num = (post.agree_num + delta).max(0);
                    }
                } else {
                    detail.thread.agree_num = (detail.thread.agree_num + delta).max(0);
                    if let Some(first) = detail.posts.first_mut() {
                        first.agree_num = (first.agree_num + delta).max(0);
                    }
                }
                return Ok(AgreeResult {
                    agreed: !cancel,
                    tid,
                    pid: pid.filter(|p| *p > 0),
                    message: if cancel { "已取消点赞" } else { "点赞成功" }.to_string(),
                });
            }
        }
        let mut s = self.state.write().await;
        let b = s.board_mut(fid)?;
        let Some(detail) = b.threads.iter_mut().find(|t| t.thread.tid == tid) else {
            return Err(TiebaError::remote(310002));
        };
        let delta = if cancel { -1 } else { 1 };
        if let Some(target_pid) = pid.filter(|p| *p > 0) {
            if let Some(post) = detail.posts.iter_mut().find(|p| p.pid == target_pid) {
                post.agree_num = (post.agree_num + delta).max(0);
            }
        } else {
            detail.thread.agree_num = (detail.thread.agree_num + delta).max(0);
        }
        Ok(AgreeResult {
            agreed: !cancel,
            tid,
            pid: pid.filter(|p| *p > 0),
            message: if cancel {
                "已取消点赞".to_string()
            } else {
                "点赞成功".to_string()
            },
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn reply_post_impl(
        &self,
        fid: i64,
        _fname: &str,
        tid: i64,
        content: &str,
        quote_id: Option<i64>,
        floor_num: Option<u32>,
        _reply_uid: Option<i64>,
        bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<ReplyThreadResult> {
        self.guard.check_scope(fid)?;
        let body = content.trim();
        if body.is_empty() {
            return Err(TiebaError::Invalid("回复内容不能为空"));
        }
        if body.chars().count() > 4000 {
            return Err(TiebaError::Invalid("回复内容不能超过 4000 字"));
        }
        let mut s = self.state.write().await;
        let author = if is_primary_demo_account(bduss) {
            s.me.clone()
        } else {
            alternate_demo_account(&s.me)
        };
        s.next_pid += 1;
        let pid = s.next_pid;
        let now = Utc::now().timestamp();
        let b = s.board_mut(fid)?;
        let Some(detail) = b.threads.iter_mut().find(|t| t.thread.tid == tid) else {
            return Err(TiebaError::remote(310002));
        };
        let author_brief = AuthorBrief {
            portrait: author.portrait.clone(),
            user_id: author.user_id,
            tieba_uid: author.tieba_uid,
            user_name: author.user_name.clone(),
            nick_name: author.nick_name.clone(),
            avatar_url: author.avatar_url.clone(),
            level: 10,
            ip_location: "北京".to_string(),
            is_bawu: b.info.bawu_role != BawuRole::None,
            local_note: None,
        };
        if let Some(qid) = quote_id.filter(|v| *v > 0) {
            if let Some(post) = detail.posts.iter_mut().find(|p| p.pid == qid) {
                post.comments.push(CommentItem {
                    cid: pid,
                    pid: qid,
                    tid,
                    author: author_brief,
                    content: body.to_string(),
                    create_time: now,
                    reply_to_portrait: None,
                    reply_to_name: None,
                    badges: Vec::new(),
                });
                post.sub_comment_num += 1;
            }
            detail.thread.reply_num += 1;
            return Ok(ReplyThreadResult {
                tid,
                pid: Some(pid),
                floor: floor_num,
                message: "楼中楼回复成功".to_string(),
                needs_captcha: false,
            });
        }
        let next_floor = detail.posts.iter().map(|p| p.floor).max().unwrap_or(0) + 1;
        let is_lz = detail.thread.author.portrait == author.portrait;
        detail.posts.push(PostItem {
            pid,
            tid,
            fid,
            floor: next_floor,
            author: author_brief,
            content: body.to_string(),
            images: Vec::new(),
            videos: Vec::new(),
            create_time: now,
            agree_num: 0,
            sub_comment_num: 0,
            comments: Vec::new(),
            is_thread_author: is_lz,
            badges: Vec::new(),
            display_mode: DisplayMode::Normal,
        });
        detail.thread.reply_num += 1;
        detail.total_pages = detail.posts.len().div_ceil(30).max(1) as u32;
        Ok(ReplyThreadResult {
            tid,
            pid: Some(pid),
            floor: Some(next_floor as u32),
            message: "回复成功".to_string(),
            needs_captcha: false,
        })
    }

    pub(super) async fn set_forum_follow_impl(
        &self,
        fid: i64,
        fname: &str,
        follow: bool,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<ForumFollowResult> {
        self.guard.check_scope(fid)?;
        let mut s = self.state.write().await;
        let b = s.board_mut(fid)?;
        b.unfollowed = !follow;
        let resolved = if fname.trim().is_empty() {
            b.info.fname.clone()
        } else {
            fname.trim().trim_end_matches('吧').trim().to_string()
        };
        Ok(ForumFollowResult {
            fid,
            fname: resolved,
            followed: follow,
            message: if follow {
                "关注成功".to_string()
            } else {
                "已取消关注".to_string()
            },
        })
    }

    pub(super) async fn get_agree_messages_impl(&self, _bduss: &str, page: u32) -> Result<TiebaAgreePage> {
        let s = self.state.read().await;
        let mut items = Vec::new();
        for b in s.boards.iter().take(2) {
            if let Some(t) = b.threads.first() {
                items.push(TiebaAgreeItem {
                    id: format!("agree:{}:{}", b.info.fid, t.thread.tid),
                    fid: b.info.fid,
                    fname: b.info.fname.clone(),
                    tid: t.thread.tid,
                    pid: t.posts.first().map(|p| p.pid),
                    title: t.thread.title.clone(),
                    agree_type: 1,
                    agreeer_uid: 300100 + b.info.fid,
                    agreeer_name: "路过的摄影师".to_string(),
                    agreeer_portrait: "tb.1.agreeer_demo".to_string(),
                    agreeer_avatar: fixture_user_avatar("tb.1.agreeer_demo", "路过的摄影师"),
                    created_at: Utc::now().timestamp() - b.info.fid,
                    preserved_deleted: false,
                    preserved_thread_deleted: false,
                    preserved_at: None,
                });
            }
        }
        let page = page.max(1);
        Ok(TiebaAgreePage {
            items: if page == 1 { items } else { Vec::new() },
            page,
            has_more: false,
        })
    }

    pub(super) async fn get_official_bookmarks_impl(
        &self,
        _bduss: &str,
        offset: u32,
        rn: u32,
    ) -> Result<OfficialBookmarkPage> {
        let s = self.state.read().await;
        let mut all = Vec::new();
        for b in &s.boards {
            for t in b.threads.iter().take(1) {
                all.push(OfficialBookmarkItem {
                    tid: t.thread.tid,
                    fid: b.info.fid,
                    fname: b.info.fname.clone(),
                    title: t.thread.title.clone(),
                    author_name: t.thread.author.nick_name.clone(),
                    author_portrait: t.thread.author.portrait.clone(),
                    last_pid: t.posts.last().map(|p| p.pid),
                    is_updated: all.is_empty(),
                    is_deleted: b.deleted.contains(&(t.thread.tid, None)),
                    update_time: t.thread.create_time,
                });
            }
        }
        let rn = rn.clamp(1, 50) as usize;
        let start = offset as usize;
        let end = (start + rn).min(all.len());
        let has_more = end < all.len();
        let items = if start < all.len() {
            all[start..end].to_vec()
        } else {
            Vec::new()
        };
        Ok(OfficialBookmarkPage {
            items,
            offset,
            has_more,
        })
    }

    pub(super) async fn send_private_message_impl(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        chat_uid: i64,
        content: &str,
    ) -> Result<SendPrivateMessageResponse> {
        if chat_uid <= 0 {
            return Err(TiebaError::Invalid("目标用户编号无效"));
        }
        if content.trim().is_empty() {
            return Err(TiebaError::Invalid("私信内容不能为空"));
        }
        self.guard.check_target_only(&chat_uid.to_string())?;
        // 演示环境：以 9999999 结尾的 uid 模拟上游受限降级，其余返回发送成功
        if chat_uid % 10_000_000 == 9_999_999 {
            return Ok(SendPrivateMessageResponse {
                sent: false,
                msg_id: None,
                created_at: None,
                degraded: true,
                reason: Some("当前会话受上游风控限制，请前往网页私信页发送".to_string()),
                fallback_url: Some(format!("https://tieba.baidu.com/im/pcmsg?un={chat_uid}")),
            });
        }
        let now = Utc::now().timestamp();
        Ok(SendPrivateMessageResponse {
            sent: true,
            msg_id: Some(now * 1000 + (chat_uid.abs() % 1000)),
            created_at: Some(now),
            degraded: false,
            reason: None,
            fallback_url: None,
        })
    }

    pub(super) async fn get_user_follows_impl(
        &self,
        user_id: i64,
        page: u32,
        _bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        if user_id <= 0 {
            return Err(TiebaError::Invalid("用户编号无效"));
        }
        let state = self.state.read().await;
        let all: Vec<UserSearchItem> = state
            .users
            .iter()
            .filter(|u| {
                if user_id == state.me.user_id {
                    state.followed_portraits.contains(&u.portrait)
                } else {
                    u.user_id != user_id
                }
            })
            .map(|u| UserSearchItem {
                user_id: u.user_id,
                user_name: u.user_name.clone(),
                nick_name: u.nick_name.clone(),
                portrait: u.portrait.clone(),
                tieba_uid: u.tieba_uid,
                avatar_url: u.avatar_url.clone(),
                intro: u.intro.clone(),
                fans_num: u.fan_num,
                tb_age: u.tb_age.clone(),
                ip_location: u.ip_location.clone(),
                match_kind: "exact".to_string(),
                match_source: None,
                aliases: Vec::new(),
                is_followed: u.is_followed,
            })
            .collect();
        let p = page.max(1) as usize;
        let rn = 20usize;
        let start = (p - 1) * rn;
        let end = (start + rn).min(all.len());
        let has_more = end < all.len();
        let items = if start < all.len() {
            all[start..end].to_vec()
        } else {
            Vec::new()
        };
        Ok(Page { items, has_more })
    }

    pub(super) async fn get_user_fans_impl(
        &self,
        user_id: i64,
        page: u32,
        _bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        if user_id <= 0 {
            return Err(TiebaError::Invalid("用户编号无效"));
        }
        let state = self.state.read().await;
        let all: Vec<UserSearchItem> = state
            .users
            .iter()
            .filter(|u| u.user_id != user_id)
            .map(|u| UserSearchItem {
                user_id: u.user_id,
                user_name: u.user_name.clone(),
                nick_name: u.nick_name.clone(),
                portrait: u.portrait.clone(),
                tieba_uid: u.tieba_uid,
                avatar_url: u.avatar_url.clone(),
                intro: u.intro.clone(),
                fans_num: u.fan_num,
                tb_age: u.tb_age.clone(),
                ip_location: u.ip_location.clone(),
                match_kind: "exact".to_string(),
                match_source: None,
                aliases: Vec::new(),
                is_followed: u.is_followed,
            })
            .collect();
        let p = page.max(1) as usize;
        let rn = 20usize;
        let start = (p - 1) * rn;
        let end = (start + rn).min(all.len());
        let has_more = end < all.len();
        let items = if start < all.len() {
            all[start..end].to_vec()
        } else {
            Vec::new()
        };
        Ok(Page { items, has_more })
    }

    pub(super) async fn follow_user_impl(
        &self,
        bduss: &str,
        target_portrait: &str,
        follow: bool,
    ) -> Result<()> {
        if bduss.trim().is_empty() {
            return Err(TiebaError::remote(1));
        }
        let portrait = parse::clean(target_portrait);
        if portrait.is_empty() {
            return Err(TiebaError::Invalid("目标用户头像标识无效"));
        }
        self.guard.check_target_only(&portrait)?;
        let mut state = self.state.write().await;
        if follow {
            state.followed_portraits.insert(portrait.clone());
        } else {
            state.followed_portraits.remove(&portrait);
        }
        if let Some(u) = state.users.iter_mut().find(|u| u.portrait == portrait) {
            let was = u.is_followed;
            u.is_followed = follow;
            if follow && !was {
                u.fan_num += 1;
            } else if !follow && was && u.fan_num > 0 {
                u.fan_num -= 1;
            }
        }
        Ok(())
    }

    pub(super) async fn get_official_notices_impl(
        &self,
        bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<OfficialNoticesPage> {
        if bduss.trim().is_empty() {
            return Ok(OfficialNoticesPage::default());
        }
        let now = Utc::now();
        let items = vec![
            OfficialNoticeItem {
                id: "fixture:bazhu:1".into(),
                category: "bazhu".into(),
                title: "吧主关键词待处理提醒".into(),
                content: "您在示例讨论吧有一条含有关键词内容待处理，请及时前往吧务后台核验。".into(),
                forum_name: "示例讨论".into(),
                fid: 1001,
                tid: 90001,
                cover_url: String::new(),
                link_url: String::new(),
                created_at: now - chrono::Duration::minutes(12),
                unread: true,
            },
            OfficialNoticeItem {
                id: "fixture:broadcast:1".into(),
                category: "broadcast".into(),
                title: "摄影吧本周精选征集开始".into(),
                content: "欢迎各位吧友分享春雨街拍与器材使用心得，优质贴将收录精品区。".into(),
                forum_name: "摄影".into(),
                fid: 1002,
                tid: 0,
                cover_url: String::new(),
                link_url: String::new(),
                created_at: now - chrono::Duration::hours(2),
                unread: true,
            },
            OfficialNoticeItem {
                id: "fixture:station:1".into(),
                category: "station".into(),
                title: "站务消息：社区内容治理说明".into(),
                content: "请吧务团队按贴吧社区公约规范处理争议内容，并及时回复合理申诉。".into(),
                forum_name: String::new(),
                fid: 0,
                tid: 0,
                cover_url: String::new(),
                link_url: String::new(),
                created_at: now - chrono::Duration::hours(8),
                unread: false,
            },
            OfficialNoticeItem {
                id: "fixture:system:1".into(),
                category: "system".into(),
                title: "系统消息：登录环境校验通过".into(),
                content: "您的当前设备登录状态正常，已同步常用消息偏好。".into(),
                forum_name: String::new(),
                fid: 0,
                tid: 0,
                cover_url: String::new(),
                link_url: String::new(),
                created_at: now - chrono::Duration::days(1),
                unread: true,
            },
        ];
        Ok(crate::im::build_official_notices_page(items))
    }
}
