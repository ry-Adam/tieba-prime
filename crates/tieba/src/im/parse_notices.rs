use super::*;

pub(super) fn json_str_any(v: &Value, keys: &[&str]) -> String {
    for &k in keys {
        match v.get(k) {
            Some(Value::String(s)) if !s.trim().is_empty() => return s.trim().to_string(),
            Some(Value::Number(n)) => return n.to_string(),
            _ => {}
        }
    }
    String::new()
}

pub(super) fn json_i64_any(v: &Value, keys: &[&str]) -> i64 {
    for &k in keys {
        match v.get(k) {
            Some(Value::Number(n)) => {
                if let Some(i) = n.as_i64()
                    && i > 0
                {
                    return i;
                }
            }
            Some(Value::String(s)) => {
                if let Ok(i) = s.trim().parse::<i64>()
                    && i > 0
                {
                    return i;
                }
            }
            _ => {}
        }
    }
    0
}

pub(super) fn extract_forum_name_from_text(text: &str) -> String {
    let Some(start) = text.find("您在") else {
        return String::new();
    };
    let rest = &text[start + "您在".len()..];
    let Some(end) = rest.find('吧') else {
        return String::new();
    };
    let candidate = rest[..end].trim();
    if candidate.is_empty() || candidate.chars().count() > 30 {
        return String::new();
    }
    candidate.to_string()
}

pub(super) fn extract_query_i64(url: &str, keys: &[&str]) -> i64 {
    let Some((_, query)) = url.split_once('?') else {
        return 0;
    };
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if keys.iter().any(|&want| k.eq_ignore_ascii_case(want)) {
            let digits: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<i64>()
                && n > 0
            {
                return n;
            }
        }
    }
    0
}

pub(super) fn extract_tid_from_url(url: &str) -> i64 {
    if let Some(pos) = url.find("/p/") {
        let rest = &url[pos + 3..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<i64>()
            && n > 0
        {
            return n;
        }
    }
    extract_query_i64(url, &["tid", "kz", "thread_id"])
}

pub(super) fn extract_fid_from_url(url: &str) -> i64 {
    extract_query_i64(url, &["forum_id", "fid"])
}

pub(super) fn classify_official_notice(
    group_type: i32,
    title: &str,
    content: &str,
    sender_name: &str,
    service_id: &str,
) -> &'static str {
    if matches!(service_id, "71" | "72") || sender_name.contains("吧主") {
        return "bazhu";
    }
    let combined = format!("{title} {content}");
    if [
        "吧主",
        "吧务",
        "关键词",
        "申诉",
        "待处理",
        "解封",
        "小吧",
        "风纪",
        "待审",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        return "bazhu";
    }
    if ["吧广播", "广播", "群发通知", "吧内通知"]
        .iter()
        .any(|kw| combined.contains(kw))
    {
        return "broadcast";
    }
    if ["站务", "社区公约", "违规处理", "封禁通知", "贴吧管理", "版务"]
        .iter()
        .any(|kw| combined.contains(kw))
    {
        return "station";
    }
    if ["系统消息", "系统通知"].iter().any(|kw| combined.contains(kw)) {
        return "system";
    }
    match group_type {
        8 => "bazhu",
        9 => "broadcast",
        10 => "station",
        _ => "system",
    }
}

pub(crate) fn parse_official_notice_item(
    group_id: i64,
    group_type: i32,
    item: &ImMsgInfo,
    group_last_msg_id: i64,
) -> Option<OfficialNoticeItem> {
    // group_id=9 / msg_type=10 是贴吧 IM 红点计数器心跳包（fans/replyme/atme），不是官方通知。
    if item.msg_type == MSG_TYPE_BADGE_SYNC && (item.msg_id <= 0 || group_id == 9) {
        return None;
    }

    let raw = item.content.trim();
    if raw.is_empty() {
        return None;
    }

    let mut title = String::new();
    let mut content = String::new();
    let mut forum_name = String::new();
    let mut fid = 0i64;
    let mut tid = 0i64;
    let mut cover_url = String::new();
    let mut link_url = String::new();
    let mut service_id = String::new();
    let mut explicit_unread: Option<bool> = None;

    let parsed_root = if raw.starts_with('{') || raw.starts_with('[') {
        serde_json::from_str::<Value>(raw).ok().and_then(|v| match v {
            Value::Object(_) => Some(v),
            Value::Array(arr) => arr
                .iter()
                .find(|el| {
                    el.is_object()
                        && el
                            .get("isShow")
                            .and_then(|s| s.as_str())
                            .map(|s| s != "0")
                            .unwrap_or(true)
                })
                .or_else(|| arr.iter().find(|el| el.is_object()))
                .cloned(),
            _ => None,
        })
    } else {
        None
    };

    if let Some(parsed) = parsed_root {
        let sources: Vec<&Value> = [
            Some(&parsed),
            parsed.get("data").filter(|v| v.is_object()),
            parsed.get("card").filter(|v| v.is_object()),
            parsed.get("body").filter(|v| v.is_object()),
            parsed.get("ext").filter(|v| v.is_object()),
        ]
        .into_iter()
        .flatten()
        .collect();

        for src in &sources {
            if title.is_empty() {
                title = json_str_any(src, &["title", "subject", "head", "header", "notice_title"]);
            }
            if content.is_empty() {
                content = json_str_any(
                    src,
                    &[
                        "content",
                        "desc",
                        "description",
                        "text",
                        "body",
                        "summary",
                        "msg",
                        "abstract",
                    ],
                );
            }
            if forum_name.is_empty() {
                forum_name = json_str_any(src, &["forum_name", "fname", "bar_name"]);
            }
            if fid == 0 {
                fid = json_i64_any(src, &["fid", "forum_id"]);
            }
            if tid == 0 {
                tid = json_i64_any(src, &["tid", "thread_id"]);
            }
            if cover_url.is_empty() {
                cover_url = json_str_any(
                    src,
                    &[
                        "pic",
                        "img",
                        "cover",
                        "cover_url",
                        "image",
                        "image_url",
                        "pic_url",
                        "thumb",
                        "src",
                    ],
                );
            }
            if link_url.is_empty() {
                link_url = json_str_any(
                    src,
                    &[
                        "url",
                        "link",
                        "jump_url",
                        "target_url",
                        "redirect_url",
                        "h5_url",
                    ],
                );
            }
            if service_id.is_empty() {
                service_id = json_str_any(src, &["service_id"]);
            }
            if explicit_unread.is_none() {
                if let Some(u) = src.get("unread").or_else(|| src.get("is_unread")) {
                    explicit_unread = Some(match u {
                        Value::Bool(b) => *b,
                        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
                        Value::String(s) => s.trim() == "1" || s.eq_ignore_ascii_case("true"),
                        _ => false,
                    });
                } else if let Some(r) = src.get("is_read").or_else(|| src.get("read_status")) {
                    explicit_unread = Some(match r {
                        Value::Bool(b) => !*b,
                        Value::Number(n) => n.as_i64().unwrap_or(1) == 0,
                        Value::String(s) => s.trim() == "0" || s.eq_ignore_ascii_case("false"),
                        _ => false,
                    });
                }
            }
        }
    } else {
        content = raw.to_string();
    }

    if title.is_empty() && content.is_empty() {
        return None;
    }
    if forum_name.is_empty() {
        forum_name = extract_forum_name_from_text(&content);
        if forum_name.is_empty() {
            forum_name = extract_forum_name_from_text(&title);
        }
    }
    if fid == 0 && !link_url.is_empty() {
        fid = extract_fid_from_url(&link_url);
    }
    if tid == 0 && !link_url.is_empty() {
        tid = extract_tid_from_url(&link_url);
    }

    let sender_name = item
        .user_info
        .as_ref()
        .map(|u| u.user_name.as_str())
        .unwrap_or("");
    let category = classify_official_notice(
        group_type,
        &title,
        &content,
        sender_name,
        &service_id,
    )
    .to_string();
    if title.is_empty() {
        title = match category.as_str() {
            "bazhu" => {
                if !forum_name.is_empty() {
                    format!("{forum_name}吧 吧主通知")
                } else {
                    "吧主通知".to_string()
                }
            }
            "broadcast" => {
                if !forum_name.is_empty() {
                    format!("{forum_name}吧 吧广播")
                } else {
                    "吧广播".to_string()
                }
            }
            "station" => "站务消息".to_string(),
            _ => "系统消息".to_string(),
        };
    }
    if content.is_empty() {
        content = title.clone();
    }

    let created_at = if item.create_time > 0 {
        DateTime::<Utc>::from_timestamp(i64::from(item.create_time), 0).unwrap_or_else(Utc::now)
    } else {
        Utc::now()
    };
    let is_recent = (Utc::now() - created_at).num_days().abs() <= 7;
    let unread = explicit_unread.unwrap_or(
        item.msg_id > 0 && group_last_msg_id > 0 && item.msg_id >= group_last_msg_id && is_recent,
    );

    Some(OfficialNoticeItem {
        id: format!("im:{group_id}:{}", item.msg_id),
        category,
        title,
        content,
        forum_name,
        fid,
        tid,
        cover_url,
        link_url,
        created_at,
        unread,
    })
}

pub(crate) fn parse_official_notices_res(
    raw: &[u8],
    group_meta: &HashMap<i64, OfficialGroupMeta>,
) -> Result<Vec<OfficialNoticeItem>, ImError> {
    let res = GetGroupMsgRes::decode(raw)
        .map_err(|_| ImError::Transport("官方通知响应解析失败".into()))?;
    if let Some(err) = res.error.as_ref()
        && err.errorno != 0
    {
        return Err(ImError::Rejected {
            code: err.errorno,
            message: sanitize_im_message(&err.errmsg, "暂时无法拉取官方通知"),
        });
    }
    let mut items = Vec::new();
    if let Some(data) = res.data {
        for block in data.group_info {
            let group_id = block
                .group_info
                .as_ref()
                .map(|g| g.group_id)
                .unwrap_or(0);
            let meta = group_meta.get(&group_id);
            let group_type = block
                .group_info
                .as_ref()
                .map(|g| g.group_type)
                .filter(|&t| t != 0)
                .or_else(|| meta.map(|m| m.group_type))
                .unwrap_or(0);
            if group_type == GROUP_TYPE_PRIVATE_MSG {
                continue;
            }
            let last_msg_id = block
                .group_info
                .as_ref()
                .map(|g| g.last_msg_id)
                .filter(|&id| id > 0)
                .or_else(|| meta.map(|m| m.last_msg_id))
                .unwrap_or(0);
            for msg in &block.msg_list {
                if let Some(notice) =
                    parse_official_notice_item(group_id, group_type, msg, last_msg_id)
                {
                    items.push(notice);
                }
            }
        }
    }
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
    Ok(items)
}

pub fn build_official_notices_page(mut items: Vec<OfficialNoticeItem>) -> OfficialNoticesPage {
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
    let mut unread_bazhu = 0u32;
    let mut unread_broadcast = 0u32;
    let mut unread_station = 0u32;
    let mut unread_system = 0u32;
    for item in &items {
        if !item.unread {
            continue;
        }
        match item.category.as_str() {
            "bazhu" => unread_bazhu += 1,
            "broadcast" => unread_broadcast += 1,
            "station" => unread_station += 1,
            _ => unread_system += 1,
        }
    }
    OfficialNoticesPage {
        items,
        unread_bazhu,
        unread_broadcast,
        unread_station,
        unread_system,
    }
}

