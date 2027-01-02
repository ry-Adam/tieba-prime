use super::*;

/// 按 BDUSS 确定性派生的 Android 贴吧客户端设备指纹（不含任何明文凭据）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DeviceFingerprint {
    pub(super) cuid: String,
    pub(super) cuid_galaxy2: String,
    pub(super) c3_aid: String,
    pub(super) client_id: String,
}

impl DeviceFingerprint {
    pub(super) fn for_bduss(bduss: &str) -> Self {
        let mut h1 = Md5::new();
        h1.update(b"tbprime-device-cuid:");
        h1.update(bduss.as_bytes());
        let d1 = h1.finalize();
        let hex_upper = hex::encode_upper(d1);

        let mut h2 = Md5::new();
        h2.update(b"tbprime-device-imei:");
        h2.update(bduss.as_bytes());
        let d2 = h2.finalize();
        let mut digits = String::with_capacity(15);
        for b in d2.iter().take(15) {
            digits.push((b'0' + (b % 10)) as char);
        }
        let cuid = format!("{hex_upper}|V{digits}");

        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let mut c3_suffix = String::with_capacity(24);
        for b in d1.iter().chain(d2.iter().take(8)) {
            c3_suffix.push(alphabet[(*b as usize) % alphabet.len()] as char);
        }
        let c3_aid = format!("A00-{c3_suffix}");

        let ts_tail = u32::from_be_bytes([d2[0], d2[1], d2[2], d2[3]]) % 900_000_000 + 100_000_000;
        let rand3 = u16::from_be_bytes([d2[4], d2[5]]) % 900 + 100;
        let client_id = format!("wappc_17{ts_tail}00_{rand3}");

        Self {
            cuid_galaxy2: cuid.clone(),
            cuid,
            c3_aid,
            client_id,
        }
    }
}


impl RealTiebaClient {
    pub(super) fn get_cached_stoken(&self, bduss: &str) -> Option<String> {
        if bduss.trim().is_empty() {
            return None;
        }
        let key = actor_digest(bduss.trim());
        let mut map = self.stoken_cache.lock().ok()?;
        let now = Instant::now();
        if let Some((st, exp)) = map.get(&key) {
            if *exp > now {
                return Some(st.clone());
            }
            map.remove(&key);
        }
        None
    }

    pub(super) fn put_cached_stoken_in(
        cache: &std::sync::Mutex<HashMap<String, (String, Instant)>>,
        bduss: &str,
        stoken: &str,
    ) {
        let b = bduss.trim();
        let s = stoken.trim();
        if b.is_empty() || s.is_empty() {
            return;
        }
        let key = actor_digest(b);
        if let Ok(mut map) = cache.lock() {
            let now = Instant::now();
            if map.len() >= STOKEN_CACHE_MAX && !map.contains_key(&key) {
                map.retain(|_, (_, exp)| *exp > now);
                if map.len() >= STOKEN_CACHE_MAX
                    && let Some(oldest) =
                        map.iter().min_by_key(|(_, (_, exp))| *exp).map(|(k, _)| k.clone())
                {
                    map.remove(&oldest);
                }
            }
            map.insert(key, (s.to_string(), now + STOKEN_CACHE_TTL));
        }
    }

    pub(super) fn is_cached_stoken_very_fresh(&self, bduss: &str) -> bool {
        if bduss.trim().is_empty() {
            return false;
        }
        let key = actor_digest(bduss.trim());
        let Ok(map) = self.stoken_cache.lock() else {
            return false;
        };
        let now = Instant::now();
        map.get(&key).is_some_and(|(_, exp)| {
            exp.saturating_duration_since(now) + Duration::from_secs(60) > STOKEN_CACHE_TTL
        })
    }

    pub(super) fn put_cached_stoken(&self, bduss: &str, stoken: &str) {
        Self::put_cached_stoken_in(&self.stoken_cache, bduss, stoken);
    }

    pub(super) fn invalidate_stoken(&self, bduss: &str) {
        let b = bduss.trim();
        if b.is_empty() {
            return;
        }
        let key = actor_digest(b);
        if let Ok(mut map) = self.stoken_cache.lock() {
            map.remove(&key);
        }
    }

    /// 优先使用已同步缓存的 `tieba.baidu.com` 专属 `STOKEN`，否则回退到调用方传入值。
    pub(super) fn effective_tieba_stoken(&self, bduss: &str, provided: Option<&str>) -> Option<String> {
        self.get_cached_stoken(bduss).or_else(|| {
            provided
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
    }

    /// 后台静默预热 `tieba.baidu.com` 专属 `STOKEN`（带 singleflight 防并发重复握手）。
    pub(super) fn spawn_stoken_warmup(&self, bduss: &str) {
        let b = bduss.trim();
        if b.is_empty() || self.get_cached_stoken(b).is_some() || token(b, None).is_err() {
            return;
        }
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let key = actor_digest(b);
        {
            let Ok(mut inflight) = self.stoken_inflight.lock() else {
                return;
            };
            if !inflight.insert(key.clone()) {
                return;
            }
        }
        let http = self.http.clone();
        let cache = Arc::clone(&self.stoken_cache);
        let inflight = Arc::clone(&self.stoken_inflight);
        let bduss_owned = b.to_string();
        tokio::spawn(async move {
            struct CleanupGuard {
                inflight: Arc<std::sync::Mutex<HashSet<String>>>,
                key: String,
            }
            impl Drop for CleanupGuard {
                fn drop(&mut self) {
                    if let Ok(mut set) = self.inflight.lock() {
                        set.remove(&self.key);
                    }
                }
            }
            let _cleanup = CleanupGuard { inflight, key };
            let _ = Self::sync_tieba_stoken_with_http(&http, &cache, &bduss_owned, None).await;
        });
    }

    pub(super) async fn sync_tieba_stoken_with_http(
        http: &Client,
        cache: &std::sync::Mutex<HashMap<String, (String, Instant)>>,
        bduss: &str,
        seed_location: Option<&str>,
    ) -> Result<Option<String>> {
        let b = bduss.trim();
        token(b, None)?;
        let base_web = url::Url::parse(WEB).expect("固定贴吧域名合法");
        let mut seeds: Vec<url::Url> = Vec::with_capacity(3);
        if let Some(loc) = seed_location
            && let Some(u) = resolve_allowed_baidu_redirect(&base_web, loc)
        {
            seeds.push(u);
        }
        if let Ok(u) = url::Url::parse(STOKEN_SYNC_SEED_URL)
            && !seeds.iter().any(|x| x.as_str() == u.as_str())
        {
            seeds.push(u);
        }
        if let Ok(u) = url::Url::parse(STOKEN_SYNC_FALLBACK_URL)
            && !seeds.iter().any(|x| x.as_str() == u.as_str())
        {
            seeds.push(u);
        }

        let mut synced_tieba_stoken: Option<String> = None;
        for seed in seeds {
            let mut current = seed;
            for _ in 0..STOKEN_SYNC_MAX_HOPS {
                let host = current.host_str().unwrap_or_default().to_ascii_lowercase();
                if !is_allowed_baidu_redirect_host(&host) {
                    break;
                }
                let cookie_stoken = if host == "tieba.baidu.com" {
                    synced_tieba_stoken.as_deref()
                } else {
                    None
                };
                let req = http
                    .get(current.as_str())
                    .header(COOKIE, token(b, cookie_stoken)?)
                    .header(reqwest::header::USER_AGENT, DESKTOP_CHROME_UA)
                    .header(
                        reqwest::header::ACCEPT,
                        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                    )
                    .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9")
                    .header("Referer", "https://tieba.baidu.com/");
                let res = match req.send().await {
                    Ok(r) => r,
                    Err(_) => break,
                };
                if host == "tieba.baidu.com"
                    && let Some(st) = extract_set_cookie_stoken(res.headers())
                {
                    Self::put_cached_stoken_in(cache, b, &st);
                    synced_tieba_stoken = Some(st);
                }
                if matches!(res.status().as_u16(), 401 | 403) {
                    // 纯 BDUSS 被百度 WAF 或 auth 接口拒收时立即止损，避免空耗多跳超时。
                    break;
                }
                if res.status().is_redirection() {
                    let Some(loc) = res
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                    else {
                        break;
                    };
                    if loc.contains("errno=2")
                        || loc.contains("/tb/error.html")
                        || loc.contains("Auth+Login+Params+Not+Corret")
                    {
                        // 实测：纯 BDUSS 调 v3/login/api/auth 会返回 errno=2，继续跳只会浪费数秒且无法签发贴吧 STOKEN。
                        break;
                    }
                    let Some(next) = resolve_allowed_baidu_redirect(&current, loc) else {
                        break;
                    };
                    current = next;
                    continue;
                }
                break;
            }
            if synced_tieba_stoken.is_some() {
                break;
            }
        }
        Ok(synced_tieba_stoken)
    }

    /// 自动完成 `tieba.baidu.com` 子域名 `STOKEN` 握手同步并写入缓存。
    ///
    /// 严格校验重定向域名白名单，且只从 `tieba.baidu.com` 响应的 `Set-Cookie` 提取 `STOKEN`，
    /// 绝不把 `passport.baidu.com` / `wappass.baidu.com` 的 `STOKEN` 误当贴吧域使用。
    pub(super) async fn sync_tieba_stoken(
        &self,
        bduss: &str,
        seed_location: Option<&str>,
    ) -> Result<Option<String>> {
        Self::sync_tieba_stoken_with_http(&self.http, &self.stoken_cache, bduss, seed_location)
            .await
    }

    pub(super) fn web(&self, req: RequestBuilder, b: &str, s: Option<&str>) -> Result<RequestBuilder> {
        let effective_s = self.effective_tieba_stoken(b, s);
        Ok(req
            .header(COOKIE, token(b, effective_s.as_deref())?)
            .header(reqwest::header::USER_AGENT, DESKTOP_CHROME_UA)
            .header(
                reqwest::header::ACCEPT,
                "text/html,application/xhtml+xml,application/xml;q=0.9,application/json;q=0.8,*/*;q=0.8",
            )
            .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9")
            .header("Referer", "https://tieba.baidu.com/"))
    }

    pub(super) fn app_cookie(&self, req: RequestBuilder, b: &str) -> Result<RequestBuilder> {
        Ok(req
            .header(COOKIE, token(b, None)?)
            .header("Referer", "https://tieba.baidu.com/"))
    }

    /// 请求 `tieba.baidu.com` 网页 HTML（专用于 `bawu2/platform/*` 等管理页）：
    /// - 自动携带桌面 Chrome UA、语言头与 `Referer`；
    /// - 缺少贴吧域 `STOKEN` 或遇到百度认证 302 时自动完成 `STOKEN` 握手并重试一次；
    /// - 安全跟随同域规范化跳转（最多 3 跳）；
    /// - 识别无权限降级跳转与登录过期跳转，返回精准自然中文错误（绝不裸抛 302）。
    pub(super) async fn send_web_html_with_stoken_sync(
        &self,
        path: &str,
        query: &Form,
        b: &str,
        s: Option<&str>,
    ) -> Result<String> {
        token(b, None)?;
        let mut initial_url =
            url::Url::parse(&format!("{WEB}{path}")).map_err(|_| TiebaError::Invalid("页面地址无效"))?;
        {
            let mut pairs = initial_url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
        }
        // 若既无已同步的贴吧域 STOKEN 又未提供 STOKEN，先静默同步一次避免白白吃一次 302。
        if self.get_cached_stoken(b).is_none() && s.map(str::trim).unwrap_or_default().is_empty() {
            let _ = self.sync_tieba_stoken(b, None).await;
        }

        let mut retried_after_sync = false;
        loop {
            let mut current_url = initial_url.clone();
            let mut same_origin_hops = 0usize;
            let mut need_retry_after_sync = false;

            let res = loop {
                self.wait_read().await;
                let effective_s = self.effective_tieba_stoken(b, s);
                let req = self
                    .http
                    .get(current_url.as_str())
                    .header(COOKIE, token(b, effective_s.as_deref())?)
                    .header(reqwest::header::USER_AGENT, DESKTOP_CHROME_UA)
                    .header(
                        reqwest::header::ACCEPT,
                        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                    )
                    .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9")
                    .header("Referer", "https://tieba.baidu.com/");
                let res = req.send().await.map_err(|e| {
                    TiebaError::Network(if e.is_timeout() {
                        "连接超时"
                    } else {
                        "请检查网络连接"
                    })
                })?;

                if let Some(st) = extract_set_cookie_stoken(res.headers()) {
                    self.put_cached_stoken(b, &st);
                }

                if res.status().is_redirection() {
                    let location = res
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    let Some(next_url) = resolve_allowed_baidu_redirect(&current_url, &location) else {
                        return Err(TiebaError::Permission(
                            "当前账号在本吧暂无查看此管理页面的权限（可能仅吧主可用）",
                        ));
                    };
                    match classify_web_redirect(&next_url) {
                        WebRedirectAction::AuthSync => {
                            // 若刚刚（60 秒内）已同步过新鲜贴吧域 STOKEN，仍对 /bawu2/platform/* 返回认证跳转，
                            // 说明当前账号确实无权访问该管理页面，直接快速返回无权限，绝不浪费 2 秒重复 6 跳握手。
                            if path.starts_with("/bawu2/platform/")
                                && self.is_cached_stoken_very_fresh(b)
                            {
                                return Err(TiebaError::Permission(
                                    "当前账号在本吧暂无查看此管理页面的权限（可能仅吧主可用）",
                                ));
                            }
                            if !retried_after_sync {
                                retried_after_sync = true;
                                // 先清除可能已过期或错域的缓存 STOKEN，再尝试向贴吧域重新握手同步。
                                self.invalidate_stoken(b);
                                if self
                                    .sync_tieba_stoken(b, Some(next_url.as_str()))
                                    .await?
                                    .is_some()
                                {
                                    need_retry_after_sync = true;
                                    break None;
                                }
                            }
                            return Err(TiebaError::Auth(
                                "网页管理登录状态已过期（缺少贴吧域 STOKEN），请在设置中重新登录账号",
                            ));
                        }
                        WebRedirectAction::PermissionDenied => {
                            return Err(TiebaError::Permission(
                                "当前账号在本吧暂无查看此管理页面的权限（可能仅吧主可用）",
                            ));
                        }
                        WebRedirectAction::SameOriginFollow => {
                            if same_origin_hops >= WEB_SAME_ORIGIN_MAX_HOPS {
                                return Err(TiebaError::Permission(
                                    "当前账号在本吧暂无查看此管理页面的权限（可能仅吧主可用）",
                                ));
                            }
                            same_origin_hops += 1;
                            current_url = next_url;
                            continue;
                        }
                        WebRedirectAction::Blocked => {
                            return Err(TiebaError::Permission(
                                "当前账号在本吧暂无查看此管理页面的权限（可能仅吧主可用）",
                            ));
                        }
                    }
                }

                if !res.status().is_success() {
                    return Err(TiebaError::remote(res.status().as_u16().into()));
                }
                break Some(res);
            };

            if need_retry_after_sync {
                continue;
            }
            let Some(res) = res else {
                return Err(TiebaError::Invalid("请求未返回有效响应，请重试"));
            };
            let content_type = res
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let raw = bytes_limited(res, MAX_HTML_BYTES).await?;
            return decode_web_text(&raw, content_type.as_deref());
        }
    }

    pub(super) async fn remember(&self, b: &str, tbs: &str) {
        let key = b.trim();
        let val = tbs.trim();
        if !key.is_empty() && !val.is_empty() {
            let hashed = token_cache_key(key);
            let mut cache = self.tokens.lock().await;
            cache.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(1800));
            cache.insert(hashed, (Instant::now(), val.into()));
        }
    }

    pub(super) async fn login_info(&self, b: &str) -> Result<Value> {
        self.login.until_ready().await;
        token(b, None)?;
        let v = json(
            self.http
                .post(format!("{APP}/c/s/login"))
                .form(&sign_app(form!["_client_version"=>VERSION,"bdusstoken"=>b])),
        )
        .await?;
        if num(&v["user"]["id"]) <= 0 {
            return Err(TiebaError::Invalid("账号未登录，请重新登录"));
        }
        self.remember(b, &string(&v["anti"]["tbs"])).await;
        self.spawn_stoken_warmup(b);
        Ok(v["user"].clone())
    }

    pub(super) async fn tbs(&self, b: &str, s: Option<&str>) -> Result<String> {
        let key = b.trim();
        let hashed = token_cache_key(key);
        self.spawn_stoken_warmup(key);
        for attempt in 0..2 {
            if let Some((_, t)) = self
                .tokens
                .lock()
                .await
                .get(&hashed)
                .filter(|(at, _)| at.elapsed() < Duration::from_secs(1800))
            {
                return Ok(t.clone());
            }
            if attempt == 0 {
                let _ = self.login_info(key).await;
            }
        }
        self.login.until_ready().await;
        let req = self.web(self.http.get(format!("{WEB}/dc/common/tbs")), b, s)?;
        let v: Value = serde_json::from_slice(&bytes(send(req).await?).await?)
            .map_err(|_| TiebaError::Protocol("登录状态"))?;
        let t = string(&v["tbs"]);
        if num(&v["is_login"]) != 1 || t.is_empty() {
            return Err(TiebaError::Invalid("登录状态已失效，请重新登录"));
        }
        self.remember(b, &t).await;
        Ok(t)
    }

    pub(super) async fn invalidate_tbs(&self, b: &str) {
        let key = token_cache_key(b);
        self.tokens.lock().await.remove(&key);
    }

    pub(super) async fn with_tbs_retry<T, F, Fut>(&self, b: &str, s: Option<&str>, op: F) -> Result<T>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        retry_with_fresh_tbs(
            || self.tbs(b, s),
            || self.invalidate_tbs(b),
            op,
        )
        .await
    }

    pub(super) async fn get_self_info_impl(&self, b: &str, s: Option<&str>) -> Result<SelfInfo> {
        let u = self.login_info(b).await?;
        let portrait = parse::clean(&string(&u["portrait"]));
        if portrait.is_empty() {
            return Err(TiebaError::Protocol("当前账号头像"));
        }
        self.wait_read_n(2).await;
        let (extra, info) = tokio::join!(self.pc("/c/s/initNickname", vec![], b), async {
            let req = self.web(self.http.get(format!("{WEB}/mo/q/newmoindex")), b, s)?;
            json(req.query(&[("need_user", 1)])).await
        });
        let extra = extra.unwrap_or_default();
        let data = &extra["user_info"];
        let info = info.unwrap_or_default();
        let user_name = string(&u["name"]);
        let mut is_svip = svip(&u) || svip(data) || svip(&info["data"]);
        let has_vip_info = has_non_empty_vip_info(&u)
            || has_non_empty_vip_info(data)
            || has_non_empty_vip_info(&info["data"]);
        if !is_svip
            && !has_vip_info
            && !user_name.is_empty()
            && let Ok(req) = self.web(self.http.get(format!("{WEB}/home/get/panel")), b, s)
        {
            self.wait_read().await;
            if let Ok(panel) = json(req.query(&[("un", user_name.as_str())])).await
                && (svip(&panel["data"]) || svip(&panel))
            {
                is_svip = true;
            }
        }
        let mut tieba_uid = num(&data["tieba_uid"]);
        if tieba_uid == 0 {
            tieba_uid = num(&u["tieba_uid"]);
        }
        let mut nick_name = string(&data["name_show"]);
        if nick_name.is_empty() {
            nick_name = string(&u["name_show"])
        }
        if tieba_uid == 0 {
            let card = self.profile(num(&u["id"]), "", b).await?;
            tieba_uid = card.tieba_uid;
            nick_name = card.nick_name;
        }
        Ok(SelfInfo {
            user_id: num(&u["id"]),
            tieba_uid,
            user_name,
            nick_name,
            avatar_url: parse::avatar(&portrait),
            portrait,
            is_svip,
            max_block_days: if is_svip { 90 } else { 10 },
        })
    }

    pub(super) async fn qr_login_start_impl(&self) -> Result<QrLoginSession> {
        self.login.until_ready().await;
        self.qr.start().await
    }

    pub(super) async fn qr_login_poll_impl(&self, sign: &str) -> Result<QrLoginPoll> {
        self.login.until_ready().await;
        self.qr.poll(sign).await
    }
}
