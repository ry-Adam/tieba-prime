use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedPrivateContent {
    pub kind: PrivateMessageKind,
    pub content: String,
    pub image_url: Option<String>,
    pub media: Option<PrivateMessageMedia>,
}

/// 单遍 HTML 实体反转义，解决贴吧私信 JSON 被转义为 `{&quot;...&quot;}` 的问题。
pub(crate) fn unescape_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx..];
        if let Some(semi_idx) = after_amp.find(';') {
            let entity = &after_amp[1..semi_idx];
            if entity.len() <= 10 {
                let decoded = match entity {
                    "quot" | "#34" | "#x22" | "#X22" => Some('"'),
                    "apos" | "#39" | "#x27" | "#X27" => Some('\''),
                    "lt" | "#60" | "#x3c" | "#X3C" => Some('<'),
                    "gt" | "#62" | "#x3e" | "#X3E" => Some('>'),
                    "amp" | "#38" | "#x26" | "#X26" => Some('&'),
                    "nbsp" | "#160" => Some(' '),
                    _ => {
                        if let Some(hex) = entity
                            .strip_prefix("#x")
                            .or_else(|| entity.strip_prefix("#X"))
                        {
                            u32::from_str_radix(hex, 16)
                                .ok()
                                .and_then(char::from_u32)
                        } else if let Some(dec) = entity.strip_prefix('#') {
                            dec.parse::<u32>().ok().and_then(char::from_u32)
                        } else {
                            None
                        }
                    }
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    rest = &after_amp[semi_idx + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = &after_amp[1..];
    }
    out.push_str(rest);
    out
}

pub(super) fn normalize_pm_media_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        let host = rest
            .split('/')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if [
            "baidu.com",
            "bdimg.com",
            "bdstatic.com",
            "bcebos.com",
            "tiebaimg.com",
        ]
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
        {
            format!("https://{rest}")
        } else {
            trimmed.to_string()
        }
    } else if trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        return None;
    };
    Some(normalized)
}

pub(super) fn parse_size_pair(raw: &str) -> (Option<u32>, Option<u32>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let sep = if trimmed.contains(',') {
        ','
    } else if trimmed.contains('x') {
        'x'
    } else if trimmed.contains('X') {
        'X'
    } else if trimmed.contains('*') {
        '*'
    } else {
        return (None, None);
    };
    let mut parts = trimmed.split(sep).map(str::trim);
    let w = parts.next().and_then(|s| s.parse::<u32>().ok()).filter(|&n| n > 0 && n <= 20_000);
    let h = parts.next().and_then(|s| s.parse::<u32>().ok()).filter(|&n| n > 0 && n <= 20_000);
    match (w, h) {
        (Some(w), Some(h)) => (Some(w), Some(h)),
        _ => (None, None),
    }
}

pub(super) fn json_u32_any(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u32> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            let n = match v {
                Value::Number(num) => num.as_u64(),
                Value::String(s) => s.trim().parse::<u64>().ok(),
                _ => None,
            };
            if let Some(val) = n
                && val > 0
                && val <= u32::MAX as u64
            {
                return Some(val as u32);
            }
        }
    }
    None
}

pub(super) fn json_obj_url_any(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(s) = obj.get(*key).and_then(Value::as_str)
            && let Some(u) = normalize_pm_media_url(s)
        {
            return Some(u);
        }
    }
    None
}

pub(super) fn json_obj_str_any(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> String {
    for key in keys {
        if let Some(s) = obj.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    String::new()
}

pub(super) fn json_obj_i64_any(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<i64> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            let n = match v {
                Value::Number(num) => num.as_i64(),
                Value::String(s) => s.trim().parse::<i64>().ok(),
                _ => None,
            };
            if let Some(val) = n
                && val > 0
            {
                return Some(val);
            }
        }
    }
    None
}

pub(super) fn parse_pm_object(
    obj: &serde_json::Map<String, Value>,
    msg_type: i32,
) -> Option<ParsedPrivateContent> {
    let elem_type = obj
        .get("type")
        .map(|v| match v {
            Value::Number(n) => n.as_i64().unwrap_or(0) as i32,
            Value::String(s) => s.trim().parse::<i32>().unwrap_or(0),
            _ => 0,
        })
        .unwrap_or(0);
    let elem_type_str = obj
        .get("type")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();

    // 撤回事件
    if elem_type_str == "recall"
        || obj.contains_key("recall_msg_id")
        || obj.get("is_recall").is_some_and(|v| v == &Value::Bool(true) || v == &Value::from(1))
    {
        let label = json_obj_str_any(obj, &["text", "content", "msg", "desc"]);
        let text = if label.is_empty() {
            "对方撤回了一条消息".to_string()
        } else {
            label
        };
        return Some(ParsedPrivateContent {
            kind: PrivateMessageKind::Recall,
            content: text.clone(),
            image_url: None,
            media: Some(PrivateMessageMedia {
                label: Some(text),
                ..Default::default()
            }),
        });
    }

    // 视频消息
    let video_url = json_obj_url_any(obj, &["video_url", "video", "play_url", "mp4_url"]);
    if video_url.is_some()
        || elem_type_str == "video"
        || msg_type == 5
        || obj.contains_key("first_frame_cover")
        || obj.contains_key("video_duration")
    {
        let thumb_url = json_obj_url_any(
            obj,
            &[
                "first_frame_cover",
                "thumbnail_url",
                "cover",
                "cover_url",
                "thumb",
                "pic",
                "src",
            ],
        );
        let duration_sec = json_u32_any(obj, &["video_duration", "duration", "during_time"]);
        let (width, height) = {
            let bsize = json_obj_str_any(obj, &["bsize", "big_size", "size"]);
            let (w, h) = parse_size_pair(&bsize);
            (
                w.or_else(|| json_u32_any(obj, &["width", "w"])),
                h.or_else(|| json_u32_any(obj, &["height", "h"])),
            )
        };
        let title = {
            let t = json_obj_str_any(obj, &["title", "text", "desc"]);
            (!t.is_empty()).then_some(t)
        };
        let summary = match duration_sec {
            Some(sec) => format!("[视频 {sec}\"]"),
            None => "[视频]".to_string(),
        };
        let fallback_img = thumb_url.clone();
        return Some(ParsedPrivateContent {
            kind: PrivateMessageKind::Video,
            content: summary,
            image_url: fallback_img,
            media: Some(PrivateMessageMedia {
                url: video_url,
                thumb_url,
                width,
                height,
                duration_sec,
                title,
                ..Default::default()
            }),
        });
    }

    // 语音消息
    if elem_type == 10
        || elem_type_str == "voice"
        || obj.contains_key("voice_md5")
        || obj.contains_key("during_time")
        || obj.contains_key("voice_url")
    {
        let url = json_obj_url_any(obj, &["voice_url", "audio_url", "url", "src"]);
        let duration_sec = json_u32_any(obj, &["during_time", "duration", "duration_sec", "time"]);
        let text = match duration_sec {
            Some(sec) => format!("[语音 {sec}\"]"),
            None => "[语音]".to_string(),
        };
        return Some(ParsedPrivateContent {
            kind: PrivateMessageKind::Voice,
            content: text,
            image_url: None,
            media: Some(PrivateMessageMedia {
                url,
                duration_sec,
                label: Some(json_obj_str_any(obj, &["text", "voice_md5"])).filter(|s| !s.is_empty()),
                ..Default::default()
            }),
        });
    }

    // 帖子 / 贴吧分享卡片
    let tid = json_obj_i64_any(obj, &["tid", "thread_id"]);
    let fid = json_obj_i64_any(obj, &["fid", "forum_id"]);
    let forum_name = json_obj_str_any(obj, &["forum_name", "fname", "bar_name"]);
    let has_share_card = tid.is_some()
        || (fid.is_some() && !forum_name.is_empty())
        || elem_type_str == "share"
        || elem_type_str == "thread";
    if has_share_card {
        let link_url = json_obj_url_any(obj, &["url", "link", "jump_url", "h5_url"]);
        let thumb_url = json_obj_url_any(
            obj,
            &["pic", "pic_url", "cover", "cover_url", "thumb", "src", "img"],
        );
        let title = {
            let t = json_obj_str_any(obj, &["title", "text", "name"]);
            if !t.is_empty() {
                t
            } else if !forum_name.is_empty() {
                format!("{forum_name}吧")
            } else {
                "贴吧分享".to_string()
            }
        };
        let summary = {
            let s = json_obj_str_any(obj, &["summary", "desc", "content", "abstract"]);
            (!s.is_empty()).then_some(s)
        };
        let preview = format!("[分享] {title}");
        return Some(ParsedPrivateContent {
            kind: PrivateMessageKind::ThreadShare,
            content: preview,
            image_url: thumb_url.clone(),
            media: Some(PrivateMessageMedia {
                url: link_url,
                thumb_url,
                title: Some(title),
                summary,
                forum_name: (!forum_name.is_empty()).then_some(forum_name),
                tid,
                fid,
                ..Default::default()
            }),
        });
    }

    // 贴纸 / 自定义表情
    let is_sticker = elem_type == 2
        || elem_type_str == "emoticon"
        || elem_type_str == "sticker"
        || obj.contains_key("emoticon")
        || obj.contains_key("sticker")
        || (obj.contains_key("c") && (obj.contains_key("text") || obj.contains_key("img")));
    if is_sticker {
        let thumb_url = json_obj_url_any(obj, &["src", "thumb", "img", "url", "pic", "pic_url"]);
        let full_url = json_obj_url_any(
            obj,
            &["big_src", "origin_src", "pic_url", "img", "url", "src"],
        );
        let label_raw = json_obj_str_any(obj, &["c", "text", "desc", "name", "title"]);
        if let Some(primary) = full_url.clone().or_else(|| thumb_url.clone()) {
            let (w, h) = parse_size_pair(&json_obj_str_any(obj, &["bsize", "big_size", "size"]));
            let width = w.or_else(|| json_u32_any(obj, &["width", "w"]));
            let height = h.or_else(|| json_u32_any(obj, &["height", "h"]));
            let display = if !label_raw.is_empty() {
                label_raw.clone()
            } else {
                "[表情]".to_string()
            };
            return Some(ParsedPrivateContent {
                kind: PrivateMessageKind::Sticker,
                content: display,
                image_url: Some(primary),
                media: Some(PrivateMessageMedia {
                    url: full_url.or_else(|| thumb_url.clone()),
                    thumb_url,
                    width,
                    height,
                    label: (!label_raw.is_empty()).then_some(label_raw),
                    ..Default::default()
                }),
            });
        }
        if !label_raw.is_empty() {
            let text = if label_raw.starts_with("#(") || label_raw.starts_with('[') {
                label_raw
            } else {
                format!("[{label_raw}]")
            };
            return Some(ParsedPrivateContent {
                kind: PrivateMessageKind::Text,
                content: text,
                image_url: None,
                media: None,
            });
        }
    }

    // 图片消息（覆盖变体 A/B：`type:"3"` + `src` + `big_src` + `bsize` + `big_size`）
    let big_src = json_obj_url_any(obj, &["big_src", "origin_src", "origin_url", "pic_url"]);
    let thumb_src = json_obj_url_any(obj, &["src", "thumb", "thumb_url", "pic", "img", "image_url", "url"]);
    let is_image = elem_type == 3
        || msg_type == 2
        || elem_type_str == "image"
        || elem_type_str == "pic"
        || obj.contains_key("big_src")
        || obj.contains_key("origin_src")
        || obj.contains_key("picId")
        || obj.contains_key("pic_id")
        || obj.contains_key("bsize")
        || obj.contains_key("big_size")
        || obj.contains_key("pic_url");
    if is_image && (big_src.is_some() || thumb_src.is_some()) {
        let bsize = json_obj_str_any(obj, &["bsize", "size"]);
        let big_size = json_obj_str_any(obj, &["big_size"]);
        let (bw, bh) = parse_size_pair(&bsize);
        let (lw, lh) = parse_size_pair(&big_size);
        let width = bw
            .or(lw)
            .or_else(|| json_u32_any(obj, &["width", "w"]));
        let height = bh
            .or(lh)
            .or_else(|| json_u32_any(obj, &["height", "h"]));
        let url = big_src.clone().or_else(|| thumb_src.clone());
        let thumb_url = thumb_src.clone().or_else(|| big_src.clone());
        let fallback_img = url.clone().or_else(|| thumb_url.clone());
        return Some(ParsedPrivateContent {
            kind: PrivateMessageKind::Image,
            content: "[图片]".to_string(),
            image_url: fallback_img,
            media: Some(PrivateMessageMedia {
                url,
                thumb_url,
                width,
                height,
                ..Default::default()
            }),
        });
    }

    // 纯文本片段（例如混合数组里的 `{type:"0", text:"..."}`）
    if elem_type == 0 || elem_type_str == "text" {
        let txt = json_obj_str_any(obj, &["text", "content", "msg"]);
        if !txt.is_empty() {
            return Some(ParsedPrivateContent {
                kind: PrivateMessageKind::Text,
                content: txt,
                image_url: None,
                media: None,
            });
        }
    }

    // 兜底提取可读字段（绝不直接泄露原始 JSON）
    let readable = json_obj_str_any(obj, &["text", "content", "desc", "title", "msg", "summary"]);
    if !readable.is_empty() {
        return Some(ParsedPrivateContent {
            kind: if msg_type == 3 {
                PrivateMessageKind::Voice
            } else {
                PrivateMessageKind::Unknown
            },
            content: readable,
            image_url: thumb_src,
            media: None,
        });
    }

    None
}

pub(super) fn parse_pm_json_value(val: &Value, msg_type: i32) -> Option<ParsedPrivateContent> {
    match val {
        Value::Object(obj) => parse_pm_object(obj, msg_type),
        Value::Array(arr) => {
            let mut text_parts = Vec::new();
            let mut media_hit: Option<ParsedPrivateContent> = None;
            for elem in arr {
                if let Value::Object(obj) = elem
                    && let Some(parsed) = parse_pm_object(obj, msg_type)
                {
                    if parsed.kind == PrivateMessageKind::Text {
                        if !parsed.content.is_empty() {
                            text_parts.push(parsed.content);
                        }
                    } else if media_hit.is_none() {
                        media_hit = Some(parsed);
                    }
                } else if let Value::String(s) = elem {
                    let t = s.trim();
                    if !t.is_empty() {
                        text_parts.push(t.to_string());
                    }
                }
            }
            if let Some(mut hit) = media_hit {
                if !text_parts.is_empty() {
                    let combined = text_parts.join("");
                    if let Some(m) = hit.media.as_mut()
                        && m.summary.is_none()
                    {
                        m.summary = Some(combined.clone());
                    }
                    if hit.kind == PrivateMessageKind::Sticker && hit.content == "[表情]" {
                        hit.content = combined;
                    }
                }
                return Some(hit);
            }
            if !text_parts.is_empty() {
                return Some(ParsedPrivateContent {
                    kind: PrivateMessageKind::Text,
                    content: text_parts.join(""),
                    image_url: None,
                    media: None,
                });
            }
            None
        }
        _ => None,
    }
}

/// 解析私信正文为结构化富媒体载荷（先做 HTML 实体反转义，再按 JSON 数组/对象解析）。
pub(crate) fn parse_private_message_content(raw: &Value, msg_type: i32) -> ParsedPrivateContent {
    match raw {
        Value::Object(_) | Value::Array(_) => {
            if let Some(parsed) = parse_pm_json_value(raw, msg_type) {
                return parsed;
            }
            fallback_unknown_pm(msg_type)
        }
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return fallback_unknown_pm(msg_type);
            }
            let unescaped = unescape_html_entities(trimmed);
            let candidate = unescaped.trim();
            if (candidate.starts_with('[') || candidate.starts_with('{'))
                && let Ok(json_val) = serde_json::from_str::<Value>(candidate)
            {
                if let Some(parsed) = parse_pm_json_value(&json_val, msg_type) {
                    return parsed;
                }
                return fallback_unknown_pm(msg_type);
            }
            if candidate.contains("撤回了一条消息") {
                return ParsedPrivateContent {
                    kind: PrivateMessageKind::Recall,
                    content: candidate.to_string(),
                    image_url: None,
                    media: Some(PrivateMessageMedia {
                        label: Some(candidate.to_string()),
                        ..Default::default()
                    }),
                };
            }
            if msg_type == 100 || msg_type == 7 {
                return ParsedPrivateContent {
                    kind: PrivateMessageKind::System,
                    content: candidate.to_string(),
                    image_url: None,
                    media: Some(PrivateMessageMedia {
                        label: Some(candidate.to_string()),
                        ..Default::default()
                    }),
                };
            }
            ParsedPrivateContent {
                kind: PrivateMessageKind::Text,
                content: candidate.to_string(),
                image_url: None,
                media: None,
            }
        }
        _ => fallback_unknown_pm(msg_type),
    }
}

pub(super) fn fallback_unknown_pm(msg_type: i32) -> ParsedPrivateContent {
    let (kind, text) = match msg_type {
        2 => (PrivateMessageKind::Image, "[图片]"),
        3 => (PrivateMessageKind::Voice, "[语音]"),
        4 => (PrivateMessageKind::Sticker, "[表情]"),
        5 => (PrivateMessageKind::Video, "[视频]"),
        _ => (PrivateMessageKind::Unknown, "[暂不支持的消息类型]"),
    };
    ParsedPrivateContent {
        kind,
        content: text.to_string(),
        image_url: None,
        media: None,
    }
}

pub(crate) fn parse_group_msg_history(
    raw: &[u8],
    chat_uid: i64,
    self_uid: i64,
    cursor: i64,
) -> Result<PrivateMessageHistoryResponse, ImError> {
    let res = GetGroupMsgRes::decode(raw)
        .map_err(|_| ImError::Transport("私信消息响应解析失败".into()))?;
    if let Some(err) = res.error.as_ref()
        && err.errorno != 0
    {
        return Err(ImError::Rejected {
            code: err.errorno,
            message: sanitize_im_message(&err.errmsg, "暂时无法读取该会话消息"),
        });
    }
    let mut messages = Vec::new();
    if let Some(data) = res.data {
        for block in data.group_info {
            let group_type = block
                .group_info
                .as_ref()
                .map(|g| g.group_type)
                .unwrap_or(GROUP_TYPE_PRIVATE_MSG);
            if group_type != 0 && group_type != GROUP_TYPE_PRIVATE_MSG {
                continue;
            }
            for item in block.msg_list {
                if item.msg_type == MSG_TYPE_READ_RECEIPT || item.msg_type == MSG_TYPE_BADGE_SYNC {
                    continue;
                }
                let from_uid = item.user_info.as_ref().map(|u| u.user_id).unwrap_or(0);
                let to_uid = item.to_user_info.as_ref().map(|u| u.user_id).unwrap_or(0);
                // 贴吧私信聚合组（group_type=6）同时包含「对方发给我」和「我发给对方」的消息：
                // - 收到的消息：from_uid == chat_uid（且若携带 to_uid 则应为 self_uid）
                // - 发出的消息：from_uid == self_uid && to_uid == chat_uid
                // 两个方向都保留，并严格排除与其他联系人之间的消息。
                let is_from_peer = from_uid == chat_uid
                    && (to_uid == 0 || self_uid == 0 || to_uid == self_uid);
                let is_sent_to_peer =
                    self_uid > 0 && from_uid == self_uid && to_uid == chat_uid;
                if !is_from_peer && !is_sent_to_peer {
                    continue;
                }
                if cursor > 0 && item.msg_id >= cursor {
                    continue;
                }
                let content_val = serde_json::Value::String(item.content);
                let parsed = parse_private_message_content(&content_val, item.msg_type);
                messages.push(PrivateMessageItem {
                    msg_id: item.msg_id,
                    from_uid,
                    is_self: is_sent_to_peer,
                    msg_type: item.msg_type,
                    kind: parsed.kind,
                    content: parsed.content,
                    image_url: parsed.image_url,
                    media: parsed.media,
                    created_at: i64::from(item.create_time.max(0)),
                });
            }
        }
    }
    messages.sort_by_key(|m| (m.created_at, m.msg_id));
    messages.dedup_by_key(|m| m.msg_id);
    let next_cursor = messages.first().map(|m| m.msg_id).unwrap_or(0);
    let _ = cursor;
    let has_more = !messages.is_empty() && next_cursor > 1;
    Ok(PrivateMessageHistoryResponse {
        chat_uid,
        messages,
        has_more,
        next_cursor,
        limited_notice: None,
    })
}

pub(crate) fn parse_send_msg_response(raw: &[u8]) -> Result<SendPrivateMessageResponse, ImError> {
    let res = CommitPersonalMsgRes::decode(raw)
        .map_err(|_| ImError::Transport("私信发送响应解析失败".into()))?;
    if let Some(err) = res.error.as_ref()
        && err.errorno != 0
    {
        return Err(ImError::Rejected {
            code: err.errorno,
            message: sanitize_im_message(&err.errmsg, "私信发送未通过，请稍后重试"),
        });
    }
    let Some(data) = res.data else {
        return Err(ImError::Transport("私信服务未返回发送结果".into()));
    };
    if let Some(block) = data.block_info.as_ref()
        && block.block_errno != 0
    {
        return Err(ImError::Rejected {
            code: block.block_errno,
            message: sanitize_im_message(
                &block.block_errmsg,
                "对方设置或平台限制，暂时无法发送",
            ),
        });
    }
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .ok();
    Ok(SendPrivateMessageResponse {
        sent: true,
        msg_id: (data.msg_id > 0).then_some(data.msg_id),
        created_at: now_secs,
        degraded: false,
        reason: None,
        fallback_url: None,
    })
}

pub(super) fn sanitize_im_message(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return fallback.to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    for forbidden in [
        "protobuf",
        "websocket",
        "aes",
        "rsa",
        "pbkdf2",
        "cmd",
        "bduss",
        "stoken",
    ] {
        if lower.contains(forbidden) {
            return fallback.to_string();
        }
    }
    trimmed.to_string()
}
