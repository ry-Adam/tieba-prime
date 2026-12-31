use super::*;

pub(super) const PM_DESKTOP_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

pub(super) const MOBILE_WAP_UA: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36";

pub(super) fn pm_http_client() -> Result<&'static reqwest::Client> {
    static CLIENT: std::sync::OnceLock<std::result::Result<reqwest::Client, &'static str>> =
        std::sync::OnceLock::new();
    let initialized = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .use_rustls_tls()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(16)
            .pool_idle_timeout(Duration::from_secs(90))
            .tcp_keepalive(Duration::from_secs(30))
            .tcp_nodelay(true)
            .connect_timeout(Duration::from_secs(4))
            .timeout(WEB_POST_TIMEOUT)
            .user_agent(PM_DESKTOP_UA)
            .build()
            .map_err(|_| "无法初始化私信安全连接")
    });
    initialized.as_ref().map_err(|msg| TiebaError::Network(msg))
}

pub(super) fn validate_pm_cookie_value(raw: &str, err_msg: &'static str) -> Result<()> {
    if raw.is_empty()
        || !raw
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b';' && byte != b'\0')
    {
        return Err(TiebaError::Invalid(err_msg));
    }
    Ok(())
}

pub(super) fn pm_cookie_header(bduss: &str, stoken: Option<&str>) -> Result<HeaderValue> {
    validate_pm_cookie_value(bduss, "登录凭据无效，请重新登录")?;
    let cookie = match stoken.filter(|s| !s.is_empty()) {
        Some(st) => {
            validate_pm_cookie_value(st, "会话凭据无效，请重新登录")?;
            format!("BDUSS={bduss}; STOKEN={st}")
        }
        None => format!("BDUSS={bduss}"),
    };
    let mut header =
        HeaderValue::from_str(&cookie).map_err(|_| TiebaError::Invalid("登录凭据无效，请重新登录"))?;
    header.set_sensitive(true);
    Ok(header)
}

pub(super) fn check_pm_http_status(status: reqwest::StatusCode, context: &'static str) -> Result<()> {
    if status.is_success() {
        return Ok(());
    }
    if status.is_redirection() {
        return Err(TiebaError::Network(context));
    }
    Err(TiebaError::remote(status.as_u16().into()))
}

pub(super) fn private_limited_response(chat_uid: i64) -> PrivateMessageHistoryResponse {
    PrivateMessageHistoryResponse {
        chat_uid,
        messages: vec![],
        has_more: false,
        next_cursor: 0,
        limited_notice: Some("该会话的近期消息仅在贴吧 App 端同步，旧版接口暂未返回".into()),
    }
}

pub(super) fn pm_text(v: &Value) -> String {
    v.as_str().map(str::trim).unwrap_or_default().to_string()
}

pub(super) fn parse_private_contacts(
    v: &Value,
    all_unread: u32,
    offset: u32,
) -> Result<PrivateMessageContactsResponse> {
    let errno = num(&v["errno"]);
    if errno != 0 {
        return Err(TiebaError::remote(errno));
    }
    let page_size = num(&v["data"]["pageSize"]).max(1) as usize;
    let raw_list = v["data"]["contacts"]
        .as_array()
        .or_else(|| v["data"].as_array());
    let mut contacts = Vec::new();
    let mut unread_sum = 0u32;
    if let Some(list) = raw_list {
        for item in list {
            let uid = num(&item["uid"]);
            if uid <= 0 {
                continue;
            }
            let user_name = pm_text(&item["uname"]);
            let nick = pm_text(&item["show_nickname"]);
            let nick_name = if !nick.is_empty() {
                nick
            } else if !user_name.is_empty() {
                user_name.clone()
            } else {
                format!("贴吧用户 {uid}")
            };
            let portrait = pm_text(&item["portrait"]);
            let avatar_url = parse::avatar(&portrait);
            let unread = num(&item["unread"]).max(0) as u32;
            unread_sum = unread_sum.saturating_add(unread);
            contacts.push(PrivateMessageContact {
                uid,
                user_name,
                nick_name,
                portrait,
                avatar_url,
                unread,
                last_msg_id: num(&item["lastMsgId"]),
                last_read_msg_id: num(&item["lastReadMsgId"]),
            });
        }
    }
    let count = contacts.len();
    let has_more = count >= page_size;
    let next_offset = offset.saturating_add(count as u32);
    Ok(PrivateMessageContactsResponse {
        contacts,
        has_more,
        next_offset,
        total_unread: all_unread.max(unread_sum),
    })
}

pub(super) async fn fetch_private_messages_web(
    cookie: &HeaderValue,
    self_uid: i64,
    chat_uid: i64,
    cursor: i64,
) -> Result<PrivateMessageHistoryResponse> {
    let client = pm_http_client()?;
    let effective_cursor = if cursor > 0 {
        cursor
    } else {
        // 网页端查询历史常依赖最新消息编号，若未传游标则先查联系人列表定位起点。
        lookup_contact_last_msg_id(client, cookie, chat_uid)
            .await
            .unwrap_or(0)
    };
    let mut query = vec![("chatUid", chat_uid.to_string())];
    if effective_cursor > 0 {
        query.push(("lastMsgId", effective_cursor.to_string()));
        if cursor <= 0 {
            query.push(("max_msg_id", effective_cursor.to_string()));
        }
    } else {
        query.push(("lastMsgId", "0".to_string()));
    }
    let res = client
        .post("https://tieba.baidu.com/im/pcmsg/query/getMsg")
        .query(&query)
        .header(reqwest::header::COOKIE, cookie.clone())
        .header(reqwest::header::REFERER, "https://tieba.baidu.com/im/pcmsg")
        .header("X-Requested-With", "XMLHttpRequest")
        .header(reqwest::header::USER_AGENT, PM_DESKTOP_UA)
        .form(&[("cuid", self_uid.to_string())])
        .send()
        .await
        .map_err(|_| TiebaError::Network("获取私信历史"))?;
    check_pm_http_status(res.status(), "私信历史接口")?;
    let text = res
        .text()
        .await
        .map_err(|_| TiebaError::Network("读取私信历史响应"))?;
    let trimmed = text.trim_start();
    if trimmed.is_empty() || trimmed.starts_with('<') {
        return Ok(private_limited_response(chat_uid));
    }
    let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
        return Ok(private_limited_response(chat_uid));
    };
    parse_private_messages(chat_uid, &v)
}

pub(super) async fn lookup_contact_last_msg_id(
    client: &reqwest::Client,
    cookie: &HeaderValue,
    chat_uid: i64,
) -> Option<i64> {
    let res = client
        .get("https://tieba.baidu.com/im/pcmsg/query/getContacts?offset=0")
        .header(reqwest::header::COOKIE, cookie.clone())
        .header(reqwest::header::REFERER, "https://tieba.baidu.com/im/pcmsg")
        .header("X-Requested-With", "XMLHttpRequest")
        .header(reqwest::header::USER_AGENT, PM_DESKTOP_UA)
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let v: Value = res.json().await.ok()?;
    extract_contact_last_msg_id(&v, chat_uid)
}

pub(super) fn extract_contact_last_msg_id(v: &Value, chat_uid: i64) -> Option<i64> {
    let list = v["data"]["contacts"]
        .as_array()
        .or_else(|| v["data"].as_array())?;
    list.iter()
        .find(|item| num(&item["uid"]) == chat_uid)
        .map(|item| num(&item["lastMsgId"]).max(0))
        .filter(|&id| id > 0)
}

pub(super) fn combine_private_histories(
    _chat_uid: i64,
    im_history: Option<PrivateMessageHistoryResponse>,
    web_res: Result<PrivateMessageHistoryResponse>,
) -> Result<PrivateMessageHistoryResponse> {
    match (im_history, web_res) {
        (Some(mut im), Ok(web)) => {
            if !web.messages.is_empty() {
                im.messages.extend(web.messages);
                im.messages.sort_by_key(|m| m.msg_id);
                im.messages.dedup_by_key(|m| m.msg_id);
                im.next_cursor = im.messages.first().map(|m| m.msg_id).unwrap_or(0);
                im.has_more = im.has_more || web.has_more;
                im.limited_notice = None;
            } else if im.messages.is_empty() && web.limited_notice.is_none() {
                im.limited_notice = None;
            }
            Ok(im)
        }
        (Some(im), Err(err)) => {
            if im.messages.is_empty() {
                Err(err)
            } else {
                Ok(im)
            }
        }
        (None, Ok(web)) => Ok(web),
        (None, Err(err)) => Err(err),
    }
}

pub(super) fn extract_private_message_list(v: &Value) -> Option<&Vec<Value>> {
    v["data"]
        .as_array()
        .or_else(|| v["data"]["record"].as_array())
        .or_else(|| v["data"]["msgList"].as_array())
        .or_else(|| v["data"]["msg_list"].as_array())
        .or_else(|| v["data"]["list"].as_array())
        .or_else(|| v["record"].as_array())
        .or_else(|| v["msgList"].as_array())
}

pub(super) fn parse_private_messages(chat_uid: i64, v: &Value) -> Result<PrivateMessageHistoryResponse> {
    let errno = num(&v["errno"]);
    if errno != 0 {
        return Ok(private_limited_response(chat_uid));
    }
    let Some(list) = extract_private_message_list(v) else {
        return Ok(PrivateMessageHistoryResponse {
            chat_uid,
            messages: vec![],
            has_more: false,
            next_cursor: 0,
            limited_notice: None,
        });
    };
    let mut messages = Vec::with_capacity(list.len());
    for item in list {
        let msg_id = {
            let id = num(&item["msgId"]);
            if id > 0 { id } else { num(&item["msg_id"]) }
        };
        if msg_id <= 0 {
            continue;
        }
        let from_uid = {
            let uid = num(&item["fromUid"]);
            if uid > 0 { uid } else { num(&item["from_uid"]) }
        };
        let is_self = match &item["isCurrentUser"] {
            Value::Bool(b) => *b,
            Value::Null => match &item["is_self"] {
                Value::Bool(b) => *b,
                other => num(other) != 0,
            },
            v => num(v) != 0,
        };
        let msg_type = {
            let t = num(&item["msgType"]);
            if t != 0 { t } else { num(&item["msg_type"]) }
        } as i32;
        let parsed = crate::im::parse_private_message_content(&item["content"], msg_type);
        let raw_ts = {
            let ts = num(&item["createTime"]);
            if ts > 0 {
                ts
            } else {
                num(&item["create_time"])
            }
        };
        let created_at = if raw_ts > 10_000_000_000 {
            raw_ts / 1000
        } else {
            raw_ts
        };
        messages.push(PrivateMessageItem {
            msg_id,
            from_uid,
            is_self,
            msg_type,
            kind: parsed.kind,
            content: parsed.content,
            image_url: parsed.image_url,
            media: parsed.media,
            created_at,
        });
    }
    messages.sort_by_key(|m| m.msg_id);
    messages.dedup_by_key(|m| m.msg_id);
    let next_cursor = messages.first().map(|m| m.msg_id).unwrap_or(0);
    let has_more = messages.len() >= 10;
    Ok(PrivateMessageHistoryResponse {
        chat_uid,
        messages,
        has_more,
        next_cursor,
        limited_notice: None,
    })
}


impl RealTiebaClient {
    pub(super) async fn get_message_unread_impl(&self, b: &str, _: bool) -> Result<MessageUnreadSummary> {
        parse::message_unread(&self.read_app("/c/s/msg", form!["bookmark"=>1], b).await?)
    }

    pub(super) async fn get_reply_me_impl(&self, b: &str, p: u32, _: bool) -> Result<TiebaMessagePage> {
        let v = self
            .read_app("/c/u/feed/replyme", form!["pn"=>page(p)?], b)
            .await?;
        parse::message_page(&v, "reply", p)
    }

    pub(super) async fn get_at_me_impl(&self, b: &str, p: u32, _: bool) -> Result<TiebaMessagePage> {
        let v = self
            .read_app("/c/u/feed/atme", form!["pn"=>page(p)?], b)
            .await?;
        parse::message_page(&v, "at", p)
    }

    pub(super) async fn get_private_contacts_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        offset: u32,
    ) -> Result<PrivateMessageContactsResponse> {
        let cookie = pm_cookie_header(bduss, stoken)?;
        let client = pm_http_client()?;
        let url = format!("https://tieba.baidu.com/im/pcmsg/query/getContacts?offset={offset}");
        let res = client
            .get(&url)
            .header(reqwest::header::COOKIE, cookie.clone())
            .header(reqwest::header::REFERER, "https://tieba.baidu.com/im/pcmsg")
            .header("X-Requested-With", "XMLHttpRequest")
            .header(reqwest::header::USER_AGENT, PM_DESKTOP_UA)
            .send()
            .await
            .map_err(|_| TiebaError::Network("获取私信联系人"))?;
        check_pm_http_status(res.status(), "私信联系人接口")?;
        let text = res
            .text()
            .await
            .map_err(|_| TiebaError::Network("读取私信联系人响应"))?;
        let v: Value =
            serde_json::from_str(&text).map_err(|_| TiebaError::Protocol("私信联系人列表"))?;
        let total_unread = match client
            .get("https://tieba.baidu.com/im/pcmsg/query/getAllUnread")
            .header(reqwest::header::COOKIE, cookie)
            .header(reqwest::header::REFERER, "https://tieba.baidu.com/im/pcmsg")
            .header("X-Requested-With", "XMLHttpRequest")
            .header(reqwest::header::USER_AGENT, PM_DESKTOP_UA)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .map(|j| num(&j["unread"]).max(0) as u32)
                .unwrap_or(0),
            _ => 0,
        };
        parse_private_contacts(&v, total_unread, offset)
    }

    pub(super) async fn get_private_messages_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        self_uid: i64,
        chat_uid: i64,
        cursor: i64,
    ) -> Result<PrivateMessageHistoryResponse> {
        let cookie = pm_cookie_header(bduss, stoken)?;
        // 主通道：贴吧 App 原生私信长连接（即使 cursor == 0 也能直接拉取最近消息）。
        let im_res = crate::im::fetch_private_messages(bduss, stoken, self_uid, chat_uid, cursor)
            .await;

        let im_history = match &im_res {
            Ok(h) => Some(h.clone()),
            Err(err) => {
                tracing::debug!(chat_uid, reason = %err, "native IM fetch unavailable, falling back to web");
                None
            }
        };

        // 兼容回退通道：网页端接口（移除旧版 cursor <= 0 直接放弃短路的逻辑）。
        // - 当主通道失败或为空时用于兜底；
        // - 当主通道已拉到对方消息时，仅做一次轻量补充以合并自己发出的历史记录。
        let mut web_res = fetch_private_messages_web(&cookie, self_uid, chat_uid, cursor).await;
        if im_history
            .as_ref()
            .is_some_and(|h| h.messages.is_empty())
            && web_res.is_err()
        {
            tracing::debug!(chat_uid, "IM 返回空私信且网页通道失败，250ms 后重试一次网页通道");
            tokio::time::sleep(Duration::from_millis(250)).await;
            web_res = fetch_private_messages_web(&cookie, self_uid, chat_uid, cursor).await;
        }

        combine_private_histories(chat_uid, im_history, web_res)
    }

    pub(super) async fn mark_private_read_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        self_uid: i64,
        chat_uid: i64,
    ) -> Result<()> {
        if chat_uid <= 0 {
            return Err(TiebaError::Invalid("收件人编号无效"));
        }
        // 真号测试安全围栏：严禁对白名单外用户执行已读回执写入。
        self.guard.check_target_only(&chat_uid.to_string())?;
        let cookie = pm_cookie_header(bduss, stoken)?;
        let client = pm_http_client()?;
        let url = format!(
            "https://tieba.baidu.com/im/pcmsg/submit/clearRead?chatUid={chat_uid}&isAll=false"
        );
        let res = client
            .post(&url)
            .header(reqwest::header::COOKIE, cookie)
            .header(reqwest::header::REFERER, "https://tieba.baidu.com/im/pcmsg")
            .header("X-Requested-With", "XMLHttpRequest")
            .header(reqwest::header::USER_AGENT, PM_DESKTOP_UA)
            .form(&[("cuid", self_uid.to_string())])
            .send()
            .await
            .map_err(|_| TiebaError::Network("标记私信已读"))?;
        check_pm_http_status(res.status(), "标记私信已读")?;
        Ok(())
    }

    pub(super) async fn send_private_message_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        chat_uid: i64,
        content: &str,
    ) -> Result<SendPrivateMessageResponse> {
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return Err(TiebaError::Invalid("私信内容不能为空"));
        }
        if trimmed.chars().count() > MAX_PRIVATE_MESSAGE_CHARS {
            return Err(TiebaError::Invalid("私信内容不能超过 1000 字"));
        }
        if chat_uid <= 0 {
            return Err(TiebaError::Invalid("收件人编号无效"));
        }
        // 真号测试安全围栏：严禁向白名单外用户发送私信。
        self.guard.check_target_only(&chat_uid.to_string())?;
        let effective_stoken = self.effective_tieba_stoken(bduss, stoken);
        let _ = pm_cookie_header(bduss, effective_stoken.as_deref())?;
        self.interactions.until_ready().await;

        // 主通道：贴吧 App 原生私信长连接（处于传输冷却期内直接跳过，避免反复等超时）。
        if !self.is_im_transport_in_cooldown(bduss) {
            match crate::im::send_private_message(
                bduss,
                effective_stoken.as_deref(),
                chat_uid,
                trimmed,
            )
            .await
            {
                Ok(sent) => return Ok(sent),
                Err(crate::im::ImError::Rejected { message, .. }) => {
                    return Ok(parse::private_send_degraded(chat_uid, &message));
                }
                Err(crate::im::ImError::Transport(reason)) => {
                    self.mark_im_transport_cooldown(bduss);
                    tracing::debug!(
                        chat_uid,
                        reason = %reason,
                        "native IM send unavailable, entering cooldown and falling back to web"
                    );
                }
            }
        }

        // 回退通道：旧版网页端发送接口（复用已同步的贴吧域 STOKEN，遇 302 自动续签一次）。
        let client = pm_http_client()?;
        let tbs = self.tbs(bduss, stoken).await?;
        let send_web_pm = |st: Option<String>, tbs_val: String| async move {
            let cookie = pm_cookie_header(bduss, st.as_deref())?;
            client
                .post("https://tieba.baidu.com/im/pcmsg/query/sendpmmsg")
                .timeout(WEB_POST_TIMEOUT)
                .header(reqwest::header::COOKIE, cookie)
                .header(reqwest::header::REFERER, "https://tieba.baidu.com/")
                .header(reqwest::header::ORIGIN, "https://tieba.baidu.com")
                .header("X-Requested-With", "XMLHttpRequest")
                .header(reqwest::header::USER_AGENT, PM_DESKTOP_UA)
                .form(&[
                    ("tbs", tbs_val),
                    ("to_uid", chat_uid.to_string()),
                    ("content", trimmed.to_string()),
                ])
                .send()
                .await
                .map_err(|_| TiebaError::Network("发送私信"))
        };
        let mut res = send_web_pm(self.effective_tieba_stoken(bduss, stoken), tbs.clone()).await?;
        if res.status().is_redirection() && self.sync_tieba_stoken(bduss, None).await?.is_some() {
            res = send_web_pm(self.effective_tieba_stoken(bduss, stoken), tbs).await?;
        }
        check_pm_http_status(res.status(), "私信发送接口")?;
        let text = res
            .text()
            .await
            .map_err(|_| TiebaError::Network("读取私信发送响应"))?;
        let body = text.trim_start();
        if body.is_empty() || body.starts_with('<') {
            return Ok(parse::private_send_degraded(
                chat_uid,
                "贴吧私信发送需要网页实时会话确认，请点击下方按钮在独立账号空间打开贴吧私信页发送",
            ));
        }
        let Ok(v) = serde_json::from_str::<Value>(body) else {
            return Ok(parse::private_send_degraded(
                chat_uid,
                "贴吧私信发送需要网页实时会话确认，请点击下方按钮在独立账号空间打开贴吧私信页发送",
            ));
        };
        Ok(parse::send_private_message_response(chat_uid, &v))
    }

    pub(super) async fn get_agree_messages_impl(&self, bduss: &str, page_num: u32) -> Result<TiebaAgreePage> {
        let v = self
            .read_app_v(
                "/c/u/feed/agreeme",
                form!["pn" => page(page_num)?, "rn" => "20", "st_type" => "agree"],
                bduss,
                ROUND9_CLIENT_VERSION,
            )
            .await?;
        parse::agree_messages(&v, page_num)
    }

    pub(super) async fn get_official_bookmarks_impl(
        &self,
        bduss: &str,
        offset: u32,
        rn: u32,
    ) -> Result<OfficialBookmarkPage> {
        let rn_clamped = if rn == 0 { 20 } else { rn.clamp(1, 50) };
        let v = self
            .read_app_v(
                "/c/f/post/threadstore",
                form!["offset"=>offset, "rn"=>rn_clamped],
                bduss,
                ROUND9_CLIENT_VERSION,
            )
            .await?;
        parse::official_bookmarks(&v, offset, rn_clamped)
    }

    pub(super) async fn get_user_follows_impl(
        &self,
        user_id: i64,
        page_num: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        if user_id <= 0 {
            return Err(TiebaError::Invalid("用户编号无效"));
        }
        let pn = page(page_num)?;
        let v = self
            .read_app_optional_v(
                "/c/u/follow/page",
                form!["uid" => user_id, "pn" => pn.clone(), "rn" => "20"],
                bduss,
                ROUND9_CLIENT_VERSION,
            )
            .await?;
        let primary = parse::user_follow_list(&v)?;
        if primary.items.is_empty()
            && let Some(b) = bduss.map(str::trim).filter(|s| !s.is_empty())
            && let Ok(v2) = self
                .read_app_optional_v(
                    "/c/u/follow/followList",
                    form!["uid" => user_id, "pn" => pn, "rn" => "20"],
                    Some(b),
                    ROUND9_CLIENT_VERSION,
                )
                .await
            && let Ok(fallback) = parse::user_follow_list(&v2)
            && !fallback.items.is_empty()
        {
            return Ok(fallback);
        }
        Ok(primary)
    }

    pub(super) async fn get_user_fans_impl(
        &self,
        user_id: i64,
        page_num: u32,
        bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        if user_id <= 0 {
            return Err(TiebaError::Invalid("用户编号无效"));
        }
        let pn = page(page_num)?;
        let v = self
            .read_app_optional_v(
                "/c/u/fans/page",
                form!["uid" => user_id, "pn" => pn, "rn" => "20"],
                bduss,
                ROUND9_CLIENT_VERSION,
            )
            .await?;
        parse::user_fans_list(&v)
    }

    pub(super) async fn follow_user_impl(
        &self,
        bduss: &str,
        target_portrait: &str,
        follow: bool,
    ) -> Result<()> {
        let portrait = parse::clean(target_portrait);
        if portrait.is_empty() {
            return Err(TiebaError::Invalid("目标用户头像标识无效"));
        }
        self.guard.check_target_only(&portrait)?;
        self.interactions.until_ready().await;
        let endpoint = if follow {
            format!("{APP}/c/c/user/follow")
        } else {
            format!("{APP}/c/c/user/unfollow")
        };
        self.with_tbs_retry(bduss, None, |tbs| {
            let endpoint = endpoint.clone();
            let portrait = portrait.to_string();
            async move {
                let form = app_form_with_version(
                    form![
                        "tbs" => tbs,
                        "portrait" => portrait,
                        "in_live" => "0",
                        "from_type" => "1"
                    ],
                    bduss,
                    ROUND9_CLIENT_VERSION,
                )?;
                let raw = bytes(send(self.http.post(endpoint).form(&form)).await?).await?;
                let v: Value = serde_json::from_slice(&raw)
                    .map_err(|_| TiebaError::Protocol("关注操作响应"))?;
                let code = extract_write_error_code(&v)
                    .ok_or(TiebaError::Protocol("关注操作响应状态码"))?;
                if code != 0 {
                    let err_msg = extract_write_error_msg(&v);
                    let fallback = if follow {
                        "关注用户失败，请稍后重试"
                    } else {
                        "取消关注失败，请稍后重试"
                    };
                    let msg = match code {
                        1 | 110001 | 220034 => "登录状态已失效，请重新登录",
                        _ => write_error_message_from_msg(&err_msg, fallback),
                    };
                    return Err(TiebaError::remote_msg(code, msg));
                }
                Ok(())
            }
        })
        .await?;
        Ok(())
    }

    pub(super) async fn get_official_notices_impl(
        &self,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<OfficialNoticesPage> {
        if bduss.trim().is_empty() {
            return Ok(OfficialNoticesPage::default());
        }
        match tokio::time::timeout(
            Duration::from_secs(10),
            crate::im::fetch_official_notices(bduss, stoken),
        )
        .await
        {
            Ok(Ok(items)) => Ok(crate::im::build_official_notices_page(items)),
            Ok(Err(err)) => {
                tracing::warn!("官方通知拉取失败，降级返回空列表: {err}");
                Ok(OfficialNoticesPage::default())
            }
            Err(_) => {
                tracing::warn!("官方通知拉取超时，降级返回空列表");
                Ok(OfficialNoticesPage::default())
            }
        }
    }
}
