use super::*;

pub(super) async fn history_with_fallback<F: Future<Output = Result<w::History>>>(
    u: &UserCard,
    mut fetch: impl FnMut(&'static str, u32) -> F,
) -> Result<Vec<ContentSnapshot>> {
    if u.is_hide_posts {
        return Ok(vec![]);
    }
    let data = fetch(VERSION, 20).await?;
    let posts = parse::history(data.post_list, u);
    if !posts.is_empty() {
        return Ok(posts);
    }
    // 仅在公开主页正常返回空列表时尝试一次，不能重试权限错误。
    let Ok(data) = fetch("8", 74).await else {
        return Ok(posts);
    };
    let mut posts = parse::history(data.post_list, u);
    for post in &mut posts {
        post.source = "legacy_history_fallback".into();
    }
    Ok(posts)
}


impl RealTiebaClient {
    pub(super) async fn profile(&self, id: i64, portrait: &str, b: &str) -> Result<UserCard> {
        if id <= 0 && portrait.is_empty() {
            return Err(TiebaError::NotFound("用户"));
        }
        // 并发拉取 Protobuf 主资料卡与 JSON 补充字段（签名、关注贴吧数、超级会员状态），2 串行 RTT 压成 1 RTT
        let proto_fut = self.proto::<w::Profile>(
            "/c/u/user/profile",
            303012,
            w::ProfileReq {
                common: common(b, VERSION),
                uid: id,
                friend_uid_portrait: portrait.into(),
                page: 1,
                need_post_count: 1,
            },
        );
        let json_form = if id > 0 {
            form![
                "uid" => id,
                "page" => 1,
                "need_post_count" => 1
            ]
        } else {
            form![
                "friend_uid_portrait" => portrait,
                "page" => 1,
                "need_post_count" => 1
            ]
        };
        let json_fut = self.read_app_v("/c/u/user/profile", json_form, b, ROUND9_CLIENT_VERSION);
        let (proto_res, json_res) = tokio::join!(proto_fut, json_fut);
        let data = proto_res?;
        let mut user = parse::card(&data.user)?;
        if let Ok(v) = json_res {
            parse::enrich_user_card_from_profile_json(&mut user, &v);
        }
        if (id > 0 && user.user_id != id) || (!portrait.is_empty() && user.portrait != portrait) {
            return Err(TiebaError::Invalid("用户编号与头像不一致"));
        }
        if self.guard.enabled
            && (self.guard.allowed_targets.contains(&user.portrait)
                || self
                    .guard
                    .allowed_targets
                    .contains(&user.user_id.to_string()))
        {
            self.verified
                .lock()
                .await
                .insert(user.portrait.clone(), user.user_id);
        }
        Ok(user)
    }

    pub(super) async fn lookup(&self, query: &str, b: &str) -> Result<UserCard> {
        let (id, portrait) = match parse_user_target(query)? {
            UserTarget::Portrait(p) => (0, p),
            UserTarget::UserName(name) => {
                self.wait_read().await;
                let req = self
                    .http
                    .get(format!("{WEB}/home/get/panel"))
                    .query(&[("un", name)]);
                let data = json(if b.is_empty() {
                    req
                } else {
                    self.web(req, b, None)?
                })
                .await?;
                (0, parse::clean(&string(&data["data"]["portrait"])))
            }
            UserTarget::Thread { tid, pid } => {
                let d = self
                    .details(tid, pid.unwrap_or_default(), 1, false, PostSort::Asc, b)
                    .await?;
                let a = match pid {
                    Some(pid) => {
                        d.posts
                            .into_iter()
                            .find(|x| x.pid == pid)
                            .ok_or(TiebaError::NotFound("指定楼层"))?
                            .author
                    }
                    None => d.thread.author,
                };
                (a.user_id, String::new())
            }
            target @ (UserTarget::TiebaUid(n) | UserTarget::Numeric(n)) => {
                let result: Result<w::Profile> = self
                    .proto(
                        "/c/u/user/getUserByTiebaUid",
                        309702,
                        w::TiebaIdReq {
                            common: common(b, VERSION),
                            tieba_uid: n.to_string(),
                        },
                    )
                    .await;
                match result {
                    Ok(r) if r.user.id > 0 => (r.user.id, String::new()),
                    Ok(r) if !r.user.portrait.is_empty() => (0, parse::clean(&r.user.portrait)),
                    Ok(_) | Err(TiebaError::Remote { code: 4 | 404, .. })
                        if matches!(target, UserTarget::Numeric(_)) =>
                    {
                        (n, String::new())
                    }
                    Ok(_) => return Err(TiebaError::NotFound("贴吧号")),
                    Err(e) => return Err(e),
                }
            }
        };
        self.profile(id, &portrait, b).await
    }

    pub(super) async fn history(&self, u: &UserCard, p: u32, b: &str) -> Result<Vec<ContentSnapshot>> {
        page(p)?;
        let fetch = |version, rn| {
            self.proto::<w::History>(
                "/c/u/feed/userpost",
                303002,
                w::HistoryReq {
                    uid: u.user_id,
                    rn,
                    need_content: 1,
                    pn: p,
                    common: common(b, version),
                },
            )
        };
        let mut posts = history_with_fallback(u, fetch).await?;
        let norm_portrait = parse::clean_portrait(&u.portrait);
        if !posts.is_empty() {
            let mut missing_fids = Vec::new();
            for post in &mut posts {
                if post.fid > 0 && post.fname.trim().is_empty() {
                    if let Some(cached) = self.get_cached_forum_name(post.fid) {
                        post.fname = cached;
                    } else if !missing_fids.contains(&post.fid) && missing_fids.len() < 8 {
                        missing_fids.push(post.fid);
                    }
                }
            }
            if !missing_fids.is_empty() {
                let mut resolved = HashMap::new();
                for fid in missing_fids {
                    if let Ok(name) = self.forum_name(fid).await {
                        let trimmed = name.trim();
                        if !trimmed.is_empty() {
                            resolved.insert(fid, trimmed.to_string());
                        }
                    }
                }
                for post in &mut posts {
                    if post.fname.trim().is_empty()
                        && let Some(name) = resolved.get(&post.fid)
                    {
                        post.fname = name.clone();
                    }
                }
            }
            if !norm_portrait.is_empty() {
                self.set_hidden_posts_cache(norm_portrait, false);
            }
            return Ok(posts);
        }
        // 仅在首屏公开主页返回空列表时，通过 JSON `/c/u/feed/userpost`（version="8"）读取精确 `hide_post` 字段。
        if p == 1 && u.user_id > 0 && !norm_portrait.is_empty() {
            let is_hidden = self.probe_userpost_hidden_json(u.user_id, b).await;
            self.set_hidden_posts_cache(norm_portrait, is_hidden);
        }
        Ok(posts)
    }

    pub(super) fn get_hidden_posts_cache(&self, portrait: &str) -> Option<bool> {
        let now = Instant::now();
        let mut cache = self.hidden_posts_cache.lock().ok()?;
        if let Some((hidden, exp)) = cache.get(portrait) {
            if *exp > now {
                return Some(*hidden);
            }
            cache.remove(portrait);
        }
        None
    }

    pub(super) fn set_hidden_posts_cache(&self, portrait: String, hidden: bool) {
        if let Ok(mut cache) = self.hidden_posts_cache.lock() {
            let now = Instant::now();
            if cache.len() >= 2048 {
                cache.retain(|_, (_, exp)| *exp > now);
            }
            cache.insert(portrait, (hidden, now + Duration::from_secs(60)));
        }
    }

    pub(super) async fn probe_userpost_hidden_json(&self, uid: i64, b: &str) -> bool {
        if uid <= 0 {
            return false;
        }
        let Ok(v) = self
            .read_app_v(
                "/c/u/feed/userpost",
                form!["uid" => uid, "rn" => 20, "pn" => 1, "need_content" => 1],
                b,
                "8",
            )
            .await
        else {
            return false;
        };
        parse::userpost_json_indicates_hidden(&v)
    }

    pub(super) async fn resolve_user_impl(&self, q: &str, b: &str) -> Result<UserCard> {
        // 仅拉取基础资料卡（1 RTT），不再在此串行阻塞拉取 history()；需要近期发言的调用方并发拉取 get_user_posts
        self.lookup(q, b).await
    }

    pub(super) async fn get_user_posts_impl(&self, q: &str, p: u32, b: &str) -> Result<Vec<ContentSnapshot>> {
        self.history(&self.lookup(q, b).await?, p, b).await
    }

    pub(super) async fn search_users_impl(&self, query: &str, b: &str) -> Result<Vec<UserSearchItem>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(vec![]);
        }
        let direct = async {
            match parse_user_target(query) {
                Ok(
                    UserTarget::Portrait(_)
                    | UserTarget::TiebaUid(_)
                    | UserTarget::Numeric(_)
                    | UserTarget::UserName(_),
                ) => self.resolve_user(query, b).await.ok(),
                _ => None,
            }
        };
        let request = self.search_request(query, b)?;
        self.wait_read().await;
        let (resolved, results) = tokio::join!(direct, read_json(request));
        match results {
            Ok(v) => Ok(dossier::search_results(&v["data"], resolved.as_ref())),
            Err(_) if resolved.is_some() => {
                Ok(dossier::search_results(&Value::Null, resolved.as_ref()))
            }
            Err(e) => Err(e),
        }
    }

    pub(super) async fn discover_portraits_by_nickname_impl(
        &self,
        nickname: &str,
        bduss: Option<&str>,
    ) -> Result<Vec<(String, String, bool)>> {
        self.discover_portraits_by_nickname_with_exact_hint(nickname, bduss, None)
            .await
    }

    pub(super) async fn discover_portraits_by_nickname_with_exact_hint_impl(
        &self,
        nickname: &str,
        bduss: Option<&str>,
        external_exact_hit: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<Vec<(String, String, bool)>> {
        let trimmed = nickname.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let clean_word: String = trimmed.chars().take(80).collect();
        let mut counts = std::collections::HashMap::new();
        // 对整个 Channel 4 施加 1200ms 软超时，避免全站搜帖拖慢整体用户搜索；
        // 使用共享 deadline 可在第二条兜底超时时仍保留第一条已采集到的候选结果。
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(1200);

        let fetch_raw = |word: String| async move {
            let mut form = form![
                "word" => word,
                "pn" => "1",
                "rn" => "20",
                "only_thread" => "0",
                "_client_type" => "2",
                "_client_version" => ROUND9_CLIENT_VERSION,
            ];
            if let Some(b) = bduss.filter(|s| !s.is_empty()) {
                token(b, None)?;
                form.push(("BDUSS".into(), b.to_string()));
            }
            let signed = sign_app(form);
            self.wait_read().await;
            read_json(
                self.http
                    .post(format!("{APP}/c/s/searchpost"))
                    .form(&signed),
            )
            .await
        };

        if let Ok(Ok(v)) = tokio::time::timeout_at(deadline, fetch_raw(clean_word.clone())).await {
            dossier::collect_nickname_candidates_from_searchpost(&v, trimmed, &mut counts);
        }

        let has_exact = counts.values().any(|(_, is_exact, _)| *is_exact)
            || external_exact_hit
                .as_ref()
                .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
        if !has_exact
            && trimmed.chars().count() >= 2
            && !trimmed.starts_with("tb.1.")
            && !trimmed.chars().all(|c| c.is_ascii_digit())
            && tokio::time::Instant::now() < deadline
            && let Ok(Ok(v)) =
                tokio::time::timeout_at(deadline, fetch_raw(format!("回复 {clean_word}"))).await
        {
            dossier::collect_nickname_candidates_from_searchpost(&v, trimmed, &mut counts);
        }

        let mut ranked: Vec<(String, String, bool, usize)> = counts
            .into_iter()
            .map(|(portrait, (matched_nick, is_exact, freq))| (portrait, matched_nick, is_exact, freq))
            .collect();
        ranked.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| b.3.cmp(&a.3))
                .then_with(|| a.0.cmp(&b.0))
        });
        ranked.truncate(8);
        Ok(ranked
            .into_iter()
            .map(|(portrait, matched_nick, is_exact, _)| (portrait, matched_nick, is_exact))
            .collect())
    }

    pub(super) async fn get_user_follow_forums_impl(
        &self,
        portrait: &str,
        user_id: i64,
        b: &str,
    ) -> Result<Vec<UserForumFootprint>> {
        let uid = if user_id > 0 {
            user_id
        } else {
            self.profile(0, portrait, b).await?.user_id
        };
        let result = self
            .read_pc(
                "/c/f/forum/like",
                form![
                    "friend_uid"=>uid, "page_no"=>1, "page_size"=>200, "is_guest"=>1
                ],
                b,
            )
            .await;
        match result {
            Ok(v) => Ok(dossier::follows(&v)),
            Err(TiebaError::Remote {
                code: 4 | 404 | 403 | 230007,
                ..
            }) => Ok(vec![]),
            Err(e) => Err(e),
        }
    }

    pub(super) async fn probe_user_forum_level_impl(
        &self,
        fid: i64,
        fname: &str,
        portrait: &str,
        b: &str,
    ) -> Result<Option<UserForumFootprint>> {
        if fid <= 0 || fname.trim().is_empty() || portrait.trim().is_empty() {
            return Ok(None);
        }
        self.wait_read().await;
        let req = self
            .http
            .post(format!("{APP}/c/f/forum/getUserForumLevelInfo"))
            .form(&sign_app(form![
                "forum_id"=>fid, "friend_portrait"=>portrait, "BDUSS"=>b,
                "_client_type"=>2, "_client_version"=>LEGACY
            ]));
        match read_json(req).await {
            Ok(v) => Ok(dossier::forum_level(&v, fid, fname)),
            Err(TiebaError::Remote {
                code: 4 | 404 | 403 | 230007,
                ..
            }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub(super) async fn search_user_posts_in_forum_impl(
        &self,
        fid: i64,
        fname: &str,
        user_name: &str,
        b: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        let user_name = user_name.trim();
        if fid <= 0 || fname.trim().is_empty() || user_name.is_empty() {
            return Ok(vec![]);
        }
        let result = self
            .read_pc(
                "/c/s/searchpost",
                form![
                    "kw"=>fname, "word"=>user_name, "user_name"=>user_name,
                    "only_thread"=>0, "pn"=>1, "rn"=>30, "sm"=>1
                ],
                b,
            )
            .await;
        match result {
            Ok(v) => Ok(dossier::forum_posts(&v, fid, fname, user_name)),
            Err(TiebaError::Remote {
                code: 4 | 404 | 429 | 220001,
                ..
            }) => Ok(vec![]),
            Err(e) => Err(e),
        }
    }

    pub(super) async fn search_user_posts_global_impl(
        &self,
        user_name: &str,
        nick_name: &str,
        portrait: &str,
        b: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        let clean_un = parse::clean_user_name(user_name);
        let clean_nick = nick_name.trim();
        let query_name = if !parse::is_visually_blank_name(clean_nick) && clean_nick != "-" {
            clean_nick
        } else if !clean_un.is_empty() && !parse::is_visually_blank_name(&clean_un) {
            clean_un.as_str()
        } else {
            return Ok(vec![]);
        };
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();

        // 严格使用公开 `/c/s/searchpost`（已废弃/403 的 `/f/search/ures` 严禁调用），
        // 2.5s 软超时保护，并在 `global_user_posts` 中严格校验 portrait / `<a portrait="...">` 防串人。
        let pc_res = tokio::time::timeout(
            Duration::from_millis(2500),
            self.read_pc(
                "/c/s/searchpost",
                form![
                    "kw"=>"", "word"=>query_name,
                    "only_thread"=>0, "pn"=>1, "rn"=>30, "sm"=>1
                ],
                b,
            ),
        )
        .await;
        if let Ok(Ok(v)) = pc_res {
            for item in dossier::global_user_posts(&v, &clean_un, clean_nick, portrait) {
                let dedup = format!("{}:{}", item.tid, item.pid.unwrap_or(0));
                if seen.insert(dedup) {
                    out.push(item);
                }
            }
        }
        Ok(out)
    }

    pub(super) async fn get_user_panel_impl(
        &self,
        portrait: &str,
        b: &str,
    ) -> Result<Option<UserPanelInfo>> {
        let cp = parse::clean_portrait(portrait);
        if cp.is_empty() {
            return Ok(None);
        }
        {
            let now = Instant::now();
            if let Ok(mut cache) = self.panel_cache.lock()
                && let Some((info, exp)) = cache.get(&cp)
            {
                if *exp > now {
                    return Ok(info.clone());
                }
                cache.remove(&cp);
            }
        }
        self.wait_read().await;
        let req = self
            .http
            .get(format!("{WEB}/home/get/panel"))
            .query(&[("id", cp.as_str())])
            .header("Referer", format!("{WEB}/"));
        let req = if !b.trim().is_empty() {
            req.header("Cookie", format!("BDUSS={}", b.trim()))
        } else {
            req
        };
        let panel = match tokio::time::timeout(Duration::from_millis(2500), json(req)).await {
            Ok(Ok(v)) => parse::user_panel(&v),
            _ => return Ok(None),
        };
        if let Ok(mut cache) = self.panel_cache.lock() {
            let now = Instant::now();
            if cache.len() >= 2048 {
                cache.retain(|_, (_, exp)| *exp > now);
            }
            cache.insert(cp, (panel.clone(), now + Duration::from_secs(300)));
        }
        Ok(panel)
    }

    pub(super) async fn lookup_user_portrait_impl(
        &self,
        user_id: i64,
        user_name: &str,
        b: &str,
    ) -> Result<Option<String>> {
        let name = user_name.trim();
        // 主资料请求失败且面板也没查到时回传错误，避免调用方把瞬时故障当作“确实没有”长期缓存。
        let mut profile_error = None;
        if user_id > 0 {
            // 直接按 uid 请求主资料；不能走 `lookup`，纯数字会先被当作贴吧号而查到别人。
            let result: Result<w::Profile> = self
                .proto(
                    "/c/u/user/profile",
                    303012,
                    w::ProfileReq {
                        common: common(b, VERSION),
                        uid: user_id,
                        friend_uid_portrait: String::new(),
                        page: 1,
                        need_post_count: 0,
                    },
                )
                .await;
            match result {
                Ok(r) if r.user.id == user_id => {
                    let portrait = parse::clean_portrait(&r.user.portrait);
                    if !portrait.is_empty() {
                        return Ok(Some(portrait));
                    }
                }
                Err(e) => profile_error = Some(e),
                _ => {}
            }
        }
        if name.is_empty() {
            return profile_error.map_or(Ok(None), Err);
        }
        self.wait_read().await;
        let req = self
            .http
            .get(format!("{WEB}/home/get/panel"))
            .query(&[("un", name)]);
        let req = if b.is_empty() {
            req
        } else {
            self.web(req, b, None)?
        };
        let data = json(req).await?;
        let portrait = parse::clean_portrait(&string(&data["data"]["portrait"]));
        if portrait.is_empty() {
            return profile_error.map_or(Ok(None), Err);
        }
        Ok(Some(portrait))
    }

    pub(super) async fn lookup_user_name_by_tieba_uid_impl(
        &self,
        tieba_uid: i64,
        b: &str,
    ) -> Result<Option<String>> {
        if tieba_uid <= 0 {
            return Ok(None);
        }
        let result: Result<w::Profile> = self
            .proto(
                "/c/u/user/getUserByTiebaUid",
                309702,
                w::TiebaIdReq {
                    common: common(b, VERSION),
                    tieba_uid: tieba_uid.to_string(),
                },
            )
            .await;
        Ok(result
            .ok()
            .map(|r| parse::clean_user_name(&r.user.name))
            .filter(|s| !s.is_empty()))
    }

    pub(super) async fn check_user_posts_hidden_impl(&self, portrait_or_uid: &str, b: &str) -> Result<bool> {
        let cp = parse::clean_portrait(portrait_or_uid);
        if !cp.is_empty()
            && let Some(cached) = self.get_hidden_posts_cache(&cp)
        {
            return Ok(cached);
        }
        let u = self.lookup(portrait_or_uid, b).await?;
        let norm_portrait = parse::clean_portrait(&u.portrait);
        if !norm_portrait.is_empty()
            && let Some(cached) = self.get_hidden_posts_cache(&norm_portrait)
        {
            return Ok(cached);
        }
        let is_hidden = self.probe_userpost_hidden_json(u.user_id, b).await;
        if !norm_portrait.is_empty() {
            self.set_hidden_posts_cache(norm_portrait, is_hidden);
        }
        Ok(is_hidden)
    }
}
