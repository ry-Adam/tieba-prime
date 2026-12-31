use super::*;

/// 解析未读汇总。上游没有私信字段时保持 `None`，绝不当作 0。
pub fn message_unread(v: &Value) -> Result<MessageUnreadSummary> {
    let m = v
        .get("message")
        .filter(|m| m.is_object())
        .ok_or(TiebaError::Protocol("未读消息"))?;
    let private_msg = ["pletter", "chat"]
        .iter()
        .find_map(|key| m.get(*key))
        .filter(|raw| !string(raw).is_empty())
        .map(count);
    Ok(MessageUnreadSummary::from_counts(
        count(&m["replyme"]),
        count(&m["atme"]),
        count(&m["agree"]),
        count(&m["fans"]),
        private_msg,
    )
    .with_bookmark(count(&m["bookmark"])))
}

/// 解析 `/c/u/feed/agreeme` 官方点赞提醒列表。
pub fn agree_messages(v: &Value, page: u32) -> Result<TiebaAgreePage> {
    fn text_from_value(val: &Value) -> String {
        match val {
            Value::String(s) => s.trim().to_string(),
            Value::Array(arr) => {
                let mut out = String::new();
                for item in arr {
                    let s = string(&item["text"]);
                    if !s.is_empty() {
                        out.push_str(&s);
                    }
                }
                out.trim().to_string()
            }
            _ => String::new(),
        }
    }

    let list_val = v
        .get("agree_list")
        .filter(|x| x.is_array())
        .or_else(|| v["data"].get("agree_list").filter(|x| x.is_array()))
        .or_else(|| v.get("agree_info").filter(|x| x.is_array()))
        .or_else(|| v["data"].get("agree_info").filter(|x| x.is_array()));
    let list: &[Value] = match list_val {
        Some(Value::Array(list)) => list.as_slice(),
        _ if v.is_object() => &[],
        _ => return Err(TiebaError::Protocol("点赞提醒列表")),
    };
    let mut items = Vec::with_capacity(list.len());
    for (idx, m) in list.iter().enumerate() {
        let agreeer = if m["agreeer"].is_object() {
            &m["agreeer"]
        } else if m["user_info"].is_object() {
            &m["user_info"]
        } else if m["user"].is_object() {
            &m["user"]
        } else {
            &Value::Null
        };
        let thread_info = &m["thread_info"];
        let post_info = &m["post_info"];
        let tid = [
            num(&m["thread_id"]),
            num(&m["tid"]),
            num(&thread_info["id"]),
            num(&thread_info["tid"]),
            num(&post_info["thread_id"]),
            num(&post_info["tid"]),
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
        .max(0);
        let raw_pid = [
            num(&m["post_id"]),
            num(&m["pid"]),
            num(&post_info["id"]),
            num(&post_info["post_id"]),
            num(&post_info["pid"]),
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
        .max(0);
        let pid = (raw_pid > 0).then_some(raw_pid);
        let fid = [
            num(&thread_info["fid"]),
            num(&thread_info["forum_id"]),
            num(&post_info["forum_id"]),
            num(&post_info["fid"]),
            num(&m["forum_id"]),
            num(&m["fid"]),
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
        .max(0);
        let fname = [
            string(&thread_info["fname"]),
            string(&thread_info["forum_name"]),
            string(&post_info["fname"]),
            string(&post_info["forum_name"]),
            string(&m["fname"]),
            string(&m["forum_name"]),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        let title = [
            string(&thread_info["title"]),
            string(&post_info["title"]),
            text_from_value(&post_info["content"]),
            string(&m["title"]),
            text_from_value(&m["content"]),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        let agree_type = {
            let t = num(&m["type"]);
            if t != 0 {
                t as i32
            } else {
                num(&m["agree_type"]) as i32
            }
        };
        let agreeer_uid = [
            num(&agreeer["id"]),
            num(&agreeer["user_id"]),
            num(&m["user_id"]),
            num(&m["agreeer_id"]),
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
        .max(0);
        let agreeer_name = [
            string(&agreeer["name_show"]),
            string(&agreeer["nick_name"]),
            string(&agreeer["name"]),
            string(&agreeer["user_name"]),
            string(&m["user_name"]),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        let agreeer_portrait = {
            let p = clean(&string(&agreeer["portrait"]));
            if !p.is_empty() {
                p
            } else {
                clean(&string(&m["portrait"]))
            }
        };
        let created_at = [
            num(&m["time"]),
            num(&m["create_time"]),
            num(&m["op_time"]),
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
        .max(0);
        if tid == 0 && title.is_empty() && agreeer_uid == 0 {
            continue;
        }
        let id = if agreeer_uid > 0 && created_at > 0 {
            format!("agree:{tid}:{raw_pid}:{agreeer_uid}:{created_at}")
        } else {
            format!("agree:{tid}:{raw_pid}:{agreeer_uid}:{created_at}:{page}:{idx}")
        };
        items.push(TiebaAgreeItem {
            id,
            fid,
            fname,
            tid,
            pid,
            title,
            agree_type,
            agreeer_uid,
            agreeer_name,
            agreeer_avatar: avatar(&agreeer_portrait),
            agreeer_portrait,
            created_at,
            preserved_deleted: false,
            preserved_thread_deleted: false,
            preserved_at: None,
        });
    }
    let has_more = num(&v["has_more"]) != 0
        || num(&v["page"]["has_more"]) != 0
        || num(&v["data"]["has_more"]) != 0
        || num(&v["data"]["page"]["has_more"]) != 0;
    Ok(TiebaAgreePage {
        items,
        page,
        has_more,
    })
}

/// 从 JSON `/c/u/user/profile` 响应补充 `UserCard` 的个性签名、实时统计、获赞/关注/性别与超级会员标识。
pub fn enrich_user_card_from_profile_json(card: &mut UserCard, v: &Value) {
    let u = if v.get("user").is_some_and(Value::is_object) {
        &v["user"]
    } else {
        v
    };
    if !u.is_object() {
        return;
    }
    let intro = [string(&u["intro"]), string(&u["signature"])]
        .into_iter()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty());
    if let Some(intro) = intro {
        card.intro = intro;
    }
    if u.get("concern_num").is_some() {
        card.follow_num = num(&u["concern_num"]).max(0);
    }
    if u.get("fans_num").is_some() {
        card.fan_num = num(&u["fans_num"]).max(0);
    }
    let my_like = u
        .get("my_like_num")
        .or_else(|| u.get("like_forum_num"))
        .map(num)
        .filter(|&n| n >= 0);
    if let Some(n) = my_like {
        card.like_forum_num = n;
    }
    if u.get("post_num").is_some() {
        card.post_num = num(&u["post_num"]).max(0);
    }
    let agree_val = u
        .get("total_agree_num")
        .or_else(|| u.get("agree_num"))
        .or_else(|| u.get("like_num"))
        .or_else(|| v["user_agree_info"].get("total_agree_num"));
    if let Some(val) = agree_val {
        card.total_agree_num = num(val).max(0);
    }
    // `is_fans` 表示「对方是我的粉丝」，与我是否关注对方无关，不参与判断。
    if let Some(followed) = u.get("has_concerned").or_else(|| u.get("is_like")) {
        card.is_followed = num(followed) != 0;
    }
    if let Some(sex_val) = u.get("sex") {
        card.sex = match num(sex_val) {
            1 => 1,
            2 => 2,
            _ => match string(sex_val).to_ascii_lowercase().as_str() {
                "male" | "m" | "男" => 1,
                "female" | "f" | "女" => 2,
                _ => 0,
            },
        };
    }
    let vip_status = num(&u["vipInfo"]["v_status"]);
    let vip_type = num(&u["vipInfo"]["v_type"]);
    let is_vip = num(&u["is_vip"]);
    let is_svip = num(&u["vipInfo"]["is_svip"]);
    if is_svip == 1 || matches!(vip_type, 2 | 3) || (vip_status >= 3 && is_vip != 0) {
        card.is_svip = true;
    }
    card.user_name = clean_user_name(&card.user_name);
    if card.user_name.is_empty() {
        let json_name = clean_user_name(&string(&u["name"]));
        if !json_name.is_empty() {
            card.user_name = json_name;
        }
    }
}

pub(super) fn parse_user_relation_items(list: &[Value]) -> Vec<UserSearchItem> {
    let mut items = Vec::with_capacity(list.len());
    for u in list {
        let portrait = clean(&string(&u["portrait"]));
        let user_id = num(&u["id"]).max(num(&u["user_id"])).max(0);
        if portrait.is_empty() && user_id <= 0 {
            continue;
        }
        let user_name = clean_user_name(&string(&u["name"]));
        let nick_name = [
            string(&u["name_show"]),
            string(&u["nick_name"]),
            user_name.clone(),
        ]
        .into_iter()
        .find(|s| !s.is_empty() && s.trim() != "-" && !is_visually_blank_name(s))
        .unwrap_or_else(|| display_name_fallback("", &user_name, &portrait, user_id));
        let tieba_uid = num(&u["tieba_uid"]).max(0);
        let intro = string(&u["intro"]);
        let fans_num = [
            "fans_num",
            "fans_count",
            "fan_num",
            "fans_total",
            "follower_num",
            "follower_count",
        ]
        .iter()
        .map(|k| num(&u[*k]))
        .find(|n| *n > 0)
        .unwrap_or(0);
        items.push(UserSearchItem {
            user_id,
            user_name,
            nick_name,
            portrait: portrait.clone(),
            tieba_uid,
            avatar_url: avatar(&portrait),
            intro,
            fans_num,
            tb_age: string(&u["tb_age"]),
            ip_location: [string(&u["ip_address"]), string(&u["ip_location"])]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_default(),
            match_kind: "exact".to_string(),
            match_source: None,
            aliases: Vec::new(),
            is_followed: num(&u["has_concerned"]) != 0
                || num(&u["is_like"]) != 0
                || num(&u["is_followed"]) != 0
                || num(&u["is_follow"]) != 0,
        });
    }
    items
}

/// 解析 `/c/u/follow/page` 或 `/c/u/follow/followList` 关注列表。
pub fn user_follow_list(v: &Value) -> Result<Page<UserSearchItem>> {
    let list_val = v
        .get("follow_list")
        .filter(|x| x.is_array())
        .or_else(|| v["data"].get("follow_list").filter(|x| x.is_array()))
        .or_else(|| v.get("user_list").filter(|x| x.is_array()))
        .or_else(|| v["data"].get("user_list").filter(|x| x.is_array()));
    let list: &[Value] = match list_val {
        Some(Value::Array(arr)) => arr.as_slice(),
        _ if v.is_object() => &[],
        _ => return Err(TiebaError::Protocol("关注列表响应")),
    };
    let items = parse_user_relation_items(list);
    let has_more = num(&v["has_more"]) != 0
        || num(&v["page"]["has_more"]) != 0
        || num(&v["data"]["has_more"]) != 0
        || num(&v["data"]["page"]["has_more"]) != 0;
    Ok(Page { items, has_more })
}

/// 解析 `/c/u/fans/page` 粉丝列表。
pub fn user_fans_list(v: &Value) -> Result<Page<UserSearchItem>> {
    let list_val = v
        .get("user_list")
        .filter(|x| x.is_array())
        .or_else(|| v.get("fans_list").filter(|x| x.is_array()))
        .or_else(|| v["data"].get("user_list").filter(|x| x.is_array()))
        .or_else(|| v["data"].get("fans_list").filter(|x| x.is_array()));
    let list: &[Value] = match list_val {
        Some(Value::Array(arr)) => arr.as_slice(),
        _ if v.is_object() => &[],
        _ => return Err(TiebaError::Protocol("粉丝列表响应")),
    };
    let items = parse_user_relation_items(list);
    let has_more = num(&v["has_more"]) != 0
        || num(&v["page"]["has_more"]) != 0
        || num(&v["data"]["has_more"]) != 0
        || num(&v["data"]["page"]["has_more"]) != 0;
    Ok(Page { items, has_more })
}

/// 解析 `/c/f/post/threadstore` 官方收藏帖子列表。
pub fn official_bookmarks(v: &Value, offset: u32, rn: u32) -> Result<OfficialBookmarkPage> {
    let list = match v.get("store_thread") {
        Some(Value::Array(list)) => list.as_slice(),
        Some(Value::Null) | Some(Value::String(_)) => &[],
        None if v.is_object() => &[],
        _ => return Err(TiebaError::Protocol("官方收藏列表")),
    };
    let mut items = Vec::with_capacity(list.len());
    for m in list {
        let tid = num(&m["thread_id"]).max(num(&m["tid"])).max(0);
        if tid == 0 {
            continue;
        }
        let fid = num(&m["forum_id"]).max(num(&m["fid"])).max(0);
        let fname = {
            let s = string(&m["forum_name"]);
            if !s.is_empty() {
                s
            } else {
                string(&m["fname"])
            }
        };
        let title = string(&m["title"]);
        let author = &m["author"];
        let (author_name, author_portrait) = if author.is_object() {
            let n = {
                let s = string(&author["name_show"]);
                if !s.is_empty() {
                    s
                } else {
                    string(&author["name"])
                }
            };
            (n, clean(&string(&author["portrait"])))
        } else {
            let n = {
                let s = string(author);
                if !s.is_empty() {
                    s
                } else {
                    string(&m["author_name"])
                }
            };
            (n, clean(&string(&m["author_portrait"])))
        };
        let raw_last_pid = num(&m["last_pid"]).max(num(&m["max_pid"]));
        let last_pid = (raw_last_pid > 0).then_some(raw_last_pid);
        let mark_status = num(&m["mark_status"]);
        let is_updated = num(&m["is_updated"]) != 0
            || num(&m["has_new"]) != 0
            || mark_status == 1;
        let is_deleted = num(&m["is_deleted"]) != 0;
        let update_time = num(&m["last_time"]).max(num(&m["update_time"])).max(0);
        items.push(OfficialBookmarkItem {
            tid,
            fid,
            fname,
            title,
            author_name,
            author_portrait,
            last_pid,
            is_updated,
            is_deleted,
            update_time,
        });
    }
    let min_page_size = rn.max(1) as usize;
    let has_more = if v.get("has_more").is_some() {
        num(&v["has_more"]) != 0
    } else if v["page"].is_object() && v["page"].get("has_more").is_some() {
        num(&v["page"]["has_more"]) != 0
    } else {
        items.len() >= min_page_size
    };
    Ok(OfficialBookmarkPage {
        items,
        offset,
        has_more,
    })
}

/// 构造私信发送降级响应（绝不假成功）。
pub fn private_send_degraded(chat_uid: i64, reason: impl Into<String>) -> SendPrivateMessageResponse {
    SendPrivateMessageResponse {
        sent: false,
        msg_id: None,
        created_at: None,
        degraded: true,
        reason: Some(reason.into()),
        fallback_url: Some(format!(
            "https://tieba.baidu.com/im/pcmsg/index?chatUid={chat_uid}"
        )),
    }
}

/// 解析 `/im/pcmsg/query/sendpmmsg` 响应；任何非 0 错误码、风控拦截或需网页会话时诚实降级。
pub fn send_private_message_response(chat_uid: i64, v: &Value) -> SendPrivateMessageResponse {
    let raw_code = v
        .get("errno")
        .or_else(|| v.get("error_code"))
        .or_else(|| v.get("no"))
        .map(string);
    let code = raw_code.as_deref().and_then(|s| s.parse::<i64>().ok());
    if code == Some(0) {
        let data = v.get("data").unwrap_or(&Value::Null);
        let msg_id = [
            num(&data["msgId"]),
            num(&data["msg_id"]),
            num(&v["msgId"]),
            num(&v["msg_id"]),
        ]
        .into_iter()
        .find(|&id| id > 0);
        let raw_ts = [
            num(&data["createTime"]),
            num(&data["create_time"]),
            num(&v["createTime"]),
            num(&v["create_time"]),
        ]
        .into_iter()
        .find(|&t| t > 0);
        let created_at = raw_ts.map(|ts| if ts > 10_000_000_000 { ts / 1000 } else { ts });
        return SendPrivateMessageResponse {
            sent: true,
            msg_id,
            created_at,
            degraded: false,
            reason: None,
            fallback_url: None,
        };
    }

    let reason = match code {
        Some(110004) => {
            "贴吧私信发送需要网页实时会话确认，请点击下方按钮在独立账号空间打开贴吧私信页发送"
        }
        Some(1 | 401 | 110001 | 110002) => {
            "登录状态已失效或需要重新验证，请重新登录或在独立账号空间打开贴吧私信页发送"
        }
        Some(40 | 429 | 220001 | 340006 | 2150040) => {
            "贴吧提示需要完成安全验证，请点击下方按钮在独立账号空间打开贴吧私信页发送"
        }
        _ => "贴吧私信发送需要网页实时会话确认，请点击下方按钮在独立账号空间打开贴吧私信页发送",
    };
    private_send_degraded(chat_uid, reason)
}

/// 解析「回复我的」（`reply_list`）与「@我的」（`at_list`）。
pub fn message_page(v: &Value, kind: &str, page: u32) -> Result<TiebaMessagePage> {
    let key = if kind == "at" { "at_list" } else { "reply_list" };
    let list = match v.get(key) {
        Some(Value::Array(list)) => list.as_slice(),
        // 没有消息时上游可能返回空串、null 或缺省
        Some(Value::Null) | Some(Value::String(_)) => &[],
        None if v.is_object() => &[],
        _ => return Err(TiebaError::Protocol("消息列表")),
    };
    let items = list
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| {
            let thread_id = num(&m["thread_id"]).max(0);
            let post_id = num(&m["post_id"]).max(0);
            let content = string(&m["content"]);
            if thread_id == 0 && content.is_empty() {
                return None;
            }
            let who = &m["replyer"];
            let mut author_name = string(&who["name_show"]);
            if author_name.is_empty() {
                author_name = string(&who["name"]);
            }
            let author_portrait = clean(&string(&who["portrait"]));
            let created_at = num(&m["time"]).max(0);
            let is_floor = num(&m["is_floor"]) != 0;
            // 仅采信上游明确给出的子回复编号；严禁拿 post_id 伪造 cid
            let cid = [
                num(&m["comment_id"]),
                num(&m["cid"]),
                if is_floor { num(&m["quote_pid"]) } else { 0 },
            ]
            .into_iter()
            .find(|&id| id > 0 && id != post_id);
            Some(TiebaMessageItem {
                id: if post_id > 0 {
                    if let Some(comment_id) = cid {
                        format!("{kind}:{thread_id}:{post_id}:{comment_id}")
                    } else {
                        format!("{kind}:{thread_id}:{post_id}")
                    }
                } else {
                    format!("{kind}:{thread_id}:{created_at}:{page}:{idx}")
                },
                kind: kind.into(),
                forum_id: num(&m["forum_id"]).max(num(&m["fid"])).max(0),
                forum_name: string(&m["fname"]),
                thread_id,
                post_id,
                cid,
                floor: None,
                title: string(&m["title"]),
                content,
                quote_content: string(&m["quote_content"]),
                quote_author: {
                    let qa = string(&m["quote_user"]["name_show"]);
                    if !qa.is_empty() {
                        qa
                    } else {
                        let qa2 = string(&m["quote_user"]["name"]);
                        if !qa2.is_empty() {
                            qa2
                        } else {
                            string(&m["quote_author"])
                        }
                    }
                },
                author_name,
                author_avatar: avatar(&author_portrait),
                author_portrait,
                is_floor,
                created_at,
                preserved_deleted: false,
                preserved_thread_deleted: false,
                preserved_at: None,
            })
        })
        .collect();
    Ok(TiebaMessagePage {
        items,
        page,
        has_more: num(&v["page"]["has_more"]) != 0,
        fetched_at: Utc::now().timestamp(),
    })
}

pub fn card(u: &w::User) -> Result<UserCard> {
    if u.id <= 0 || u.portrait.is_empty() {
        return Err(TiebaError::NotFound("用户"));
    }
    let portrait = clean(&u.portrait);
    let user_name = clean_user_name(&u.name);
    Ok(UserCard {
        avatar_url: avatar(&portrait),
        portrait,
        user_id: u.id,
        tieba_uid: u.tieba_uid.parse().unwrap_or_default(),
        user_name,
        nick_name: u.name_show.clone(),
        tb_age: u.tb_age.clone(),
        ip_location: u.ip_address.clone(),
        intro: String::new(),
        post_num: u.post_num.into(),
        fan_num: u.fans_num.into(),
        follow_num: u.concern_num.into(),
        like_forum_num: 0,
        total_agree_num: 0,
        is_followed: false,
        sex: 0,
        is_svip: false,
        // 实测 priv_sets.post 仅出现 0/1，不再据此误判；改由 /c/u/feed/userpost 的 hide_post==1 && post_list.is_empty() 精确判定
        is_hide_posts: false,
        local_note: None,
        managed_forum_statuses: vec![],
        recent_posts: vec![],
        local_snapshots: vec![],
    })
}

pub(super) fn author(id: i64, embedded: Option<&w::User>, users: &[w::User]) -> AuthorBrief {
    let id = if id > 0 {
        id
    } else {
        embedded.map(|u| u.id).unwrap_or(0)
    };
    let u = users.iter().find(|u| u.id == id).or(embedded);
    let portrait = u.map(|u| clean(&u.portrait)).unwrap_or_default();
    AuthorBrief {
        user_id: id,
        avatar_url: avatar(&portrait),
        portrait,
        tieba_uid: u.and_then(|u| u.tieba_uid.parse().ok()).unwrap_or_default(),
        user_name: u.map(|u| clean_user_name(&u.name)).unwrap_or_default(),
        nick_name: u.map(|u| u.name_show.clone()).unwrap_or_default(),
        level: u.map(|u| u.level_id.max(0) as u32).unwrap_or(0),
        ip_location: u.map(|u| u.ip_address.clone()).unwrap_or_default(),
        is_bawu: u.is_some_and(|u| u.is_bawu != 0),
        local_note: None,
    }
}

pub fn history(records: Vec<w::Record>, user: &UserCard) -> Vec<ContentSnapshot> {
    let mut result = Vec::new();
    for record in records {
        for item in record.content {
            let (content, images, _) = content(&item.post_content);
            let is_thread_post = item.post_type == 0
                && (record.is_thread != 0
                    || (record.first_post_id > 0
                        && (item.post_id == record.first_post_id
                            || (item.post_id == 0 && record.post_id == record.first_post_id)))
                    || item.floor == 1);
            let id = match item.post_type {
                0 if is_thread_post => {
                    format!(
                        "{}:{}:t:{}",
                        record.forum_id,
                        record.thread_id,
                        item.post_id.max(record.post_id)
                    )
                }
                0 => format!("{}:{}:p:{}", record.forum_id, record.thread_id, item.post_id),
                1 => format!("{}:{}:c:{}", record.forum_id, record.thread_id, item.post_id),
                other => format!(
                    "{}:{}:u:{other}:{}",
                    record.forum_id, record.thread_id, item.post_id
                ),
            };
            let floor = if is_thread_post {
                Some(1i64)
            } else if item.floor > 0 {
                Some(i64::from(item.floor))
            } else {
                None
            };
            result.push(ContentSnapshot {
                id,
                fid: record.forum_id,
                fname: record.forum_name.trim().to_string(),
                tid: record.thread_id,
                pid: (!is_thread_post && item.post_type == 0).then_some(item.post_id),
                cid: (item.post_type == 1).then_some(item.post_id),
                floor,
                portrait: user.portrait.clone(),
                author_name: user.nick_name.clone(),
                title: record.title.clone(),
                content,
                images: images.into_iter().map(|m| m.origin_url).collect(),
                source: "remote".into(),
                created_at: DateTime::from_timestamp(item.create_time, 0).unwrap_or_default(),
            });
        }
    }
    result
}

