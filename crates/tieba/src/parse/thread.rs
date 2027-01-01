use super::*;

pub(super) fn emoticon_name_by_index(idx: u32) -> Option<&'static str> {
    match idx {
        1 => Some("呵呵"),
        2 => Some("哈哈"),
        3 => Some("吐舌"),
        4 => Some("啊"),
        5 => Some("酷"),
        6 => Some("怒"),
        7 => Some("开心"),
        8 => Some("汗"),
        9 => Some("泪"),
        10 => Some("黑线"),
        11 => Some("鄙视"),
        12 => Some("不高兴"),
        13 => Some("真棒"),
        14 => Some("钱"),
        15 => Some("疑问"),
        16 => Some("阴险"),
        17 => Some("吐"),
        18 => Some("咦"),
        19 => Some("委屈"),
        20 => Some("花心"),
        21 => Some("呼~"),
        22 => Some("笑眼"),
        23 => Some("冷"),
        24 => Some("太开心"),
        25 => Some("滑稽"),
        26 => Some("勉强"),
        27 => Some("狂汗"),
        28 => Some("乖"),
        29 => Some("睡觉"),
        30 => Some("惊哭"),
        31 => Some("升起"),
        32 => Some("惊讶"),
        33 => Some("喷"),
        34 => Some("爱心"),
        35 => Some("心碎"),
        36 => Some("玫瑰"),
        37 => Some("礼物"),
        38 => Some("彩虹"),
        39 => Some("星星月亮"),
        40 => Some("太阳"),
        41 => Some("钱币"),
        42 => Some("灯泡"),
        43 => Some("茶杯"),
        44 => Some("蛋糕"),
        45 => Some("音乐"),
        46 => Some("haha"),
        47 => Some("胜利"),
        48 => Some("大拇指"),
        49 => Some("弱"),
        50 => Some("OK"),
        61 => Some("沙发"),
        62 => Some("手纸"),
        63 => Some("香蕉"),
        64 => Some("便便"),
        65 => Some("药丸"),
        66 => Some("红领巾"),
        67 => Some("捂嘴笑"),
        68 => Some("你懂的"),
        69 => Some("鄙视你"),
        70 => Some("耶"),
        89 => Some("噗"),
        90 => Some("小乖"),
        91 => Some("哼"),
        92 => Some("呵呵哒"),
        93 => Some("笑尿"),
        94 => Some("吐血"),
        95 => Some("惊恐"),
        96 => Some("吃瓜"),
        97 => Some("狗头"),
        98 => Some("微笑"),
        99 => Some("委屈巴巴"),
        _ => None,
    }
}

pub(super) fn emoticon_name_from_code(code: &str) -> Option<&'static str> {
    let trimmed = code.trim();
    if trimmed == "image_emoticon" {
        return Some("呵呵");
    }
    let suffix = trimmed.strip_prefix("image_emoticon")?;
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let idx: u32 = suffix.parse().ok()?;
    emoticon_name_by_index(idx)
}

pub(super) const TIEBA_VIDEO_URL_PREFIXES: &[&str] = &[
    "tb-video.bdstatic.com/",
    "tieba.baidu.com/mo/q/movideo/",
    "m.tieba.com/mo/q/movideo/",
    "v.tieba.baidu.com/",
    "vdn.baidu.com/",
];

pub(super) fn is_tieba_video_url(s: &str) -> bool {
    const NEEDLES: &[&[u8]] = &[
        b"tb-video.bdstatic.com",
        b"tieba.baidu.com/mo/q/movideo/",
        b"m.tieba.com/mo/q/movideo/",
        b"v.tieba.baidu.com/",
        b"vdn.baidu.com/",
    ];
    let bytes = s.as_bytes();
    NEEDLES.iter().any(|needle| {
        bytes.len() >= needle.len()
            && bytes
                .windows(needle.len())
                .any(|w| w.eq_ignore_ascii_case(needle))
    })
}

pub(super) fn is_ascii_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub(super) fn is_video_url_terminator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']')
}

pub(super) fn replace_tieba_video_urls(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some((pos, scheme_len)) = find_http_scheme_prefix(rest) {
        let after_pos = pos + scheme_len;
        let (Some(before), Some(after_scheme)) = (rest.get(..pos), rest.get(after_pos..)) else {
            break;
        };
        let is_video_host = TIEBA_VIDEO_URL_PREFIXES
            .iter()
            .any(|prefix| starts_with_ascii_ignore_case(after_scheme, prefix));
        if is_video_host {
            out.push_str(before);
            out.push_str("[视频]");
            let end_offset = after_scheme
                .find(is_video_url_terminator)
                .unwrap_or(after_scheme.len());
            rest = after_scheme.get(end_offset..).unwrap_or("");
        } else {
            out.push_str(rest.get(..after_pos).unwrap_or(""));
            rest = after_scheme;
        }
    }
    out.push_str(rest);
    out
}

pub(super) fn replace_emoticon_codes(s: &str) -> String {
    const PREFIX: &str = "image_emoticon";
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut last = 0usize;
    let mut just_replaced = false;
    while i + PREFIX.len() <= bytes.len() {
        if bytes[i..i + PREFIX.len()].eq_ignore_ascii_case(PREFIX.as_bytes()) {
            let preceded_by_word = !just_replaced && i > 0 && is_ascii_word(bytes[i - 1]);
            if !preceded_by_word {
                let mut end = i + PREFIX.len();
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                let followed_by_next_emoticon = bytes[end..].len() >= PREFIX.len()
                    && bytes[end..end + PREFIX.len()].eq_ignore_ascii_case(PREFIX.as_bytes());
                let followed_by_word =
                    !followed_by_next_emoticon && end < bytes.len() && is_ascii_word(bytes[end]);
                if !followed_by_word {
                    let token = &s[i..end];
                    // `emoticon_name_from_code` handles lowercase; normalize ASCII case if needed
                    let label = if token.bytes().all(|b| !b.is_ascii_uppercase()) {
                        emoticon_name_from_code(token).unwrap_or("表情")
                    } else {
                        let lower = token.to_ascii_lowercase();
                        emoticon_name_from_code(&lower).unwrap_or("表情")
                    };
                    // 若已被方括号包裹（`[image_emoticon1]`），吞掉外层括号避免产生 `[[呵呵]]`
                    let wrapped_in_brackets =
                        i > last && bytes[i - 1] == b'[' && bytes.get(end) == Some(&b']');
                    let slice_end = if wrapped_in_brackets { i - 1 } else { i };
                    let next_pos = if wrapped_in_brackets { end + 1 } else { end };
                    out.push_str(&s[last..slice_end]);
                    out.push('[');
                    out.push_str(label);
                    out.push(']');
                    last = next_pos;
                    i = next_pos;
                    just_replaced = true;
                    continue;
                }
            }
        }
        just_replaced = false;
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

pub(super) fn sanitize_inline_tokens(s: &str) -> String {
    let has_upload = s.contains("(_");
    let has_emo = s.len() >= 14
        && s.as_bytes()
            .windows(14)
            .any(|w| w.eq_ignore_ascii_case(b"image_emoticon"));
    let has_vid = is_tieba_video_url(s);
    if !has_upload && !has_emo && !has_vid {
        return s.to_string();
    }
    let mut out = if has_upload {
        strip_upload_placeholders(s)
    } else {
        s.to_string()
    };
    if has_vid {
        out = replace_tieba_video_urls(&out);
    }
    if has_emo {
        out = replace_emoticon_codes(&out);
    }
    out
}

pub(super) fn push_image_dedup(images: &mut Vec<MediaItem>, item: MediaItem) {
    let exists = images
        .iter()
        .any(|m| m.origin_url == item.origin_url || m.thumb_url == item.thumb_url);
    if !exists {
        images.push(item);
    }
}

pub(super) fn best_url(urls: [&String; 4]) -> String {
    urls.into_iter()
        .find(|s| !s.is_empty())
        .cloned()
        .unwrap_or_default()
}

pub(super) fn is_video_stream_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("/mo/q/movideo/page") {
        return false;
    }
    let path_part = lower.split('?').next().unwrap_or(&lower);
    path_part.ends_with(".mp4")
        || path_part.ends_with(".m3u8")
        || lower.contains(".mp4?")
        || lower.contains(".m3u8?")
        || lower.contains("tb-video.bdstatic.com/")
        || lower.contains("vdn.baidu.com/")
        || lower.contains("v.tieba.baidu.com/")
}

pub(super) fn push_video_dedup(videos: &mut Vec<VideoMedia>, item: VideoMedia) {
    if item.url.is_empty() {
        return;
    }
    if let Some(existing) = videos.iter_mut().find(|v| v.url == item.url) {
        if existing.cover_url.is_empty() && !item.cover_url.is_empty() {
            existing.cover_url = item.cover_url;
        }
        if existing.duration.is_none() {
            existing.duration = item.duration;
        }
        if existing.width.is_none() {
            existing.width = item.width;
        }
        if existing.height.is_none() {
            existing.height = item.height;
        }
        return;
    }
    videos.push(item);
}

/// 将 protobuf `VideoInfo` 转为领域 `VideoMedia`。
pub fn video_info_to_media(info: &w::VideoInfo) -> Option<VideoMedia> {
    let url = info.video_url.as_deref().unwrap_or_default().trim();
    if url.is_empty() {
        return None;
    }
    let cover_url = info
        .thumbnail_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            info.frame_thumbnail_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default()
        .to_string();
    Some(VideoMedia {
        url: url.to_string(),
        cover_url,
        duration: info.video_duration.filter(|&d| d > 0),
        width: info.video_width.filter(|&w| w > 0),
        height: info.video_height.filter(|&h| h > 0),
    })
}

/// 兼容 HTTP JSON 版接口里的 `video_info` 对象提取。
#[allow(dead_code)]
pub fn video_from_json(v: &Value) -> Option<VideoMedia> {
    let obj = v.get("video_info").filter(|x| x.is_object()).unwrap_or(v);
    let url = string(&obj["video_url"]).trim().to_string();
    if url.is_empty() {
        return None;
    }
    let duration = num(&obj["video_duration"]).max(0) as u32;
    let width = num(&obj["video_width"]).max(0) as u32;
    let height = num(&obj["video_height"]).max(0) as u32;
    Some(VideoMedia {
        url,
        cover_url: string(&obj["thumbnail_url"]).trim().to_string(),
        duration: (duration > 0).then_some(duration),
        width: (width > 0).then_some(width),
        height: (height > 0).then_some(height),
    })
}

/// 将主帖 `video_info` 合并到 1 楼，去重并清理重复封面图和孤立 `[视频]` 占位。
pub fn merge_thread_video_into_first_post(first: &mut PostItem, video: &VideoMedia) {
    if video.url.trim().is_empty() {
        return;
    }
    push_video_dedup(&mut first.videos, video.clone());
    if !video.cover_url.is_empty() {
        first
            .images
            .retain(|m| m.origin_url != video.cover_url && m.thumb_url != video.cover_url);
    }
    if first.content.trim() == "[视频]" {
        first.content.clear();
    } else if first.content.contains("[视频]") {
        first.content = first.content.replace("[视频]", "").trim().to_string();
    }
}

fn is_tieba_site_link(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    scheme.eq_ignore_ascii_case("tiebaprime")
        || host.ends_with("tieba.baidu.com")
        || matches!(
            host,
            "tiebac.baidu.com" | "tieba.com" | "www.tieba.com" | "m.tieba.com"
        )
}

pub(super) fn content(parts: &[w::Fragment]) -> (String, Vec<MediaItem>, Vec<VideoMedia>) {
    let mut text = String::new();
    let mut images = Vec::new();
    let mut videos = Vec::new();
    for p in parts {
        match p.kind {
            // 表情片段：优先使用上游中文名 `c`，缺失时查内置常用表，兜底 `[表情]`
            2 => {
                let c_trim = p.c.trim();
                let c_clean = c_trim
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(c_trim);
                let label = if !c_clean.is_empty() {
                    c_clean
                } else {
                    emoticon_name_from_code(&p.text).unwrap_or("表情")
                };
                text.push('[');
                text.push_str(label);
                text.push(']');
            }
            // 图片片段
            3 => {
                let origin_url = best_url([&p.origin_src, &p.big_cdn_src, &p.cdn_src, &p.src]);
                if !origin_url.is_empty() {
                    images.push(MediaItem {
                        thumb_url: best_url([&p.cdn_src, &p.src, &p.big_cdn_src, &p.origin_src]),
                        origin_url,
                        width: (p.width > 0).then_some(p.width),
                        height: (p.height > 0).then_some(p.height),
                    });
                }
            }
            // 视频片段：优先提取真实视频流地址入 videos，不重复塞封面图或孤立 `[视频]`
            5 => {
                let cover_url = best_url([&p.origin_src, &p.big_cdn_src, &p.cdn_src, &p.src]);
                let stream_url = if is_video_stream_url(&p.link) {
                    p.link.trim().to_string()
                } else if is_video_stream_url(&p.src) {
                    p.src.trim().to_string()
                } else {
                    String::new()
                };
                if !stream_url.is_empty() {
                    push_video_dedup(
                        &mut videos,
                        VideoMedia {
                            url: stream_url,
                            cover_url,
                            duration: None,
                            width: (p.width > 0).then_some(p.width),
                            height: (p.height > 0).then_some(p.height),
                        },
                    );
                } else {
                    if !cover_url.is_empty() {
                        push_image_dedup(
                            &mut images,
                            MediaItem {
                                thumb_url: best_url([
                                    &p.cdn_src,
                                    &p.src,
                                    &p.big_cdn_src,
                                    &p.origin_src,
                                ]),
                                origin_url: cover_url,
                                width: (p.width > 0).then_some(p.width),
                                height: (p.height > 0).then_some(p.height),
                            },
                        );
                    }
                    text.push_str("[视频]");
                }
            }
            _ => {
                if !p.link.is_empty() {
                    let unwrapped = unwrap_tieba_redirect_url(&p.link);
                    let safe_url = sanitize_inline_tokens(&unwrapped);
                    let label = sanitize_inline_tokens(p.text.trim());
                    if !label.is_empty() && label != safe_url {
                        // 站内链接的标题前插不可见分隔符，前端据此把标题渲染成蓝字链接
                        if is_tieba_site_link(&safe_url) {
                            text.push('\u{2063}');
                        }
                        text.push_str(&label);
                        text.push_str(" (");
                        text.push_str(&safe_url);
                        text.push(')');
                    } else {
                        text.push_str(&safe_url);
                    }
                } else if p.kind == 4 {
                    // `@` 提及分片：保留显示名或携带 uid / portrait 回退，避免静默丢弃。
                    let raw_label = sanitize_inline_tokens(p.text.trim());
                    if !raw_label.is_empty() {
                        if !raw_label.starts_with('@') {
                            text.push('@');
                        }
                        text.push_str(&raw_label);
                    } else if p.uid > 0 {
                        text.push_str(&format!("@用户({})", p.uid));
                    } else {
                        let portrait = clean(&p.portrait);
                        if !portrait.is_empty() {
                            text.push_str(&format!("@{portrait}"));
                        }
                    }
                } else if p.kind == 10 {
                    // 语音分片
                    let label = sanitize_inline_tokens(p.text.trim());
                    if label.is_empty() {
                        text.push_str("[语音]");
                    } else {
                        text.push_str(&format!("[语音 {label}]"));
                    }
                } else if p.kind == 20 {
                    // 大表情 / 动态贴纸分片
                    let label = sanitize_inline_tokens(if !p.text.trim().is_empty() {
                        p.text.trim()
                    } else {
                        p.c.trim()
                    });
                    if label.is_empty() {
                        text.push_str("[大表情]");
                    } else {
                        text.push_str(&format!("[表情:{label}]"));
                    }
                } else if matches!(p.kind, 18 | 21 | 22 | 35 | 36 | 37) {
                    // 话题 / 转发 / 小程序卡片等富媒体分片
                    let label = sanitize_inline_tokens(if !p.text.trim().is_empty() {
                        p.text.trim()
                    } else {
                        p.c.trim()
                    });
                    if label.is_empty() {
                        text.push_str("[卡片]");
                    } else {
                        text.push_str(&label);
                    }
                } else if p.text.contains("/mo/q/checkurl?") {
                    let unwrapped = unwrap_tieba_redirect_url(&p.text);
                    text.push_str(&sanitize_inline_tokens(&unwrapped));
                } else {
                    text.push_str(&sanitize_inline_tokens(&p.text));
                }
            }
        }
    }
    (text, images, videos)
}

pub fn thread(t: &w::Thread, fid: i64, fname: &str, users: &[w::User]) -> Option<ThreadSummary> {
    if t.is_ad != 0 || t.is_livepost != 0 || t.ala_info.is_some() || t.id <= 0 {
        return None;
    }
    if t.fid > 0 && fid > 0 && t.fid != fid {
        return None;
    }
    if !t.fname.trim().is_empty() && !fname.trim().is_empty() {
        let tf = t.fname.trim().trim_end_matches('吧').to_lowercase();
        let ff = fname.trim().trim_end_matches('吧').to_lowercase();
        if tf != ff {
            return None;
        }
    }
    let (mut snippet, mut images, videos) = content(&t.first_post_content);
    if images.is_empty() {
        let cover = t
            .video_info
            .as_ref()
            .and_then(|vi| {
                vi.thumbnail_url
                    .as_deref()
                    .and_then(normalize_movideo_thumbnail)
                    .or_else(|| {
                        vi.frame_thumbnail_url
                            .as_deref()
                            .and_then(normalize_movideo_thumbnail)
                    })
            })
            .or_else(|| {
                videos
                    .iter()
                    .find_map(|v| normalize_movideo_thumbnail(&v.cover_url))
            })
            .or_else(|| extract_movideo_cover_from_fragments(&t.first_post_content));
        if let Some(cover_url) = cover {
            images.push(MediaItem {
                thumb_url: cover_url.clone(),
                origin_url: cover_url,
                width: None,
                height: None,
            });
        }
    }
    if snippet.trim() == "[视频]" && !images.is_empty() {
        snippet.clear();
    }
    let mut badges = Vec::new();
    if !videos.is_empty()
        || t.video_info
            .as_ref()
            .is_some_and(|v| v.video_url.as_deref().is_some_and(|u| !u.trim().is_empty()))
    {
        badges.push(ContentBadge {
            label: "视频".into(),
            tone: "info".into(),
            source: "status".into(),
        });
    }
    Some(ThreadSummary {
        tid: t.id,
        fid,
        fname: fname.into(),
        title: t.title.clone(),
        snippet,
        images,
        author: author(t.author_id, t.author.as_ref(), users),
        reply_num: t.reply_num.into(),
        view_num: t.view_num.into(),
        agree_num: t.agree.as_ref().map(|a| a.agree_num).unwrap_or(0),
        create_time: t.create_time.into(),
        last_time: t.last_time_int.into(),
        is_top: t.is_top != 0,
        is_good: t.is_good != 0,
        is_ad: false,
        badges,
        display_mode: DisplayMode::Normal,
    })
}

/// 解析 `/c/f/frs/generalTabList` 签名表单 JSON 响应。
/// 返回 `(items, has_more, first_post_ids)`。
pub fn general_tab_threads(
    v: &Value,
    fid: i64,
    fname: &str,
) -> (Vec<ThreadSummary>, bool, Vec<(i64, i64)>) {
    let list = match v.get("general_list").and_then(Value::as_array) {
        Some(arr) => arr.as_slice(),
        None => return (Vec::new(), false, Vec::new()),
    };
    let mut user_map = std::collections::HashMap::<i64, &Value>::new();
    if let Some(users) = v.get("user_list").and_then(Value::as_array) {
        for u in users {
            let uid = num(&u["id"]);
            if uid > 0 {
                user_map.insert(uid, u);
            }
        }
    }
    let norm_target = fname.trim().trim_end_matches('吧').to_lowercase();
    let mut items = Vec::with_capacity(list.len());
    let mut first_post_ids = Vec::new();
    for t in list {
        if !t.is_object() {
            continue;
        }
        if num(&t["is_tiebaplus_ad"]) == 1
            || num(&t["is_ad"]) == 1
            || num(&t["is_livepost"]) == 1
            || num(&t["is_deleted"]) == 1
            || num(&t["ala_info"]["live_status"]) > 0
            || num(&t["ala_info"]["live_id"]) > 0
        {
            continue;
        }
        let tid = num(&t["tid"]).max(num(&t["id"]));
        if tid <= 0 {
            continue;
        }
        let tfid = num(&t["fid"]);
        if tfid > 0 && fid > 0 && tfid != fid {
            continue;
        }
        let tfname = string(&t["fname"]);
        if !tfname.trim().is_empty()
            && !norm_target.is_empty()
            && tfname.trim().trim_end_matches('吧').to_lowercase() != norm_target
        {
            continue;
        }
        let first_pid = num(&t["first_post_id"]);
        if first_pid > 0 {
            first_post_ids.push((tid, first_pid));
        }
        let author_val = if t.get("author").is_some_and(Value::is_object) {
            &t["author"]
        } else {
            let author_id = num(&t["author_id"]);
            user_map.get(&author_id).copied().unwrap_or(&Value::Null)
        };
        let uid = num(&author_val["id"]).max(num(&t["author_id"]));
        let portrait = clean_portrait(&string(&author_val["portrait"]));
        let user_name = clean_user_name(&string(&author_val["name"]));
        let nick_name = {
            let ns = clean(&string(&author_val["name_show"]));
            if !ns.is_empty() && !is_visually_blank_name(&ns) {
                ns
            } else if !user_name.is_empty() {
                user_name.clone()
            } else {
                String::new()
            }
        };
        let author = AuthorBrief {
            user_id: uid,
            tieba_uid: string(&author_val["tieba_uid"]).parse().unwrap_or_default(),
            portrait: portrait.clone(),
            user_name,
            nick_name,
            avatar_url: avatar(&portrait),
            level: num(&author_val["level_id"]).clamp(0, u32::MAX as i64) as u32,
            is_bawu: num(&author_val["is_bawu"]) != 0,
            ip_location: string(&author_val["ip_address"]),
            local_note: None,
        };
        let raw_excerpt = extract_raw_feed_excerpt(t);
        let snippet = clean_feed_excerpt(&raw_excerpt);
        let mut images = Vec::with_capacity(9);
        if let Some(media) = t.get("media").and_then(Value::as_array) {
            for m in media {
                let thumb = [
                    string(&m["src_pic"]),
                    string(&m["small_pic"]),
                    string(&m["big_pic"]),
                    string(&m["origin_pic"]),
                ]
                .into_iter()
                .map(|s| s.trim().to_string())
                .find(|s| s.starts_with("https://") || s.starts_with("http://"));
                let origin = [
                    string(&m["origin_pic"]),
                    string(&m["big_pic"]),
                    string(&m["src_pic"]),
                ]
                .into_iter()
                .map(|s| s.trim().to_string())
                .find(|s| s.starts_with("https://") || s.starts_with("http://"))
                .or_else(|| thumb.clone());
                if let (Some(thumb_url), Some(origin_url)) = (thumb, origin)
                    && !images.iter().any(|im: &MediaItem| im.origin_url == origin_url)
                {
                    let w = num(&m["width"]);
                    let h = num(&m["height"]);
                    images.push(MediaItem {
                        thumb_url,
                        origin_url,
                        width: (w > 0).then_some(w as u32),
                        height: (h > 0).then_some(h as u32),
                    });
                }
            }
        }
        if images.is_empty() {
            let cover = video_from_json(&t["video_info"])
                .and_then(|vi| normalize_movideo_thumbnail(&vi.cover_url));
            if let Some(cover_url) = cover {
                images.push(MediaItem {
                    thumb_url: cover_url.clone(),
                    origin_url: cover_url,
                    width: None,
                    height: None,
                });
            }
        }
        let mut badges = Vec::new();
        let has_video = !string(&t["video_info"]["video_url"]).is_empty()
            || !string(&t["video_info"]["thumbnail_url"]).is_empty()
            || !string(&t["video_url"]).is_empty();
        if has_video {
            badges.push(ContentBadge {
                label: "视频".into(),
                tone: "info".into(),
                source: "status".into(),
            });
        }
        let is_vote = num(&t["is_vote"]) != 0
            || t.get("vote_info")
                .is_some_and(|v| v.as_object().is_some_and(|m| !m.is_empty()));
        if is_vote {
            badges.push(ContentBadge {
                label: "投票".into(),
                tone: "warning".into(),
                source: "status".into(),
            });
        }
        let is_repost = num(&t["is_share_thread"]) != 0
            || num(&t["is_repost"]) != 0
            || t.get("share_origin").is_some_and(Value::is_object);
        if is_repost {
            badges.push(ContentBadge {
                label: "转发".into(),
                tone: "neutral".into(),
                source: "status".into(),
            });
        }
        let title = string(&t["title"]).trim().to_string();
        items.push(ThreadSummary {
            tid,
            fid,
            fname: fname.into(),
            title,
            snippet,
            images,
            author,
            reply_num: num(&t["reply_num"]).max(0),
            view_num: num(&t["view_num"]).max(0),
            agree_num: num(&t["agree"]["agree_num"]).max(num(&t["agree_num"])).max(0),
            create_time: num(&t["create_time"]).max(0),
            last_time: num(&t["last_time_int"]).max(0),
            is_top: num(&t["is_top"]) != 0,
            is_good: num(&t["is_good"]) != 0,
            is_ad: false,
            badges,
            display_mode: DisplayMode::Normal,
        });
    }
    let has_more = num(&v["has_more"]) != 0 || string(&v["has_more"]) == "1";
    (items, has_more, first_post_ids)
}

pub fn comment(c: &w::Comment, tid: i64, pid: i64, users: &[w::User]) -> CommentItem {
    let reply = c
        .content
        .get(1)
        .filter(|f| f.uid > 0 && c.content[0].text.trim().starts_with("回复"));
    let target = reply.and_then(|r| users.iter().find(|u| u.id == r.uid));
    CommentItem {
        cid: c.id,
        tid,
        pid,
        author: author(c.author_id, c.author.as_ref(), users),
        content: content(&c.content).0,
        create_time: c.time.into(),
        reply_to_portrait: target
            .map(|u| clean(&u.portrait))
            .or_else(|| reply.map(|r| clean(&r.portrait)).filter(|s| !s.is_empty())),
        reply_to_name: reply.map(|r| r.text.trim_start_matches('@').into()),
        badges: vec![],
    }
}

pub fn post(p: &w::Post, t: &ThreadSummary, users: &[w::User]) -> PostItem {
    let (content, images, videos) = content(&p.content);
    let author = author(p.author_id, p.author.as_ref(), users);
    let comments: Vec<_> = p
        .sub_post_list
        .as_ref()
        .map(|s| s.sub_post_list.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|c| comment(c, t.tid, p.id, users))
        .collect();
    PostItem {
        pid: p.id,
        tid: t.tid,
        fid: t.fid,
        floor: p.floor.into(),
        is_thread_author: author.user_id > 0 && author.user_id == t.author.user_id,
        author,
        content,
        images,
        videos,
        create_time: p.time.into(),
        agree_num: p.agree.as_ref().map(|a| a.agree_num).unwrap_or(0),
        sub_comment_num: i64::from(p.sub_post_number).max(comments.len() as i64),
        comments,
        badges: vec![],
        display_mode: DisplayMode::Normal,
    }
}

