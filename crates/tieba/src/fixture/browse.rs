use super::*;

impl FixtureTiebaClient {
    pub(super) async fn resolve_forum_impl(&self, name: &str, _: &str, _: Option<&str>) -> Result<Forum> {
        let names = forum_names(name)?;
        self.state
            .read()
            .await
            .boards
            .iter()
            .map(|f| &f.info)
            .filter(|f| names.contains(&f.fname))
            .max_by_key(|f| prefer_forum(f))
            .cloned()
            .ok_or(TiebaError::NotFound("贴吧"))
    }

    pub(super) async fn get_forum_detail_impl(&self, fid: i64, _: &str) -> Result<Forum> {
        Ok(self.state.read().await.board(fid)?.info.clone())
    }

    pub(super) async fn get_follow_forums_impl(&self, _: &str) -> Result<Vec<Forum>> {
        Ok(self
            .state
            .read()
            .await
            .boards
            .iter()
            .map(|f| f.info.clone())
            .collect())
    }

    pub(super) async fn get_bawu_info_impl(&self, fid: i64) -> Result<Vec<BawuMember>> {
        Ok(self.state.read().await.board(fid)?.members.clone())
    }

    pub(super) async fn get_threads_impl(
        &self,
        fid: i64,
        name: &str,
        p: u32,
        sort: i32,
        _: &str,
    ) -> Result<Page<ThreadSummary>> {
        let state = self.state.read().await;
        let f = state.board(fid)?;
        if !forum_names(name)?.contains(&f.info.fname) {
            return Err(TiebaError::Invalid("贴吧名称与编号不符"));
        }
        let mut list: Vec<_> = f.visible().map(|d| f.summary(d)).collect();
        list.sort_by_key(|t| {
            std::cmp::Reverse((
                t.is_top,
                match sort {
                    1 => t.create_time,
                    3 | 4 => t.agree_num,
                    _ => t.last_time,
                },
            ))
        });
        paginate(list, p, 30)
    }

    pub(super) async fn get_threads_with_query_impl(
        &self,
        fid: i64,
        name: &str,
        p: u32,
        sort: i32,
        query: &crate::gateway::ForumThreadsQuery,
        _: &str,
    ) -> Result<crate::gateway::ForumFeedResult> {
        let state = self.state.read().await;
        let f = state.board(fid)?;
        if !forum_names(name)?.contains(&f.info.fname) {
            return Err(TiebaError::Invalid("贴吧名称与编号不符"));
        }
        let mut list: Vec<ThreadSummary> = f
            .visible()
            .enumerate()
            .map(|(idx, d)| {
                let mut t = f.summary(d);
                if t.images.is_empty() && idx % 2 == 0 {
                    let key = format!("fix_{}_{}", fid, t.tid);
                    let label = t.title.chars().take(6).collect::<String>();
                    let url1 = fixture_demo_photo(&key, &label);
                    t.images.push(tieba_prime_domain::MediaItem {
                        thumb_url: url1.clone(),
                        origin_url: url1,
                        width: Some(640),
                        height: Some(480),
                    });
                    if idx % 4 == 0 {
                        let url2 = fixture_demo_photo(&format!("{key}_2"), "配图二");
                        t.images.push(tieba_prime_domain::MediaItem {
                            thumb_url: url2.clone(),
                            origin_url: url2,
                            width: Some(640),
                            height: Some(480),
                        });
                    }
                }
                if !t.is_good && idx % 3 == 0 {
                    t.is_good = true;
                }
                t
            })
            .collect();

        if let Some(tab_id) = query.tab_id.filter(|&id| id > 0) {
            list.retain(|t| match tab_id {
                101 => (t.tid.abs() % 2) == 0,
                102 => (t.tid.abs() % 3) == 1 || t.is_good,
                103 => (t.tid.abs() % 3) == 2 || !t.images.is_empty(),
                _ => true,
            });
        }

        if query.is_good || query.cid.is_some() {
            list.retain(|t| t.is_good);
            if let Some(cid) = query.cid.filter(|&c| c > 0) {
                let filtered: Vec<_> = list
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| ((*i as i32) % 3) + 1 == cid)
                    .map(|(_, t)| t.clone())
                    .collect();
                if !filtered.is_empty() {
                    list = filtered;
                }
            }
        }

        list.sort_by_key(|t| {
            std::cmp::Reverse((
                t.is_top,
                match sort {
                    1 => t.create_time,
                    3 | 4 => t.agree_num,
                    5 => t.reply_num.saturating_add(t.agree_num),
                    _ => t.last_time,
                },
            ))
        });

        let total_threads = f.visible().count() as i64;
        let meta = tieba_prime_domain::ForumFeedMeta {
            nav_tabs: vec![
                tieba_prime_domain::ForumNavTab {
                    tab_id: 1,
                    tab_name: "精华".into(),
                    tab_type: 1,
                    is_general_tab: false,
                },
                tieba_prime_domain::ForumNavTab {
                    tab_id: 2,
                    tab_name: "热门".into(),
                    tab_type: 0,
                    is_general_tab: false,
                },
                tieba_prime_domain::ForumNavTab {
                    tab_id: 3,
                    tab_name: "最新".into(),
                    tab_type: 0,
                    is_general_tab: false,
                },
                tieba_prime_domain::ForumNavTab {
                    tab_id: 101,
                    tab_name: "补档计划".into(),
                    tab_type: 20,
                    is_general_tab: true,
                },
                tieba_prime_domain::ForumNavTab {
                    tab_id: 102,
                    tab_name: "理论文章".into(),
                    tab_type: 20,
                    is_general_tab: true,
                },
                tieba_prime_domain::ForumNavTab {
                    tab_id: 103,
                    tab_name: "史料专区".into(),
                    tab_type: 20,
                    is_general_tab: true,
                },
            ],
            good_classifies: vec![
                tieba_prime_domain::ForumGoodClassify {
                    class_id: 1,
                    class_name: "深度长文".into(),
                },
                tieba_prime_domain::ForumGoodClassify {
                    class_id: 2,
                    class_name: "史料归档".into(),
                },
                tieba_prime_domain::ForumGoodClassify {
                    class_id: 3,
                    class_name: "图集精选".into(),
                },
            ],
            member_num: Some(128_400 + fid.abs() % 5000),
            post_num: Some(462_900 + total_threads * 12),
            thread_num: Some(total_threads.max(1)),
            slogan: Some("专注高质量讨论、深度整理与清爽无广告浏览".into()),
            avatar_url: (!f.info.avatar_url.trim().is_empty())
                .then(|| f.info.avatar_url.clone()),
            user_level: Some(tieba_prime_domain::ForumUserLevel {
                level_id: 9,
                level_name: "核心吧友".into(),
                cur_score: 1325,
                levelup_score: 2000,
            }),
        };

        Ok(crate::gateway::ForumFeedResult {
            page: paginate(list, p, 30)?,
            meta: Some(meta),
        })
    }

    pub(super) async fn get_posts_impl(&self, tid: i64, p: u32, lz: bool, b: &str) -> Result<ThreadDetail> {
        self.get_posts_sorted_impl(tid, p, lz, PostSort::Asc, b).await
    }

    pub(super) async fn get_posts_sorted_impl(
        &self,
        tid: i64,
        p: u32,
        lz: bool,
        sort: PostSort,
        _: &str,
    ) -> Result<ThreadDetail> {
        let sort_posts = |mut posts: Vec<PostItem>| {
            if sort == PostSort::Asc || posts.len() < 2 {
                return posts;
            }
            let mut op = Vec::new();
            let mut replies = Vec::with_capacity(posts.len());
            for item in posts.drain(..) {
                if item.floor == 1 {
                    op.push(item);
                } else {
                    replies.push(item);
                }
            }
            match sort {
                PostSort::Asc => {}
                PostSort::Desc => {
                    replies.sort_by_key(|x| std::cmp::Reverse(x.floor));
                }
                PostSort::Hot => {
                    replies.sort_by(|a, b| b.agree_num.cmp(&a.agree_num).then_with(|| a.floor.cmp(&b.floor)));
                }
            }
            op.extend(replies);
            op
        };
        let state = self.state.read().await;
        if let Ok((f, d)) = state.thread(tid) {
            let posts: Vec<_> = f
                .posts(d)
                .filter(|x| !lz || x.is_thread_author)
                .cloned()
                .map(|mut p| {
                    p.comments.retain(|c| f.has_comment(tid, c.cid));
                    p.comments.truncate(3);
                    p
                })
                .collect();
            let posts = sort_posts(posts);
            let total_pages = posts.len().div_ceil(30).max(1) as u32;
            let posts = paginate(posts, p, 30)?;
            return Ok(ThreadDetail {
                thread: f.summary(d),
                posts: posts.items,
                video: d.video.clone(),
                page: p,
                total_pages,
                has_more: posts.has_more,
            });
        }
        if let Some(d) = state.feed_thread(tid) {
            let posts: Vec<_> = d
                .posts
                .iter()
                .filter(|x| !lz || x.is_thread_author)
                .cloned()
                .collect();
            let posts = sort_posts(posts);
            let total_pages = posts.len().div_ceil(30).max(1) as u32;
            let posts = paginate(posts, p, 30)?;
            return Ok(ThreadDetail {
                thread: d.thread.clone(),
                posts: posts.items,
                video: d.video.clone(),
                page: p,
                total_pages,
                has_more: posts.has_more,
            });
        }
        Err(TiebaError::NotFound("帖子"))
    }

    pub(super) async fn get_comments_impl(&self, tid: i64, pid: i64, p: u32, _: &str) -> Result<Page<CommentItem>> {
        let state = self.state.read().await;
        if let Ok((f, d)) = state.thread(tid) {
            let post = f
                .posts(d)
                .find(|x| x.pid == pid)
                .ok_or(TiebaError::NotFound("楼层"))?;
            return paginate(
                post.comments
                    .iter()
                    .filter(|c| f.has_comment(tid, c.cid))
                    .cloned(),
                p,
                20,
            );
        }
        if let Some(d) = state.feed_thread(tid) {
            let post = d
                .posts
                .iter()
                .find(|x| x.pid == pid)
                .ok_or(TiebaError::NotFound("楼层"))?;
            return paginate(post.comments.iter().cloned(), p, 20);
        }
        Err(TiebaError::NotFound("帖子"))
    }

    pub(super) async fn resolve_user_impl(&self, q: &str, _: &str) -> Result<UserCard> {
        let state = self.state.read().await;
        let mut u = state.lookup(q)?.clone();
        u.recent_posts = state.history(&u, 1)?;
        for f in state
            .boards
            .iter()
            .filter(|f| matches!(f.info.bawu_role, BawuRole::Admin | BawuRole::Manager))
        {
            let block = f.blocks.iter().find(|e| e.user_id == u.user_id);
            let now_ts = Utc::now().timestamp();
            let block_info = block.map(|b| remaining_block_info(b, now_ts));
            u.managed_forum_statuses.push(UserForumStatus {
                fid: f.info.fid,
                fname: f.info.fname.clone(),
                bawu_account_id: "fixture".into(),
                bawu_role: f.info.bawu_role,
                max_block_days: state.me.max_block_days,
                is_target_bawu: role_for(&f.members, u.user_id, &u.portrait) != BawuRole::None,
                is_blocked: block.is_some(),
                block_days_left: block_info.and_then(|i| i.days_left),
                block_total_days: block_info.and_then(|i| i.total_days),
                block_end_time: block_info.and_then(|i| i.end_time),
                block_remaining_secs: block_info.and_then(|i| i.remaining_secs),
                loop_ban_task_id: None,
                is_whitelisted: false,
            });
        }
        Ok(u)
    }

    pub(super) async fn get_user_posts_impl(&self, q: &str, p: u32, _: &str) -> Result<Vec<ContentSnapshot>> {
        let state = self.state.read().await;
        state.history(state.lookup(q)?, p)
    }

    pub(super) async fn check_user_posts_hidden_impl(&self, q: &str, _: &str) -> Result<bool> {
        let state = self.state.read().await;
        Ok(state.lookup(q).is_ok_and(|u| u.is_hide_posts))
    }

    pub(super) async fn search_users_impl(&self, query: &str, _: &str) -> Result<Vec<UserSearchItem>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(vec![]);
        }
        let state = self.state.read().await;
        let direct = state.lookup(query).ok();
        let needle = query.to_lowercase();
        let mut results = Vec::new();
        for u in &state.users {
            let name = u.user_name.to_lowercase();
            let nick = u.nick_name.to_lowercase();
            let kind = if direct.is_some_and(|d| d.portrait == u.portrait)
                || name == needle
                || nick == needle
            {
                "exact"
            } else if name.contains(&needle) || nick.contains(&needle) {
                "fuzzy"
            } else {
                continue;
            };
            results.push(dossier::search_item(u, kind));
        }
        results.sort_by_key(|item| item.match_kind != "exact");
        Ok(results)
    }

    pub(super) async fn get_user_follow_forums_impl(
        &self,
        portrait: &str,
        user_id: i64,
        _: &str,
    ) -> Result<Vec<UserForumFootprint>> {
        let state = self.state.read().await;
        let Some(user) = state.users.iter().find(|u| {
            (user_id > 0 || !portrait.is_empty())
                && (user_id <= 0 || user_id == u.user_id)
                && (portrait.is_empty() || u.portrait == portrait)
        }) else {
            return Ok(vec![]);
        };
        if state.hidden_follow_user_ids.contains(&user.user_id) {
            return Ok(vec![]);
        }
        Ok(state
            .boards
            .iter()
            .filter_map(|board| board.levels.get(&user.user_id))
            .filter(|fp| fp.is_follow == Some(true))
            .cloned()
            .map(|mut fp| {
                fp.sources = vec![FootprintSource::PublicFollow];
                fp
            })
            .collect())
    }

    pub(super) async fn probe_user_forum_level_impl(
        &self,
        fid: i64,
        fname: &str,
        portrait: &str,
        _: &str,
    ) -> Result<Option<UserForumFootprint>> {
        let state = self.state.read().await;
        let Some(user) = state.users.iter().find(|u| u.portrait == portrait) else {
            return Ok(None);
        };
        let Ok(board) = state.board(fid) else {
            return Ok(None);
        };
        if !forum_names(fname)?.contains(&board.info.fname) {
            return Ok(None);
        }
        Ok(board.levels.get(&user.user_id).cloned())
    }

    pub(super) async fn search_user_posts_in_forum_impl(
        &self,
        fid: i64,
        fname: &str,
        user_name: &str,
        _: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        let state = self.state.read().await;
        let name = user_name.trim();
        if name.is_empty() {
            return Ok(vec![]);
        }
        let Some(user) = state
            .users
            .iter()
            .find(|u| u.user_name == name)
            .or_else(|| {
                let mut matches = state.users.iter().filter(|u| u.nick_name == name);
                let user = matches.next()?;
                matches.next().is_none().then_some(user)
            })
        else {
            return Ok(vec![]);
        };
        let Ok(board) = state.board(fid) else {
            return Ok(vec![]);
        };
        if !forum_names(fname)?.contains(&board.info.fname) {
            return Ok(vec![]);
        }
        Ok(State::snapshots(
            user,
            std::iter::once(board),
            "search_fallback",
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn search_threads_impl(
        &self,
        query: &str,
        fid: Option<i64>,
        _fname: Option<&str>,
        sort: ThreadSearchSort,
        p: u32,
        only_thread: bool,
        _: &str,
    ) -> Result<Page<ThreadSearchResultItem>> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(Page {
                items: Vec::new(),
                has_more: false,
            });
        }
        let s = self.state.read().await;
        let mut items = Vec::new();
        for b in &s.boards {
            if let Some(target_fid) = fid.filter(|id| *id > 0)
                && b.info.fid != target_fid
            {
                continue;
            }
            for t in &b.threads {
                if b.deleted.contains(&(t.thread.tid, None)) {
                    continue;
                }
                let hit_thread = t.thread.title.to_lowercase().contains(&q)
                    || t.thread.snippet.to_lowercase().contains(&q);
                let hit_post = if only_thread {
                    false
                } else {
                    t.posts.iter().any(|post| post.content.to_lowercase().contains(&q))
                };
                if hit_thread || hit_post {
                    items.push(ThreadSearchResultItem {
                        tid: t.thread.tid,
                        fid: b.info.fid,
                        fname: b.info.fname.clone(),
                        title: t.thread.title.clone(),
                        snippet: t.thread.snippet.clone(),
                        author_name: t.thread.author.nick_name.clone(),
                        author_portrait: t.thread.author.portrait.clone(),
                        reply_num: t.thread.reply_num,
                        created_at: t.thread.create_time,
                        source: "online".to_string(),
                    });
                }
            }
        }
        match sort {
            ThreadSearchSort::Relevance => {}
            ThreadSearchSort::TimeDesc => items.sort_by_key(|a| std::cmp::Reverse(a.created_at)),
            ThreadSearchSort::ReplyDesc => items.sort_by_key(|a| std::cmp::Reverse(a.reply_num)),
        }
        paginate(items, p, 20)
    }

    pub(super) async fn get_hot_topics_impl(&self, _bduss: Option<&str>) -> Result<Vec<HotTopicItem>> {
        Ok((0..FIXTURE_TOPICS.len()).map(fixture_topic).collect())
    }

    pub(super) async fn get_hot_topic_detail_impl(
        &self,
        topic_name: &str,
        topic_id: Option<i64>,
        page: u32,
        bduss: Option<&str>,
    ) -> Result<HotTopicDetail> {
        let name = topic_name.trim();
        let index = FIXTURE_TOPICS.iter().position(|t| {
            topic_id.is_some_and(|id| id == t.0) || (!name.is_empty() && name == t.1)
        });
        let topic = match index {
            Some(i) => fixture_topic(i),
            None if name.is_empty() => return Err(TiebaError::NotFound("该热点话题")),
            None => HotTopicItem {
                topic_id: topic_id.unwrap_or(0),
                topic_name: name.to_string(),
                ..Default::default()
            },
        };
        let feed_tids = index.map_or(&[][..], |i| FIXTURE_TOPICS[i].6);
        let mut threads: Vec<_> = fixture_feed_items()
            .into_iter()
            .filter(|t| feed_tids.contains(&t.tid))
            .collect();
        let mut related_forums: Vec<_> = threads
            .iter()
            .map(|t| ForumSearchItem {
                fid: t.fid,
                fname: t.fname.clone(),
                avatar_url: t.forum_avatar.clone(),
                slogan: String::new(),
                member_num: t.forum_member_num,
                post_num: t.forum_post_num,
                is_followed: false,
            })
            .collect();
        {
            // 每吧带上最热的一条可打开的样例主题，保证点进话题有内容可逛
            let s = self.state.read().await;
            for b in &s.boards {
                let hottest = b
                    .visible()
                    .filter(|d| !d.thread.is_ad && !d.thread.is_top)
                    .max_by_key(|d| d.thread.reply_num);
                let Some(d) = hottest else { continue };
                threads.push(PersonalizedFeedItem {
                    tid: d.thread.tid,
                    fid: b.info.fid,
                    fname: b.info.fname.clone(),
                    title: d.thread.title.clone(),
                    excerpt: d.thread.snippet.clone(),
                    author_name: d.thread.author.nick_name.clone(),
                    author_portrait: d.thread.author.portrait.clone(),
                    author_avatar: d.thread.author.avatar_url.clone(),
                    reply_num: d.thread.reply_num,
                    agree_num: d.thread.agree_num,
                    view_num: d.thread.view_num,
                    create_time: d.thread.create_time,
                    last_time: d.thread.last_time,
                    images: d.thread.images.iter().take(3).map(|m| m.thumb_url.clone()).collect(),
                    is_good: d.thread.is_good,
                    forum_avatar: b.info.avatar_url.clone(),
                    forum_member_num: b.info.member_num,
                    forum_post_num: b.info.post_num,
                    ..Default::default()
                });
            }
        }
        for item in self.search_forums(&topic.forum_name, bduss).await? {
            if !related_forums.iter().any(|f| f.fname == item.fname) {
                related_forums.push(item);
            }
        }
        let page = paginate(threads, page, 20)?;
        Ok(HotTopicDetail {
            topic,
            threads: page.items,
            related_forums,
            has_more: page.has_more,
        })
    }

    pub(super) async fn search_forums_impl(
        &self,
        query: &str,
        _bduss: Option<&str>,
    ) -> Result<Vec<ForumSearchItem>> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let s = self.state.read().await;
        let mut exact = Vec::new();
        let mut fuzzy = Vec::new();
        for b in &s.boards {
            let name_l = b.info.fname.to_lowercase();
            if name_l == q || name_l.contains(&q) || b.info.slogan.to_lowercase().contains(&q) {
                let item = ForumSearchItem {
                    fid: b.info.fid,
                    fname: b.info.fname.clone(),
                    avatar_url: b.info.avatar_url.clone(),
                    slogan: b.info.slogan.clone(),
                    member_num: b.info.member_num,
                    post_num: b.info.post_num,
                    is_followed: !b.unfollowed,
                };
                if name_l == q {
                    exact.push(item);
                } else {
                    fuzzy.push(item);
                }
            }
        }
        exact.extend(fuzzy);
        Ok(exact)
    }

    pub(super) async fn search_user_posts_global_impl(
        &self,
        user_name: &str,
        nick_name: &str,
        portrait: &str,
        _bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        let s = self.state.read().await;
        let mut out = Vec::new();
        for b in &s.boards {
            for t in &b.threads {
                for p in &t.posts {
                    let matched = (!portrait.is_empty() && p.author.portrait == portrait)
                        || (!user_name.is_empty() && p.author.user_name == user_name)
                        || (!nick_name.is_empty() && p.author.nick_name == nick_name);
                    if matched {
                        out.push(ContentSnapshot {
                            id: format!("{}:{}:p:{}", b.info.fid, t.thread.tid, p.pid),
                            fid: b.info.fid,
                            fname: b.info.fname.clone(),
                            tid: t.thread.tid,
                            pid: Some(p.pid),
                            cid: None,
                            floor: Some(p.floor),
                            portrait: p.author.portrait.clone(),
                            author_name: p.author.nick_name.clone(),
                            title: t.thread.title.clone(),
                            content: p.content.clone(),
                            images: p.images.iter().map(|m| m.origin_url.clone()).collect(),
                            source: "search_fallback".into(),
                            created_at: DateTime::from_timestamp(p.create_time, 0)
                                .unwrap_or_default(),
                        });
                    }
                }
            }
        }
        Ok(out)
    }

    pub(super) async fn get_forum_list_for_sign_impl(&self, bduss: &str) -> Result<SignForumListSnapshot> {
        let s = self.state.read().await;
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
        let mut forums = Vec::with_capacity(s.boards.len());
        let mut today_exp = 0i64;
        for (idx, b) in s.boards.iter().enumerate() {
            let key = format!("{bduss}:{today}");
            // 夹具默认混合已签/未签状态，真实展示多吧签到进度（不影响后续批签幂等测试）
            let is_signed = b.signed.contains(&key) || (idx == 0 && b.signed.is_empty());
            if is_signed {
                today_exp += 8;
            }
            let (user_level, user_exp, need_exp, user_level_name) = match idx % 4 {
                0 => (12, 8600, 10000, "鎏金老吧友".to_string()),
                1 => (9, 2400, 3000, "蓝钻常驻".to_string()),
                2 => (6, 820, 1000, "蓝钻活跃".to_string()),
                _ => (3, 90, 200, "新手吧友".to_string()),
            };
            forums.push(SignForumItem {
                fid: b.info.fid,
                fname: b.info.fname.clone(),
                is_sign_in: is_signed,
                user_level,
                user_exp,
                need_exp,
                cont_sign_num: if is_signed { 18 } else { 7 },
                avatar: b.info.avatar_url.clone(),
                user_level_name,
            });
        }
        Ok(SignForumListSnapshot {
            can_use: true,
            msign_step_num: 50,
            svip_is_sign: false,
            today_exp,
            forums,
        })
    }

    pub(super) async fn msign_forums_impl(
        &self,
        fids: &[i64],
        bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<Vec<tieba_prime_domain::sign::SignForumOutcome>> {
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
        let mut out = Vec::with_capacity(fids.len());
        for &fid in fids {
            if let Err(err) = self.guard.check_forum_write(fid) {
                return Err(err.into());
            }
            let mut s = self.state.write().await;
            let Some(b) = s.boards.iter_mut().find(|b| b.info.fid == fid) else {
                out.push(tieba_prime_domain::sign::SignForumOutcome {
                    fid,
                    fname: format!("fid_{fid}"),
                    ok: false,
                    already_signed: false,
                    exp_gained: 0,
                    message: "未找到该贴吧".to_string(),
                });
                continue;
            };
            let key = format!("{bduss}:{today}");
            if !b.signed.insert(key) {
                out.push(tieba_prime_domain::sign::SignForumOutcome {
                    fid: b.info.fid,
                    fname: b.info.fname.clone(),
                    ok: true,
                    already_signed: true,
                    exp_gained: 0,
                    message: "今日已签到".to_string(),
                });
            } else {
                out.push(tieba_prime_domain::sign::SignForumOutcome {
                    fid: b.info.fid,
                    fname: b.info.fname.clone(),
                    ok: true,
                    already_signed: false,
                    exp_gained: 8,
                    message: "签到成功".to_string(),
                });
            }
        }
        Ok(out)
    }

    pub(super) async fn get_forum_meta_fallback_impl(
        &self,
        fname: &str,
        _bduss: Option<&str>,
    ) -> Result<Option<(i64, i64, i64, Vec<ForumNavTab>)>> {
        let norm = fname.trim().trim_end_matches('吧');
        let s = self.state.read().await;
        let Some(b) = s
            .boards
            .iter()
            .find(|b| b.info.fname.trim_end_matches('吧') == norm)
        else {
            return Ok(None);
        };
        let member_num = if b.info.member_num > 0 {
            b.info.member_num
        } else {
            32_213
        };
        let post_num = if b.info.post_num > 0 {
            b.info.post_num
        } else {
            345_717
        };
        let thread_num = if b.info.thread_num > 0 {
            b.info.thread_num
        } else {
            (b.threads.len() as i64).max(1) * 120
        };
        let tabs = vec![
            ForumNavTab {
                tab_id: 0,
                tab_name: "全部".to_string(),
                tab_type: 0,
                is_general_tab: false,
            },
            ForumNavTab {
                tab_id: 1,
                tab_name: "精华".to_string(),
                tab_type: 1,
                is_general_tab: false,
            },
            ForumNavTab {
                tab_id: 2,
                tab_name: "图片".to_string(),
                tab_type: 2,
                is_general_tab: false,
            },
            ForumNavTab {
                tab_id: 101,
                tab_name: "补档计划".to_string(),
                tab_type: 20,
                is_general_tab: true,
            },
            ForumNavTab {
                tab_id: 102,
                tab_name: "理论文章".to_string(),
                tab_type: 20,
                is_general_tab: true,
            },
            ForumNavTab {
                tab_id: 103,
                tab_name: "史料专区".to_string(),
                tab_type: 20,
                is_general_tab: true,
            },
        ];
        Ok(Some((member_num, post_num, thread_num, tabs)))
    }

    pub(super) async fn search_posts_impl(
        &self,
        word: &str,
        fname: Option<&str>,
        only_thread: bool,
        page: u32,
        rn: u32,
        _bduss: Option<&str>,
    ) -> Result<ForumSearchPage> {
        let q = word.trim().to_lowercase();
        let page = page.max(1);
        let rn = rn.clamp(1, 50);
        if q.is_empty() {
            return Ok(ForumSearchPage {
                items: Vec::new(),
                page,
                has_more: false,
                total_num: 0,
            });
        }
        let target_fname = fname
            .map(|s| s.trim().trim_end_matches('吧').to_lowercase())
            .filter(|s| !s.is_empty());
        let s = self.state.read().await;
        let mut items = Vec::new();
        for b in &s.boards {
            if let Some(ref want) = target_fname
                && b.info.fname.trim_end_matches('吧').to_lowercase() != *want
            {
                continue;
            }
            for t in &b.threads {
                if b.deleted.contains(&(t.thread.tid, None)) {
                    continue;
                }
                if t.thread.title.to_lowercase().contains(&q)
                    || t.thread.snippet.to_lowercase().contains(&q)
                {
                    items.push(ForumSearchPostItem {
                        tid: t.thread.tid,
                        pid: t.posts.first().map(|p| p.pid).unwrap_or(t.thread.tid),
                        cid: None,
                        fid: b.info.fid,
                        fname: b.info.fname.clone(),
                        title: t.thread.title.clone(),
                        content: t.thread.snippet.clone(),
                        author_name: t.thread.author.nick_name.clone(),
                        author_portrait: t.thread.author.portrait.clone(),
                        is_floor: false,
                        is_reply: false,
                        create_time: t.thread.create_time,
                    });
                }
                if !only_thread {
                    for post in &t.posts {
                        if post.content.to_lowercase().contains(&q) {
                            items.push(ForumSearchPostItem {
                                tid: t.thread.tid,
                                pid: post.pid,
                                cid: None,
                                fid: b.info.fid,
                                fname: b.info.fname.clone(),
                                title: t.thread.title.clone(),
                                content: post.content.clone(),
                                author_name: post.author.nick_name.clone(),
                                author_portrait: post.author.portrait.clone(),
                                is_floor: false,
                                is_reply: true,
                                create_time: post.create_time,
                            });
                        }
                    }
                }
            }
        }
        items.sort_by_key(|it| std::cmp::Reverse(it.create_time));
        let total_num = items.len() as u32;
        let start = ((page - 1) * rn) as usize;
        let end = (start + rn as usize).min(items.len());
        let has_more = end < items.len();
        let slice = if start < items.len() {
            items[start..end].to_vec()
        } else {
            Vec::new()
        };
        Ok(ForumSearchPage {
            items: slice,
            page,
            has_more,
            total_num,
        })
    }

    pub(super) async fn get_personalized_feed_impl(
        &self,
        _bduss: Option<&str>,
        load_type: u8,
        page: u32,
        rn: u32,
    ) -> Result<PersonalizedFeedPage> {
        let all = fixture_feed_items();
        let p = page.max(1);
        let size = if rn == 0 { 15 } else { rn.clamp(1, 30) } as usize;
        let offset = if load_type == 2 || p > 1 {
            (p as usize - 1).saturating_mul(size)
        } else {
            0
        };
        let end = offset.saturating_add(size).min(all.len());
        let items = if offset < all.len() {
            all[offset..end].to_vec()
        } else {
            Vec::new()
        };
        let has_more = end < all.len();
        Ok(PersonalizedFeedPage {
            items,
            has_more,
            page: p,
        })
    }
}
