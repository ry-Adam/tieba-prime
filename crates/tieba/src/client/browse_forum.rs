use super::*;

fn normalize_forum_key(name: &str) -> String {
    name.trim()
        .trim_end_matches('吧')
        .to_lowercase()
}

fn find_matching_forum_search_item<'a>(
    items: &'a [ForumSearchItem],
    fid: Option<i64>,
    fname: &str,
) -> Option<&'a ForumSearchItem> {
    if let Some(target_fid) = fid.filter(|&x| x > 0)
        && let Some(hit) = items.iter().find(|it| it.fid == target_fid)
    {
        return Some(hit);
    }
    let key = normalize_forum_key(fname);
    if key.is_empty() {
        return None;
    }
    items
        .iter()
        .find(|it| it.fid > 0 && normalize_forum_key(&it.fname) == key)
}

impl RealTiebaClient {
    /// 按编号取得官方吧名，优先命中本地有界缓存（4096 项 / 1h TTL）。
    pub async fn forum_name(&self, fid: i64) -> Result<String> {
        if let Some(cached) = self.get_cached_forum_name(fid) {
            return Ok(cached);
        }
        if fid <= 0 {
            return Err(TiebaError::Invalid("贴吧编号无效"));
        }
        let v: w::ForumDetail = self
            .proto(
                "/c/f/forum/getforumdetail",
                303021,
                w::ForumReq {
                    forum_id: fid,
                    common: common("", VERSION),
                },
            )
            .await?;
        if v.forum_info.forum_id != fid || v.forum_info.forum_name.is_empty() {
            return Err(TiebaError::NotFound("贴吧"));
        }
        self.put_cached_forum_name(fid, &v.forum_info.forum_name);
        Ok(v.forum_info.forum_name)
    }

    fn get_cached_forum_detail(&self, fid: i64) -> Option<Forum> {
        let mut cache = self
            .forum_details
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some((forum, exp)) = cache.get(&fid) {
            if *exp > now {
                return Some(forum.clone());
            }
            cache.remove(&fid);
        }
        None
    }

    fn put_cached_forum_detail(&self, fid: i64, forum: &Forum) {
        if fid <= 0 {
            return;
        }
        let is_complete = !forum.avatar_url.trim().is_empty()
            && forum.member_num > 0
            && forum.post_num > 0
            && forum.thread_num > 0
            && !tieba_prime_domain::is_placeholder_forum_stats(
                Some(forum.post_num),
                Some(forum.thread_num),
            );
        let ttl = if is_complete {
            Duration::from_secs(15 * 60)
        } else {
            Duration::from_secs(60)
        };
        let mut cache = self
            .forum_details
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 2048 && !cache.contains_key(&fid) {
            let now = Instant::now();
            cache.retain(|_, (_, exp)| *exp > now);
            if cache.len() >= 2048 {
                cache.clear();
            }
        }
        cache.insert(fid, (forum.clone(), Instant::now() + ttl));
    }

    /// 按编号取得贴吧详情：优先命中本地有界缓存，未命中时用 `frsBottom` / `search` / `getFrsData` 补齐真实头像、简介与统计。
    pub(super) async fn forum_detail(&self, fid: i64) -> Result<Forum> {
        if let Some(cached) = self.get_cached_forum_detail(fid) {
            return Ok(cached);
        }
        let fname = match self.get_cached_forum_name(fid) {
            Some(n) => n,
            None => self.forum_name(fid).await?,
        };
        let mut forum = Forum {
            fid,
            fname: fname.clone(),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num: 0,
            post_num: 0,
            thread_num: 0,
            nav_tabs: Vec::new(),
            bawu_role: BawuRole::None,
            mod_check_status: ModCheckStatus::Unknown,
            managed_by_account_id: None,
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: chrono::Utc::now(),
        };
        let merge_stats = |dst: &mut Forum, member_num: i64, post_num: i64, thread_num: i64| {
            if dst.member_num <= 0 && member_num > 0 {
                dst.member_num = member_num;
            }
            let incoming_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
                (post_num > 0).then_some(post_num),
                (thread_num > 0).then_some(thread_num),
            );
            if !incoming_placeholder {
                let dst_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
                    (dst.post_num > 0).then_some(dst.post_num),
                    (dst.thread_num > 0).then_some(dst.thread_num),
                );
                if (dst_placeholder || dst.post_num <= 0) && post_num > 0 {
                    dst.post_num = post_num;
                }
                if (dst_placeholder || dst.thread_num <= 0) && thread_num > 0 {
                    dst.thread_num = thread_num;
                }
            }
        };

        if let Ok(meta) = self.forum_meta_raw(&fname).await
            && (meta.fid == 0 || meta.fid == fid)
        {
            if forum.fname.trim().is_empty() && !meta.fname.trim().is_empty() {
                forum.fname = meta.fname.clone();
            }
            if !meta.avatar_url.trim().is_empty() {
                forum.avatar_url = meta.avatar_url;
            }
            if !meta.slogan.trim().is_empty() {
                forum.slogan = meta.slogan;
            }
            merge_stats(&mut forum, meta.member_num, meta.post_num, meta.thread_num);
            if !meta.nav_tabs.is_empty() {
                forum.nav_tabs = meta.nav_tabs;
            }
        }

        if (forum.avatar_url.trim().is_empty() || forum.member_num <= 0 || forum.post_num <= 0)
            && let Ok(hits) = self.search_forums_impl(&forum.fname, None).await
            && let Some(hit) = find_matching_forum_search_item(&hits, Some(fid), &forum.fname)
        {
            if forum.avatar_url.trim().is_empty() && !hit.avatar_url.trim().is_empty() {
                forum.avatar_url = hit.avatar_url.clone();
            }
            if forum.slogan.trim().is_empty() && !hit.slogan.trim().is_empty() {
                forum.slogan = hit.slogan.clone();
            }
            merge_stats(&mut forum, hit.member_num, hit.post_num, 0);
        }

        let stats_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
            (forum.post_num > 0).then_some(forum.post_num),
            (forum.thread_num > 0).then_some(forum.thread_num),
        );
        if (forum.member_num <= 0
            || forum.post_num <= 0
            || forum.thread_num <= 0
            || stats_placeholder
            || forum.nav_tabs.is_empty())
            && let Ok(Some((member_num, post_num, thread_num, nav_tabs))) =
                self.get_forum_meta_fallback_impl(&forum.fname, None).await
        {
            merge_stats(&mut forum, member_num, post_num, thread_num);
            if forum.nav_tabs.is_empty() && !nav_tabs.is_empty() {
                forum.nav_tabs = nav_tabs;
            }
        }

        if tieba_prime_domain::is_placeholder_forum_stats(
            (forum.post_num > 0).then_some(forum.post_num),
            (forum.thread_num > 0).then_some(forum.thread_num),
        ) {
            forum.post_num = 0;
            forum.thread_num = 0;
        }
        if !forum.fname.trim().is_empty() {
            self.put_cached_forum_name(fid, &forum.fname);
        }
        self.put_cached_forum_detail(fid, &forum);
        Ok(forum)
    }

    async fn forum_meta_raw(&self, name: &str) -> Result<Forum> {
        self.wait_read().await;
        let r = json(
            self.http
                .post(format!("{APP}/c/f/frs/frsBottom"))
                .form(&sign_app(form!["kw"=>name])),
        )
        .await?;
        let forum = parse::forum(&r["forum"])?;
        self.put_cached_forum_name(forum.fid, &forum.fname);
        Ok(forum)
    }

    pub(super) async fn forum_meta(&self, name: &str) -> Result<Forum> {
        let primary_err = match self.forum_meta_raw(name).await {
            Ok(mut forum) => {
                if tieba_prime_domain::is_placeholder_forum_stats(
                    (forum.post_num > 0).then_some(forum.post_num),
                    (forum.thread_num > 0).then_some(forum.thread_num),
                ) {
                    forum.post_num = 0;
                    forum.thread_num = 0;
                }
                if forum.fid > 0 {
                    self.put_cached_forum_detail(forum.fid, &forum);
                }
                return Ok(forum);
            }
            Err(err) => err,
        };
        tracing::warn!(
            fname = %name,
            error = %primary_err,
            "frsBottom 获取贴吧元信息失败，尝试 search/getFrsData 回退"
        );
        if let Ok(hits) = self.search_forums_impl(name, None).await
            && let Some(hit) = find_matching_forum_search_item(&hits, None, name)
        {
            let mut forum = Forum {
                fid: hit.fid,
                fname: hit.fname.clone(),
                avatar_url: hit.avatar_url.clone(),
                slogan: hit.slogan.clone(),
                member_num: hit.member_num,
                post_num: hit.post_num,
                thread_num: 0,
                nav_tabs: Vec::new(),
                bawu_role: BawuRole::None,
                mod_check_status: ModCheckStatus::Unknown,
                managed_by_account_id: None,
                is_pinned: false,
                patrol_enabled: false,
                active_preset_id: None,
                updated_at: chrono::Utc::now(),
            };
            if (forum.post_num <= 0 || forum.thread_num <= 0)
                && let Ok(Some((member_num, post_num, thread_num, nav_tabs))) =
                    self.get_forum_meta_fallback_impl(&forum.fname, None).await
            {
                if forum.member_num <= 0 && member_num > 0 {
                    forum.member_num = member_num;
                }
                let fb_placeholder = tieba_prime_domain::is_placeholder_forum_stats(
                    (post_num > 0).then_some(post_num),
                    (thread_num > 0).then_some(thread_num),
                );
                if !fb_placeholder {
                    if forum.post_num <= 0 && post_num > 0 {
                        forum.post_num = post_num;
                    }
                    if forum.thread_num <= 0 && thread_num > 0 {
                        forum.thread_num = thread_num;
                    }
                }
                if !nav_tabs.is_empty() {
                    forum.nav_tabs = nav_tabs;
                }
            }
            self.put_cached_forum_name(forum.fid, &forum.fname);
            self.put_cached_forum_detail(forum.fid, &forum);
            return Ok(forum);
        }
        Err(primary_err)
    }

    /// 未登录即为普通吧友；账号信息或吧务名单取不到时返回 `Failed`，不冒充「不是吧务」。
    pub(super) async fn role_check(&self, fid: i64, me: &Result<Option<SelfInfo>>) -> ModeratorCheck {
        match me {
            Ok(Some(me)) => self.check_moderator(fid, me.user_id, &me.portrait).await,
            Ok(None) => ModeratorCheck::Confirmed(BawuRole::None),
            Err(err) => ModeratorCheck::Failed(err.clone()),
        }
    }

    pub(super) async fn details(
        &self,
        tid: i64,
        pid: i64,
        p: u32,
        lz: bool,
        sort: PostSort,
        b: &str,
    ) -> Result<ThreadDetail> {
        let res: w::Posts = self
            .proto(
                "/c/f/pb/page",
                302001,
                w::PostsReq {
                    common: common(b, LEGACY),
                    kz: tid,
                    lz: lz.into(),
                    r: sort.as_wire_r(),
                    pid,
                    with_floor: 1,
                    floor_rn: 3,
                    rn: 30,
                    pn: page(p)?,
                },
            )
            .await?;
        if res.thread.id != tid || res.forum.id <= 0 {
            return Err(TiebaError::NotFound("帖子"));
        }
        let mut thread = parse::thread(&res.thread, res.forum.id, &res.forum.name, &res.user_list)
            .ok_or(TiebaError::NotFound("帖子"))?;
        thread.view_num = res.thread_freq_num;
        let thread_video = res.thread.video_info.as_ref().and_then(parse::video_info_to_media);
        let mut posts: Vec<_> = res
            .post_list
            .iter()
            .map(|post| parse::post(post, &thread, &res.user_list))
            .collect();
        if let Some(first) = posts.iter_mut().find(|x| x.floor == 1) {
            if let Some(v) = &thread_video {
                parse::merge_thread_video_into_first_post(first, v);
            }
            thread.snippet.clone_from(&first.content);
            thread.images.clone_from(&first.images);
        }
        if res.thread.first_post_id > 0 {
            self.put_cached_first_post_id(tid, res.thread.first_post_id);
        } else if let Some(first_pid) = posts.iter().find(|x| x.floor == 1 && x.pid > 0).map(|x| x.pid) {
            self.put_cached_first_post_id(tid, first_pid);
        }
        let has_more = res.page.has_more != 0;
        // 部分零回复帖上游会误把 1 楼计入 reply_num；首页无更多且仅含 1 楼无楼中楼时归一化为 0。
        if p == 1
            && !has_more
            && thread.reply_num == 1
            && posts.iter().all(|x| x.floor <= 1 && x.sub_comment_num == 0)
        {
            thread.reply_num = 0;
        }
        let video = thread_video.or_else(|| {
            posts
                .iter()
                .find(|x| x.floor == 1)
                .and_then(|first| first.videos.first().cloned())
        });
        Ok(ThreadDetail {
            thread,
            posts,
            video,
            page: p,
            total_pages: res.page.total_page.max(1) as u32,
            has_more: res.page.has_more != 0,
        })
    }

    pub(super) async fn get_bawu_info_cached(&self, fid: i64) -> Result<Vec<BawuMember>> {
        if fid <= 0 {
            return Ok(Vec::new());
        }
        const TTL: Duration = Duration::from_secs(300);
        if let Some((members, ts)) = self
            .bawu_members_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&fid)
            .cloned()
            && ts.elapsed() < TTL
        {
            return Ok(members);
        }
        let members = self.get_bawu_info(fid).await?;
        let mut guard = self
            .bawu_members_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.len() >= 512 {
            let now = Instant::now();
            guard.retain(|_, (_, ts)| now.duration_since(*ts) < TTL);
            if guard.len() >= 512
                && let Some(oldest) = guard
                    .iter()
                    .min_by_key(|(_, (_, ts))| *ts)
                    .map(|(k, _)| *k)
            {
                guard.remove(&oldest);
            }
        }
        guard.insert(fid, (members.clone(), Instant::now()));
        Ok(members)
    }

    pub(super) async fn resolve_forum_impl(&self, name: &str, b: &str, s: Option<&str>) -> Result<Forum> {
        Ok(self.resolve_forum_checked(name, b, s).await?.0)
    }

    pub(super) async fn get_forum_detail_impl(&self, fid: i64, _b: &str) -> Result<Forum> {
        self.forum_detail(fid).await
    }

    pub(super) async fn resolve_forum_checked_impl(
        &self,
        name: &str,
        b: &str,
        s: Option<&str>,
    ) -> Result<(Forum, ModeratorCheck)> {
        let [base, full] = forum_names(name)?;
        // 贴吧信息是公开的：没有账号也能解析，只是不核对吧务身份
        let me = if b.is_empty() {
            Ok(None)
        } else {
            match self.get_self_info(b, s).await {
                Ok(me) => Ok(Some(me)),
                Err(e) if e.is_auth_expired() => return Err(e),
                Err(e) => Err(e),
            }
        };
        let with_role = |mut f: Forum, check: ModeratorCheck| {
            match &check {
                ModeratorCheck::Confirmed(role) => {
                    f.bawu_role = *role;
                    f.mod_check_status = ModCheckStatus::Confirmed;
                }
                ModeratorCheck::Failed(_) => f.mod_check_status = ModCheckStatus::Unknown,
            }
            (f, check)
        };
        let (meta_a, meta_b) = tokio::join!(self.forum_meta(&base), self.forum_meta(&full));
        let (mut chosen, check) = match (meta_a, meta_b) {
            (Ok(a), Ok(b)) if a.fid != b.fid => {
                // 分离元信息解析与吧务权限探测：即便吧务查询暂时失败，也不丢弃已解析的 fid。
                let (check_a, check_b) =
                    tokio::join!(self.role_check(a.fid, &me), self.role_check(b.fid, &me));
                let (a, check_a) = with_role(a, check_a);
                let (b, check_b) = with_role(b, check_b);
                let fid_a = a.fid;
                let chosen = select_forum_candidate(Ok(a), Ok(b))?;
                let check = if chosen.fid == fid_a { check_a } else { check_b };
                (chosen, check)
            }
            (a, b) => {
                let f = select_forum_candidate(a, b)?;
                let check = self.role_check(f.fid, &me).await;
                with_role(f, check)
            }
        };
        if chosen.member_num <= 0 && chosen.post_num <= 0
            && let Ok(Some((member_num, post_num, thread_num, nav_tabs))) = self
                .get_forum_meta_fallback(&chosen.fname, (!b.is_empty()).then_some(b))
                .await
        {
            if member_num > 0 {
                chosen.member_num = member_num;
            }
            if post_num > 0 {
                chosen.post_num = post_num;
            }
            if thread_num > 0 {
                chosen.thread_num = thread_num;
            }
            if !nav_tabs.is_empty() {
                chosen.nav_tabs = nav_tabs;
            }
        }
        Ok((chosen, check))
    }

    pub(super) async fn get_follow_forums_impl(&self, b: &str) -> Result<Vec<Forum>> {
        let uid = num(&self.login_info(b).await?["id"]);
        let mut forums = Vec::new();
        for p in 1..=200 {
            self.wait_read().await;
            let v = self
                .pc(
                    "/c/f/forum/like",
                    form!["friend_uid"=>uid,"page_no"=>p,"page_size"=>100],
                    b,
                )
                .await?;
            for k in ["non-gconforum", "gconforum"] {
                for f in v["forum_list"][k].as_array().into_iter().flatten() {
                    forums.push(parse::forum(f)?);
                }
            }
            if num(&v["has_more"]) == 0 {
                return Ok(forums);
            }
        }
        Err(TiebaError::Protocol("关注列表分页"))
    }

    pub(super) async fn get_bawu_info_impl(&self, fid: i64) -> Result<Vec<BawuMember>> {
        let r: w::Team = self
            .proto(
                "/c/f/forum/getBawuInfo",
                301007,
                w::BawuReq {
                    common: common("", VERSION),
                    fid,
                },
            )
            .await?;
        Ok(parse::team(&r.bawu_team_info.bawu_team_list))
    }

    pub(super) async fn get_threads_impl(
        &self,
        fid: i64,
        name: &str,
        p: u32,
        sort: i32,
        b: &str,
    ) -> Result<Page<ThreadSummary>> {
        let res = self
            .get_threads_with_query(
                fid,
                name,
                p,
                sort,
                &crate::gateway::ForumThreadsQuery::default(),
                b,
            )
            .await?;
        Ok(res.page)
    }

    pub(super) async fn get_threads_with_query_impl(
        &self,
        fid: i64,
        name: &str,
        p: u32,
        sort: i32,
        query: &crate::gateway::ForumThreadsQuery,
        b: &str,
    ) -> Result<crate::gateway::ForumFeedResult> {
        let resolved_name: String;
        let name = if name.trim().is_empty() && fid > 0 {
            resolved_name = self.forum_name(fid).await?;
            resolved_name.as_str()
        } else {
            name
        };
        // 自定义原生分区 tab_id -> 仅对通用分区调用 /c/f/frs/generalTabList（签名表单 JSON 接口），
        // 避免精华/视频/直播等非通用标签多出一次无效 RTT。
        if let Some(tab_id) = query
            .tab_id
            .filter(|&id| id > 0 && !should_skip_general_tab_list(query))
        {
            let tab_type = query.tab_type.unwrap_or(0);
            let tab_name = query.tab_name.clone().unwrap_or_default();
            let is_general = if query.is_general_tab.unwrap_or(true) {
                "1"
            } else {
                "0"
            };
            let form = form![
                "forum_id" => fid,
                "tab_id" => tab_id,
                "tab_name" => tab_name.clone(),
                "tab_type" => tab_type,
                "is_general_tab" => is_general,
                "is_default_navtab" => "0",
                "pn" => page(p)?,
                "rn" => "30",
                "sort_type" => if sort == 2 { 3 } else { sort },
            ];
            let gtl_res = self
                .read_app_optional_v(
                    "/c/f/frs/generalTabList",
                    form,
                    (!b.is_empty()).then_some(b),
                    LEGACY,
                )
                .await;
            match gtl_res {
                Ok(v) if v.get("general_list").is_some() => {
                    let (items, has_more, first_post_ids) =
                        parse::general_tab_threads(&v, fid, name);
                    for (tid, first_pid) in first_post_ids {
                        self.put_cached_first_post_id(tid, first_pid);
                    }
                    return Ok(crate::gateway::ForumFeedResult {
                        page: Page { items, has_more },
                        meta: None,
                    });
                }
                Ok(v) => {
                    tracing::warn!(
                        fid,
                        tab_id,
                        tab_type,
                        tab_name = %tab_name,
                        error_code = %parse::string(&v["error_code"]),
                        "generalTabList returned no general_list, falling back to /c/f/frs/page"
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        fid,
                        tab_id,
                        tab_type,
                        tab_name = %tab_name,
                        err = %e,
                        "generalTabList failed, falling back to /c/f/frs/page"
                    );
                }
            }
            // generalTabList 失败时，按 tab_name / tab_type 优雅回退至 /c/f/frs/page
            let mut fallback_q = query.clone();
            fallback_q.tab_id = None;
            if tab_name.contains('精') || tab_type == 1 {
                fallback_q.is_good = true;
            }
            let fallback_sort = if tab_name.contains("热门") {
                3
            } else if tab_name.contains("最新") {
                1
            } else {
                sort
            };
            return self
                .fetch_frs_page(fid, name, p, fallback_sort, &fallback_q, b)
                .await;
        }

        self.fetch_frs_page(fid, name, p, sort, query, b).await
    }

    pub(super) async fn get_posts_impl(&self, tid: i64, p: u32, lz: bool, b: &str) -> Result<ThreadDetail> {
        self.details(tid, 0, p, lz, PostSort::Asc, b).await
    }

    pub(super) async fn get_posts_sorted_impl(
        &self,
        tid: i64,
        p: u32,
        lz: bool,
        sort: PostSort,
        b: &str,
    ) -> Result<ThreadDetail> {
        self.details(tid, 0, p, lz, sort, b).await
    }

    pub(super) async fn get_comments_impl(&self, tid: i64, pid: i64, p: u32, b: &str) -> Result<Page<CommentItem>> {
        let r: w::Comments = self
            .proto(
                "/c/f/pb/floor",
                302002,
                w::CommentsReq {
                    common: common(b, VERSION),
                    kz: tid,
                    pid,
                    pn: page(p)?,
                },
            )
            .await?;
        if r.post.id != pid || r.thread.id != tid {
            return Err(TiebaError::NotFound("楼层"));
        }
        Ok(Page {
            items: r
                .subpost_list
                .iter()
                .map(|c| parse::comment(c, tid, pid, &[]))
                .collect(),
            has_more: r.page.has_more != 0,
        })
    }

    pub(super) fn seed_forum_name_cache_impl(&self, fid: i64, fname: &str) {
        self.put_cached_forum_name(fid, fname);
    }
}
