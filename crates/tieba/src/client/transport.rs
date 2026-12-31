use super::*;

impl RealTiebaClient {
    pub fn new() -> Result<Self> {
        Self::with_guard(TestWriteGuard::from_env())
    }

    pub fn with_guard(mut guard: TestWriteGuard) -> Result<Self> {
        let env = TestWriteGuard::from_env();
        if env.enabled {
            if guard.enabled {
                guard
                    .allowed_fids
                    .retain(|fid| env.allowed_fids.contains(fid));
                guard
                    .allowed_targets
                    .retain(|id| env.allowed_targets.contains(id));
            } else {
                guard = env;
            }
        }
        Ok(Self {
            http: http()
                .build()
                .map_err(|_| TiebaError::Network("无法初始化网络连接"))?,
            guard,
            reads_interactive: limit_with_burst(40, 64),
            reads_background: limit_with_burst(6, 10),
            reads_total: limit_with_burst(48, 72),
            login: limit(2),
            bans: limit(1),
            edits: limit(2),
            interactions: limit_with_burst(8, 16),
            replies: limit_with_burst(4, 6),
            appeals: limit(1),
            tokens: Mutex::default(),
            stoken_cache: Arc::new(std::sync::Mutex::default()),
            stoken_inflight: Arc::new(std::sync::Mutex::default()),
            verified: Mutex::default(),
            forum_names: std::sync::Mutex::default(),
            forum_details: std::sync::Mutex::default(),
            bawu_members_cache: std::sync::Mutex::default(),
            first_post_cache: std::sync::Mutex::default(),
            agree_thread_strategy: std::sync::Mutex::default(),
            panel_cache: std::sync::Mutex::default(),
            hidden_posts_cache: std::sync::Mutex::default(),
            reply_app_cooldown: std::sync::Mutex::default(),
            im_transport_cooldown: std::sync::Mutex::default(),
            deleted: Mutex::default(),
            qr: qr::Sessions::default(),
        })
    }

    pub(super) async fn wait_read(&self) {
        self.wait_read_n(1).await;
    }

    /// 交互浏览只受自身额度限制；仍会尽量记入总额度，让后台任务主动让路。
    pub(super) async fn wait_read_n(&self, n: u32) {
        let count = NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN);
        match current_read_lane() {
            ReadLane::Interactive => {
                let _ = self.reads_interactive.until_n_ready(count).await;
                let _ = self.reads_total.check_n(count);
            }
            ReadLane::Background => {
                let _ = self.reads_background.until_n_ready(count).await;
                let _ = self.reads_total.until_n_ready(count).await;
            }
        }
    }

    pub(super) fn get_cached_forum_name(&self, fid: i64) -> Option<String> {
        let mut map = self.forum_names.lock().ok()?;
        let now = Instant::now();
        if let Some((name, exp)) = map.get(&fid) {
            if *exp > now {
                return Some(name.clone());
            }
            map.remove(&fid);
        }
        None
    }

    pub(super) fn put_cached_forum_name(&self, fid: i64, fname: &str) {
        let fname = fname.trim();
        if fid <= 0 || fname.is_empty() {
            return;
        }
        if let Ok(mut map) = self.forum_names.lock() {
            let now = Instant::now();
            if map.len() >= FORUM_NAME_CACHE_MAX && !map.contains_key(&fid) {
                map.retain(|_, (_, exp)| *exp > now);
                if map.len() >= FORUM_NAME_CACHE_MAX
                    && let Some(oldest) = map.iter().min_by_key(|(_, (_, exp))| *exp).map(|(k, _)| *k)
                {
                    map.remove(&oldest);
                }
            }
            map.insert(fid, (fname.to_string(), now + FORUM_NAME_CACHE_TTL));
        }
    }

    pub(super) async fn proto<M: Message + Default>(
        &self,
        path: &str,
        cmd: u32,
        req: impl Message,
    ) -> Result<M> {
        self.wait_read().await;
        let part = reqwest::multipart::Part::bytes(
            w::Request {
                data: req.encode_to_vec(),
            }
            .encode_to_vec(),
        )
        .file_name("file");
        let req = self
            .http
            .post(format!("{APP}{path}?cmd={cmd}"))
            .header("x_bd_data_type", "protobuf")
            .multipart(reqwest::multipart::Form::new().part("data", part));
        decode(&bytes(send(req).await?).await?, cmd == 301007, cmd)
    }

    pub(super) fn get_cached_first_post_id(&self, tid: i64) -> Option<i64> {
        if tid <= 0 {
            return None;
        }
        self.first_post_cache.lock().ok()?.get(&tid).copied()
    }

    pub(super) fn put_cached_first_post_id(&self, tid: i64, first_pid: i64) {
        if tid <= 0 || first_pid <= 0 {
            return;
        }
        if let Ok(mut map) = self.first_post_cache.lock() {
            if map.len() >= FIRST_POST_CACHE_MAX && !map.contains_key(&tid) {
                let to_remove: Vec<i64> = map.keys().take(FIRST_POST_CACHE_MAX / 4).copied().collect();
                for k in to_remove {
                    map.remove(&k);
                }
            }
            map.insert(tid, first_pid);
        }
    }

    pub(crate) fn feed_meta_from_proto(r: &w::Feed) -> tieba_prime_domain::ForumFeedMeta {
        let mut nav_tabs = Vec::new();
        if let Some(info) = &r.nav_tab_info {
            for t in &info.tab {
                let tab_name = t.tab_name.trim().to_string();
                if tab_name.is_empty()
                    || nav_tabs
                        .iter()
                        .any(|x: &tieba_prime_domain::ForumNavTab| {
                            x.tab_id == i64::from(t.tab_id) && x.tab_name == tab_name
                        })
                {
                    continue;
                }
                nav_tabs.push(tieba_prime_domain::ForumNavTab {
                    tab_id: i64::from(t.tab_id),
                    tab_name,
                    tab_type: t.tab_type,
                    is_general_tab: t.is_general_tab != 0,
                });
            }
        }
        let mut good_classifies = Vec::new();
        for c in &r.forum.good_classify {
            let class_name = if !c.class_name.trim().is_empty() {
                c.class_name.trim().to_string()
            } else {
                c.name.trim().to_string()
            };
            let class_id = if c.class_id != 0 {
                c.class_id
            } else {
                c.id as i32
            };
            if class_name.is_empty()
                || good_classifies
                    .iter()
                    .any(|x: &tieba_prime_domain::ForumGoodClassify| {
                        x.class_id == class_id && x.class_name == class_name
                    })
            {
                continue;
            }
            good_classifies.push(tieba_prime_domain::ForumGoodClassify {
                class_id,
                class_name,
            });
        }
        let slogan = {
            let s = r.forum.slogan.trim().to_string();
            (!s.is_empty()).then_some(s)
        };
        let user_level = (r.forum.level_id > 0).then(|| tieba_prime_domain::ForumUserLevel {
            level_id: r.forum.level_id,
            level_name: r.forum.level_name.trim().to_string(),
            cur_score: r.forum.cur_score.max(0),
            levelup_score: r.forum.levelup_score.max(0),
        });
        let raw_post = (r.forum.post_num > 0).then_some(i64::from(r.forum.post_num));
        let raw_thread = (r.forum.thread_num > 0).then_some(i64::from(r.forum.thread_num));
        let (post_num, thread_num) =
            if tieba_prime_domain::is_placeholder_forum_stats(raw_post, raw_thread) {
                (None, None)
            } else {
                (raw_post, raw_thread)
            };
        tieba_prime_domain::ForumFeedMeta {
            nav_tabs,
            good_classifies,
            member_num: (r.forum.member_num > 0).then_some(i64::from(r.forum.member_num)),
            post_num,
            thread_num,
            slogan,
            avatar_url: None,
            user_level,
        }
    }

    pub(super) async fn fetch_frs_page(
        &self,
        fid: i64,
        name: &str,
        p: u32,
        sort: i32,
        query: &crate::gateway::ForumThreadsQuery,
        b: &str,
    ) -> Result<crate::gateway::ForumFeedResult> {
        let is_good = if query.is_good || query.cid.is_some() {
            1
        } else {
            0
        };
        let cid = query.cid.unwrap_or(0);
        let is_default_navtab = if is_good == 0 && cid == 0 { 1 } else { 0 };
        let r: w::Feed = self
            .proto(
                "/c/f/frs/page",
                301001,
                w::FeedReq {
                    common: common(b, LEGACY),
                    kw: name.into(),
                    pn: if p == 1 { 0 } else { page(p)? },
                    rn: 30,
                    rn_need: 35,
                    is_good,
                    cid,
                    // Live Baidu /c/f/frs/page returns 0 threads for sort_type=2/5; sort_type=3 is the hot/trending feed.
                    sort_type: if sort == 2 { 3 } else { sort },
                    is_default_navtab,
                },
            )
            .await?;
        let resolved_fid = if fid > 0 {
            if r.forum.id != fid {
                return Err(TiebaError::Invalid("贴吧名称与编号不符"));
            }
            fid
        } else if r.forum.id > 0 {
            r.forum.id
        } else {
            return Err(TiebaError::Invalid("贴吧名称与编号不符"));
        };
        if !r.forum.name.is_empty() {
            self.put_cached_forum_name(resolved_fid, &r.forum.name);
        }
        let target_name = if !r.forum.name.is_empty() {
            r.forum.name.as_str()
        } else {
            name
        };
        let norm_target = target_name.trim().trim_end_matches('吧').to_lowercase();
        for t in &r.thread_list {
            if t.id > 0 && t.first_post_id > 0 {
                self.put_cached_first_post_id(t.id, t.first_post_id);
            }
        }
        let meta = Self::feed_meta_from_proto(&r);
        let items = r
            .thread_list
            .iter()
            .filter(|t| {
                if t.fname.trim().is_empty() || norm_target.is_empty() {
                    return true;
                }
                t.fname.trim().trim_end_matches('吧').to_lowercase() == norm_target
            })
            .filter_map(|t| parse::thread(t, resolved_fid, target_name, &r.user_list))
            .collect();
        Ok(crate::gateway::ForumFeedResult {
            page: Page {
                items,
                has_more: r.page.has_more != 0,
            },
            meta: Some(meta),
        })
    }

    pub(super) fn preferred_agree_strategy(&self) -> AgreeThreadStrategy {
        if let Ok(mut guard) = self.agree_thread_strategy.lock() {
            let now = Instant::now();
            if let Some((strategy, exp)) = *guard {
                if exp > now {
                    return strategy;
                }
                *guard = None;
            }
        }
        AgreeThreadStrategy::ZeroObj3
    }

    pub(super) fn remember_agree_strategy(&self, strategy: AgreeThreadStrategy) {
        if let Ok(mut guard) = self.agree_thread_strategy.lock() {
            *guard = Some((strategy, Instant::now() + AGREE_STRATEGY_TTL));
        }
    }

    pub(super) fn is_cooldown_active(map: &std::sync::Mutex<HashMap<String, Instant>>, bduss: &str) -> bool {
        let b = bduss.trim();
        if b.is_empty() {
            return false;
        }
        let key = actor_digest(b);
        let Ok(mut guard) = map.lock() else {
            return false;
        };
        let now = Instant::now();
        if let Some(exp) = guard.get(&key) {
            if *exp > now {
                return true;
            }
            guard.remove(&key);
        }
        false
    }

    pub(super) fn mark_cooldown(
        map: &std::sync::Mutex<HashMap<String, Instant>>,
        bduss: &str,
        ttl: Duration,
    ) {
        let b = bduss.trim();
        if b.is_empty() {
            return;
        }
        let key = actor_digest(b);
        if let Ok(mut guard) = map.lock() {
            let now = Instant::now();
            if guard.len() >= COOLDOWN_MAP_MAX && !guard.contains_key(&key) {
                guard.retain(|_, exp| *exp > now);
                if guard.len() >= COOLDOWN_MAP_MAX
                    && let Some(oldest) = guard
                        .iter()
                        .min_by_key(|(_, exp)| *exp)
                        .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest);
                }
            }
            guard.insert(key, now + ttl);
        }
    }

    pub(super) fn clear_cooldown(map: &std::sync::Mutex<HashMap<String, Instant>>, bduss: &str) {
        let b = bduss.trim();
        if b.is_empty() {
            return;
        }
        if let Ok(mut guard) = map.lock() {
            guard.remove(&actor_digest(b));
        }
    }

    pub(super) fn is_reply_app_in_cooldown(&self, bduss: &str) -> bool {
        Self::is_cooldown_active(&self.reply_app_cooldown, bduss)
    }

    pub(super) fn mark_reply_app_cooldown(&self, bduss: &str) {
        Self::mark_cooldown(&self.reply_app_cooldown, bduss, REPLY_APP_COOLDOWN_TTL);
    }

    pub(super) fn clear_reply_app_cooldown(&self, bduss: &str) {
        Self::clear_cooldown(&self.reply_app_cooldown, bduss);
    }

    pub(super) fn is_im_transport_in_cooldown(&self, bduss: &str) -> bool {
        Self::is_cooldown_active(&self.im_transport_cooldown, bduss)
    }

    pub(super) fn mark_im_transport_cooldown(&self, bduss: &str) {
        Self::mark_cooldown(&self.im_transport_cooldown, bduss, IM_TRANSPORT_COOLDOWN_TTL);
    }

    /// 轻量查询主题帖主楼 `first_post_id`（先查内存缓存，未命中再发 `rn = 2` 极小页请求）。
    pub(super) async fn resolve_first_post_id(&self, tid: i64, bduss: &str) -> Option<i64> {
        if let Some(cached) = self.get_cached_first_post_id(tid) {
            return Some(cached);
        }
        let res: w::Posts = self
            .proto(
                "/c/f/pb/page",
                302001,
                w::PostsReq {
                    common: common(bduss, LEGACY),
                    kz: tid,
                    lz: 0,
                    r: 0,
                    pid: 0,
                    with_floor: 0,
                    floor_rn: 0,
                    rn: 2,
                    pn: 1,
                },
            )
            .await
            .ok()?;
        let first_pid = (res.thread.first_post_id > 0)
            .then_some(res.thread.first_post_id)
            .or_else(|| {
                res.post_list
                    .iter()
                    .find(|p| p.floor == 1 && p.id > 0)
                    .or_else(|| res.post_list.iter().find(|p| p.id > 0))
                    .map(|p| p.id)
            })?;
        self.put_cached_first_post_id(tid, first_pid);
        Some(first_pid)
    }

    pub(super) fn has_learned_agree_strategy(&self) -> bool {
        if let Ok(mut guard) = self.agree_thread_strategy.lock() {
            let now = Instant::now();
            if let Some((_, exp)) = *guard {
                if exp > now {
                    return true;
                }
                *guard = None;
            }
        }
        false
    }

    /// 按偏好记忆执行主题帖点赞（`target_pid == 0`），命中偏好且已有 `first_post_id` 缓存时 1 RTT 直达。
    pub(super) async fn execute_thread_agree_with_strategy<Op, OpFut, Resolve, ResolveFut>(
        &self,
        tid: i64,
        prefer_first_pid: bool,
        mut op: Op,
        mut resolve_first_pid: Resolve,
    ) -> Result<i64>
    where
        Op: FnMut(i64, i32) -> OpFut,
        OpFut: std::future::Future<Output = Result<i64>>,
        Resolve: FnMut() -> ResolveFut,
        ResolveFut: std::future::Future<Output = Option<i64>>,
    {
        let has_learned = self.has_learned_agree_strategy();
        let preferred = self.preferred_agree_strategy();
        let mut cached_first_pid = self.get_cached_first_post_id(tid);
        let accepted = |code: i64| matches!(code, 0 | 3280001 | 3280002);

        // 冷启或取消点赞且已从推荐流/贴吧列表/看帖预热到 first_post_id 时，直接优先 (first_pid, obj_type=1) 1 RTT 直达，
        // 避免先撞一次 (0, 3) -> 3280004 白白浪费 300ms+。
        let strategies: [AgreeThreadStrategy; 3] =
            if (!has_learned || (prefer_first_pid && cached_first_pid.is_some()))
                && cached_first_pid.is_some()
            {
            [
                AgreeThreadStrategy::FirstPidObj1,
                AgreeThreadStrategy::FirstPidObj3,
                AgreeThreadStrategy::ZeroObj3,
            ]
        } else {
            match preferred {
                AgreeThreadStrategy::ZeroObj3 => [
                    AgreeThreadStrategy::ZeroObj3,
                    AgreeThreadStrategy::FirstPidObj3,
                    AgreeThreadStrategy::FirstPidObj1,
                ],
                AgreeThreadStrategy::FirstPidObj3 => [
                    AgreeThreadStrategy::FirstPidObj3,
                    AgreeThreadStrategy::FirstPidObj1,
                    AgreeThreadStrategy::ZeroObj3,
                ],
                AgreeThreadStrategy::FirstPidObj1 => [
                    AgreeThreadStrategy::FirstPidObj1,
                    AgreeThreadStrategy::FirstPidObj3,
                    AgreeThreadStrategy::ZeroObj3,
                ],
            }
        };

        let mut last_code: Option<i64> = None;
        let mut resolved_attempted = false;
        for strategy in strategies {
            let (req_pid, req_obj_type) = match strategy {
                AgreeThreadStrategy::ZeroObj3 => (0, 3),
                AgreeThreadStrategy::FirstPidObj3 | AgreeThreadStrategy::FirstPidObj1 => {
                    if cached_first_pid.is_none() && !resolved_attempted {
                        resolved_attempted = true;
                        cached_first_pid = resolve_first_pid().await;
                    }
                    let Some(fp) = cached_first_pid else {
                        continue;
                    };
                    let obj = if strategy == AgreeThreadStrategy::FirstPidObj3 {
                        3
                    } else {
                        1
                    };
                    (fp, obj)
                }
            };
            let code = op(req_pid, req_obj_type).await?;
            if accepted(code) {
                self.remember_agree_strategy(strategy);
                return Ok(code);
            }
            last_code = Some(code);
            if code != 3280004 {
                return Ok(code);
            }
        }
        Ok(last_code.unwrap_or(3280004))
    }

    /// TiebaLite 同款移动/桌面网页回帖降级通道：
    /// 当 App `/c/c/post/add` 触发风控或验证码时，自动使用 `tieba.baidu.com/f/commit/post/add` 重试。
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn web_reply_once(
        &self,
        url: &str,
        ua: &str,
        tid: i64,
        fields: &Form,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<Option<(Option<i64>, Option<u32>)>> {
        let send_once = |effective_stoken: Option<String>| async move {
            let req = self
                .http
                .post(url)
                .timeout(WEB_POST_TIMEOUT)
                .header(COOKIE, token(bduss, effective_stoken.as_deref())?)
                .header(reqwest::header::USER_AGENT, ua)
                .header(
                    reqwest::header::ACCEPT,
                    "application/json, text/javascript, */*; q=0.01",
                )
                .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9")
                .header("Referer", format!("{WEB}/p/{tid}"))
                .header("Origin", WEB)
                .header("X-Requested-With", "XMLHttpRequest")
                .form(fields);
            let res = req.send().await.map_err(|e| {
                TiebaError::Network(if e.is_timeout() {
                    "连接超时"
                } else {
                    "请检查网络连接"
                })
            })?;
            Ok::<Response, TiebaError>(res)
        };

        let mut res = send_once(self.effective_tieba_stoken(bduss, stoken)).await?;
        if res.status().is_redirection() && self.sync_tieba_stoken(bduss, None).await?.is_some() {
            res = send_once(self.effective_tieba_stoken(bduss, stoken)).await?;
        }
        if !res.status().is_success() {
            return Ok(None);
        }
        let raw = bytes(res).await?;
        let Ok(v) = serde_json::from_slice::<Value>(&raw) else {
            return Ok(None);
        };
        let code = v
            .get("err_code")
            .or_else(|| v.get("no"))
            .or_else(|| v.get("error_code"))
            .map(string)
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(-1);
        let err_msg = v
            .get("err_msg")
            .or_else(|| v.get("error"))
            .or_else(|| v.get("error_msg"))
            .or_else(|| v.get("errmsg"))
            .map(string)
            .unwrap_or_default();
        if code == 0 && !response_requires_vcode(code, &err_msg, &v) {
            let pid = [
                num(&v["data"]["pid"]),
                num(&v["data"]["post_id"]),
                num(&v["pid"]),
            ]
            .into_iter()
            .find(|id| *id > 0);
            let floor = [
                num(&v["data"]["floor_num"]),
                num(&v["data"]["floor"]),
                num(&v["floor"]),
            ]
            .into_iter()
            .find(|f| *f > 0)
            .and_then(|f| u32::try_from(f).ok());
            return Ok(Some((pid, floor)));
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn web_reply_fallback(
        &self,
        fid: i64,
        clean_name: &str,
        tid: i64,
        content: &str,
        quote_id: Option<i64>,
        floor_num: Option<u32>,
        tbs: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<Option<(Option<i64>, Option<u32>)>> {
        // 真号测试双白名单硬围栏（纵深防御，确保所有网页回避通道 100% 强制校验）
        self.guard.check_forum_write(fid)?;
        self.guard.check_target_write(fid, &tid.to_string())?;

        if self.get_cached_stoken(bduss).is_none()
            && stoken.map(str::trim).unwrap_or_default().is_empty()
        {
            let _ = self.sync_tieba_stoken(bduss, None).await;
        }
        let mut desktop_fields = form![
            "ie" => "utf-8",
            "kw" => clean_name,
            "fid" => fid,
            "tid" => tid,
            "content" => content,
            "tbs" => tbs,
            "vcode_md5" => "",
            "rich_text" => "1",
            "files" => "[]",
            "mouse_pwd_isclick" => "0",
            "__type__" => "reply",
        ];
        if let Some(qid) = quote_id.filter(|v| *v > 0) {
            desktop_fields.push(("repostid".into(), qid.to_string()));
            desktop_fields.push(("quote_id".into(), qid.to_string()));
            if let Some(fn_num) = floor_num.filter(|v| *v > 0) {
                desktop_fields.push(("floor_num".into(), fn_num.to_string()));
            }
        }

        let mut wap_fields = form![
            "co" => content,
            "ti" => tid,
            "fid" => fid,
            "word" => clean_name,
            "tbs" => tbs,
            "src" => "1",
            "z" => tid,
            "lp_type" => "0",
            "lp_sub_type" => "0",
            "new_vcode" => "1",
            "tag" => "11",
            "is_ajax" => "1",
        ];
        if let Some(qid) = quote_id.filter(|v| *v > 0) {
            wap_fields.push(("pid".into(), qid.to_string()));
            wap_fields.push(("repostid".into(), qid.to_string()));
            wap_fields.push(("is_floor".into(), "1".into()));
            if let Some(fn_num) = floor_num.filter(|v| *v > 0) {
                wap_fields.push(("floor_num".into(), fn_num.to_string()));
            }
        }

        let desktop_url = format!("{WEB}/f/commit/post/add");
        let wap_url = format!("{WEB}/mo/q/apubpost");
        let prefer_wap = quote_id.filter(|v| *v > 0).is_none();

        let (first, second) = if prefer_wap {
            (
                (wap_url.as_str(), MOBILE_WAP_UA, &wap_fields),
                (desktop_url.as_str(), DESKTOP_CHROME_UA, &desktop_fields),
            )
        } else {
            (
                (desktop_url.as_str(), DESKTOP_CHROME_UA, &desktop_fields),
                (wap_url.as_str(), MOBILE_WAP_UA, &wap_fields),
            )
        };

        if let Ok(Some(hit)) = self
            .web_reply_once(first.0, first.1, tid, first.2, bduss, stoken)
            .await
        {
            return Ok(Some(hit));
        }
        self.web_reply_once(second.0, second.1, tid, second.2, bduss, stoken)
            .await
    }

    pub(super) async fn pc(&self, path: &str, form: Form, b: &str) -> Result<Value> {
        json(
            self.app_cookie(self.http.post(format!("{APP}{path}")), b)?
                .form(&sign_web(form)),
        )
        .await
    }

    pub(super) async fn read_pc(&self, path: &str, form: Form, b: &str) -> Result<Value> {
        self.wait_read().await;
        let req = self.http.post(format!("{APP}{path}")).form(&sign_web(form));
        read_json(if b.is_empty() {
            req
        } else {
            self.app_cookie(req, b)?
        })
        .await
    }

    /// 移动端 App 协议的只读接口（`sign_app` 签名 + 读限流）。
    pub(super) async fn read_app(&self, path: &str, form: Form, b: &str) -> Result<Value> {
        self.read_app_v(path, form, b, LEGACY).await
    }

    /// 指定 `_client_version` 的移动端 App 协议只读接口（`sign_app` 签名 + 读限流）。
    pub(super) async fn read_app_v(&self, path: &str, form: Form, b: &str, version: &str) -> Result<Value> {
        let form = app_form_with_version(form, b, version)?;
        self.wait_read().await;
        read_json(self.http.post(format!("{APP}{path}")).form(&form)).await
    }

    /// 可选登录态的移动端 App 协议只读接口（`bduss` 为空时不带 `BDUSS`）。
    pub(super) async fn read_app_optional_v(
        &self,
        path: &str,
        mut form: Form,
        bduss: Option<&str>,
        version: &str,
    ) -> Result<Value> {
        if let Some(b) = bduss.map(str::trim).filter(|s| !s.is_empty()) {
            form.push(("BDUSS".into(), b.to_string()));
        }
        form.push(("_client_type".into(), "2".into()));
        form.push(("_client_version".into(), version.into()));
        let signed = sign_app(form);
        self.wait_read().await;
        read_json(self.http.post(format!("{APP}{path}")).form(&signed)).await
    }

    /// 带可选登录态的网页端只读查询。
    pub(super) async fn read_web(&self, path: &str, query: &Form, b: &str) -> Result<Value> {
        let mut req = self
            .http
            .get(format!("{WEB}{path}"))
            .query(query)
            .header(reqwest::header::USER_AGENT, PM_MOBILE_UA)
            .header("Referer", "https://tieba.baidu.com/");
        if !b.trim().is_empty() {
            req = req.header(COOKIE, token(b.trim(), None)?);
        }
        self.wait_read().await;
        read_json(req).await
    }

    pub(super) async fn web_form(
        &self,
        path: &str,
        b: &str,
        s: Option<&str>,
        form: Form,
    ) -> Result<Value> {
        if self.get_cached_stoken(b).is_none() && s.map(str::trim).unwrap_or_default().is_empty() {
            let _ = self.sync_tieba_stoken(b, None).await;
        }
        let stoken_refreshed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let result = self
            .with_tbs_retry(b, s, |tbs| {
                let mut fields = form.clone();
                fields.push(("tbs".into(), tbs));
                let stoken_refreshed = stoken_refreshed.clone();
                async move {
                    self.wait_read().await;
                    let first = json(
                        self.web(self.http.post(format!("{WEB}/mo/q/{path}")), b, s)?
                            .form(&fields),
                    )
                    .await;
                    let should_refresh_stoken = match &first {
                        Err(TiebaError::Remote { code: 302, .. })
                        | Err(TiebaError::Protocol(_)) => true,
                        Err(err) if err.is_auth_expired() => true,
                        _ => false,
                    };
                    if should_refresh_stoken
                        && !stoken_refreshed.swap(true, std::sync::atomic::Ordering::SeqCst)
                    {
                        self.invalidate_stoken(b);
                        if self.sync_tieba_stoken(b, None).await?.is_some() {
                            self.invalidate_tbs(b).await;
                            if let Ok(fresh_tbs) = self.tbs(b, s).await {
                                if let Some((_, val)) = fields.iter_mut().find(|(k, _)| k == "tbs")
                                {
                                    *val = fresh_tbs;
                                } else {
                                    fields.push(("tbs".into(), fresh_tbs));
                                }
                            }
                            self.wait_read().await;
                            return json(
                                self.web(self.http.post(format!("{WEB}/mo/q/{path}")), b, s)?
                                    .form(&fields),
                            )
                            .await;
                        }
                    }
                    first
                }
            })
            .await;
        // 仅当确认为 tbs 失效时才清理本地缓存，避免无关错误误清 tbs 导致下次白多 1 RTT。
        if result.as_ref().is_err_and(is_stale_tbs_error) {
            self.invalidate_tbs(b).await;
        }
        result
    }
}
