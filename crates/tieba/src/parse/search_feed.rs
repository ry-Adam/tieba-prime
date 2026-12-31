use super::*;

/// 解析 `/c/s/searchpost` 通用吧内/全站帖子检索响应。
pub fn search_posts(
    v: &Value,
    page: u32,
    rn: u32,
    fallback_fname: Option<&str>,
) -> Result<ForumSearchPage> {
    let list = match v.get("post_list") {
        Some(Value::Array(list)) => list.as_slice(),
        Some(Value::Null) | Some(Value::String(_)) => &[],
        None if v.is_object() => &[],
        _ => return Err(TiebaError::Protocol("搜索结果列表")),
    };
    let mut items = Vec::with_capacity(list.len());
    for row in list {
        let tid = num(&row["tid"]).max(num(&row["thread_id"])).max(0);
        if tid == 0 {
            continue;
        }
        let pid = num(&row["pid"]).max(num(&row["post_id"])).max(0);
        let raw_cid = num(&row["cid"]).max(num(&row["comment_id"]));
        let cid = (raw_cid > 0 && raw_cid != pid).then_some(raw_cid);
        let fid = num(&row["fid"]).max(num(&row["forum_id"])).max(0);
        let fname = {
            let s = extract_forum_name_json(row);
            if !s.is_empty() {
                s
            } else {
                fallback_fname.unwrap_or_default().to_string()
            }
        };
        let author = &row["author"];
        let author_name = ["name_show", "nick_name", "name"]
            .iter()
            .map(|k| string(&author[k]))
            .find(|s| !s.is_empty())
            .unwrap_or_else(|| string(&row["user_name"]));
        let author_portrait = [
            &author["portrait"],
            &row["user"]["portrait"],
            &row["portrait"],
            &row["author_portrait"],
        ]
        .iter()
        .map(|val| clean(&string(val)))
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        let is_floor = num(&row["is_floor"]) != 0;
        let is_reply = num(&row["is_replay"]) != 0 || num(&row["is_reply"]) != 0;
        items.push(ForumSearchPostItem {
            tid,
            pid,
            cid,
            fid,
            fname,
            title: strip_html_tags(&string(&row["title"])),
            content: strip_html_tags(&string(&row["content"])),
            author_name,
            author_portrait,
            is_floor,
            is_reply,
            create_time: num(&row["time"]).max(0),
        });
    }
    let page_obj = &v["page"];
    let min_page_size = rn.max(1) as usize;
    let raw_total = if page_obj.is_object() {
        num(&page_obj["total_num"])
            .max(num(&page_obj["total_count"]))
            .max(0)
    } else {
        items.len() as i64
    };
    // 百度检索偶发返回 `100000000` 之类的虚高占位总数，超过阈值视为无效总数并回退实际数量。
    const MAX_PLAUSIBLE_SEARCH_TOTAL: i64 = 10_000_000;
    let has_plausible_total = raw_total > 0 && raw_total < MAX_PLAUSIBLE_SEARCH_TOTAL;
    let has_more = if items.is_empty() {
        false
    } else if page_obj.is_object() {
        if page_obj.get("has_more").is_some() {
            num(&page_obj["has_more"]) != 0
        } else if page_obj.get("total_page").is_some() {
            let total_page = num(&page_obj["total_page"]);
            if total_page > 0 && total_page < MAX_PLAUSIBLE_SEARCH_TOTAL {
                total_page > i64::from(page)
            } else {
                items.len() >= min_page_size
            }
        } else {
            items.len() >= min_page_size
        }
    } else {
        items.len() >= min_page_size
    };
    let total_num = if page_obj.is_object() && has_plausible_total {
        raw_total.min(i64::from(u32::MAX)) as u32
    } else {
        items.len() as u32
    };
    Ok(ForumSearchPage {
        items,
        page,
        has_more,
        total_num,
    })
}

/// 规范化视频封面缩略图参数：若已是 URL 则保留，若是纯哈希串则拼装贴吧图片地址。
pub(super) fn normalize_movideo_thumbnail(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if starts_with_ascii_ignore_case(trimmed, "http://")
        || starts_with_ascii_ignore_case(trimmed, "https://")
    {
        return Some(trimmed.to_string());
    }
    let clean_hash = trimmed.trim_matches(|c| matches!(c, '"' | '\'' | ' ' | '\t' | '\r' | '\n'));
    if clean_hash.is_empty()
        || !clean_hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
    {
        return None;
    }
    let lower = clean_hash.to_ascii_lowercase();
    if lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".webp")
    {
        Some(format!(
            "https://tiebapic.baidu.com/forum/pic/item/{clean_hash}"
        ))
    } else {
        Some(format!(
            "https://tiebapic.baidu.com/forum/pic/item/{clean_hash}.jpg"
        ))
    }
}

/// 从包含 `movideo/page?...thumbnail=...` 的文本中提取封面图 URL。
pub(super) fn extract_movideo_cover_from_text(raw: &str) -> Option<String> {
    let unwrapped = unwrap_tieba_redirect_url(raw);
    let candidates = if unwrapped != raw {
        vec![unwrapped.as_str(), raw]
    } else {
        vec![raw]
    };
    for text in candidates {
        let mut rest = text;
        while let Some((pos, scheme_len)) = find_http_scheme_prefix(rest) {
            let after_pos = pos + scheme_len;
            let Some(after_scheme) = rest.get(after_pos..) else {
                break;
            };
            let end_offset = after_scheme
                .find(is_video_url_terminator)
                .unwrap_or(after_scheme.len());
            let url_slice = rest.get(pos..after_pos + end_offset).unwrap_or("");
            if url_slice.to_ascii_lowercase().contains("movideo/page") {
                let normalized_url = url_slice.replace("&amp;", "&");
                if let Ok(parsed) = url::Url::parse(&normalized_url) {
                    for (k, v) in parsed.query_pairs() {
                        if k.eq_ignore_ascii_case("thumbnail") {
                            let val = v.trim();
                            let decoded = if starts_with_ascii_ignore_case(val, "http%3a%2f")
                                || starts_with_ascii_ignore_case(val, "https%3a%2f")
                            {
                                url::form_urlencoded::parse(format!("v={val}").as_bytes())
                                    .next()
                                    .map(|(_, d)| d.into_owned())
                                    .unwrap_or_else(|| val.to_string())
                            } else {
                                val.to_string()
                            };
                            if let Some(cover) = normalize_movideo_thumbnail(&decoded) {
                                return Some(cover);
                            }
                        }
                    }
                }
            }
            rest = after_scheme.get(end_offset..).unwrap_or("");
        }
    }
    None
}

pub(super) fn extract_movideo_cover_from_fragments(parts: &[w::Fragment]) -> Option<String> {
    for p in parts {
        if !p.link.is_empty()
            && let Some(cover) = extract_movideo_cover_from_text(&p.link)
        {
            return Some(cover);
        }
        if !p.text.is_empty()
            && let Some(cover) = extract_movideo_cover_from_text(&p.text)
        {
            return Some(cover);
        }
    }
    None
}

pub(super) fn extract_movideo_cover_from_json_parts(t: &Value) -> Option<String> {
    for field in ["first_post_content", "rich_abstract", "abstract"] {
        let Some(val) = t.get(field) else {
            continue;
        };
        match val {
            Value::String(s) => {
                if let Some(cover) = extract_movideo_cover_from_text(s) {
                    return Some(cover);
                }
            }
            Value::Array(arr) => {
                for p in arr {
                    for key in ["link", "text"] {
                        let s = string(&p[key]);
                        if !s.is_empty()
                            && let Some(cover) = extract_movideo_cover_from_text(&s)
                        {
                            return Some(cover);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// 提取 JSON 片段列表（`first_post_content` / `rich_abstract` / `abstract`）中的原始文本（未清洗视频 URL）。
pub(super) fn extract_raw_feed_excerpt(t: &Value) -> String {
    fn from_value(v: &Value) -> String {
        match v {
            Value::String(s) => s.clone(),
            Value::Array(parts) => {
                let mut buf = String::new();
                for p in parts {
                    // 优先识别表情片段（type == 2），避免 Baidu 返回
                    // `{ "type": 2, "text": "image_emoticon", "c": "呵呵" }` 时误取裸 text
                    if p.get("type").is_some_and(|ty| num(ty) == 2) {
                        let c_raw = string(&p["c"]);
                        let c_trim = c_raw.trim();
                        let c_clean = c_trim
                            .strip_prefix('[')
                            .and_then(|s| s.strip_suffix(']'))
                            .unwrap_or(c_trim);
                        let label = if !c_clean.is_empty() {
                            c_clean
                        } else {
                            let code = string(&p["text"]);
                            emoticon_name_from_code(&code).unwrap_or("表情")
                        };
                        buf.push('[');
                        buf.push_str(label);
                        buf.push(']');
                    } else if let Some(txt) = p.get("text").and_then(Value::as_str) {
                        buf.push_str(txt);
                    } else if let Some(s) = p.as_str() {
                        buf.push_str(s);
                    }
                }
                buf
            }
            _ => String::new(),
        }
    }

    [
        t.get("first_post_content"),
        t.get("rich_abstract"),
        t.get("abstract"),
    ]
    .into_iter()
    .flatten()
    .map(from_value)
    .find(|s| !s.trim().is_empty())
    .unwrap_or_default()
}

pub(super) fn clean_feed_excerpt(raw: &str) -> String {
    let stripped = strip_upload_placeholders(raw);
    let cleaned = replace_emoticon_codes(&replace_tieba_video_urls(&stripped));
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for ch in collapsed.chars().take(160) {
        out.push(ch);
    }
    out
}

/// 推荐流卡片上的热点话题角标：`(话题编号, 名称, 排名, 标签)`。
pub(super) fn feed_hot_topic(t: &Value) -> (i64, String, u32, String) {
    for key in ["hot_topic", "topic_info", "topic", "agree_info"] {
        let node = match &t[key] {
            Value::Array(list) => list.first().unwrap_or(&Value::Null),
            other => other,
        };
        if !node.is_object() {
            continue;
        }
        // `agree_info` 主要承载点赞数据，只认明确的话题字段，避免误取其他编号与名称
        let strict = key == "agree_info";
        let null = &Value::Null;
        let name = first_text(&[&node["topic_name"], if strict { null } else { &node["name"] }]);
        if name.is_empty() {
            continue;
        }
        let id = num(&node["topic_id"])
            .max(if strict { 0 } else { num(&node["id"]) })
            .max(0);
        let rank = first_count(&[
            &node["topic_rank"],
            &node["idx_num"],
            if strict { null } else { &node["rank"] },
        ]);
        let tag = [&node["topic_tag"], &node["tag"], &node["tag_name"]]
            .into_iter()
            .map(hot_topic_tag)
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        return (
            id,
            strip_html_tags(&name),
            u32::try_from(rank).unwrap_or(0),
            tag,
        );
    }
    (0, String::new(), 0, String::new())
}

/// 官方热点标签：数值 1 为新上榜、2 为热议，文字标签原样保留。
pub(super) fn hot_topic_tag(v: &Value) -> String {
    let raw = string(v).trim().to_string();
    match raw.as_str() {
        "1" => "最新上榜".to_string(),
        "2" => "热议".to_string(),
        s if s.parse::<i64>().is_ok() => String::new(),
        _ => raw,
    }
}

pub(super) fn hot_topic_item(row: &Value) -> Option<HotTopicItem> {
    let topic_name = strip_html_tags(&first_text(&[&row["topic_name"], &row["name"]]));
    if topic_name.is_empty() {
        return None;
    }
    let discuss_num = first_count(&[&row["discuss_num"], &row["real_discuss_num"]]);
    let heat_score = first_count(&[&row["heat_score"], &row["hot_value"]]);
    Some(HotTopicItem {
        topic_id: num(&row["topic_id"]).max(num(&row["id"])).max(0),
        topic_name,
        topic_desc: strip_html_tags(&first_text(&[
            &row["topic_desc"],
            &row["abstract"],
            &row["desc"],
        ])),
        rank: u32::try_from(first_count(&[&row["idx_num"], &row["rank"]])).unwrap_or(0),
        discuss_num,
        heat_score: if heat_score > 0 { heat_score } else { discuss_num },
        tag: hot_topic_tag(&row["tag"]),
        cover_url: ["topic_pic", "topic_image", "pc_hpic", "topic_avatar"]
            .into_iter()
            .map(|key| string(&row[key]).trim().to_string())
            .find(|s| s.starts_with("https://") || s.starts_with("http://"))
            .unwrap_or_default(),
        forum_name: first_text(&[&row["forum_name"], &row["fname"]]),
        fid: num(&row["forum_id"]).max(num(&row["fid"])).max(0),
    })
}

/// 解析贴吧热点榜，按排名升序返回前 30 条。
pub fn hot_topics(v: &Value) -> Vec<HotTopicItem> {
    let data = v.get("data").filter(|d| d.is_object()).unwrap_or(v);
    let rows = [&data["bang_topic"]["topic_list"], &data["topic_list"]]
        .into_iter()
        .filter_map(Value::as_array)
        .find(|list| !list.is_empty());
    let mut items: Vec<HotTopicItem> = rows
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(idx, row)| {
            let mut item = hot_topic_item(row)?;
            if item.rank == 0 {
                item.rank = idx as u32 + 1;
            }
            Some(item)
        })
        .collect();
    items.sort_by_key(|t| t.rank);
    items.truncate(30);
    items
}

/// 话题详情接口能直接给出的内容；缺失部分由调用方用搜索结果补齐。
#[derive(Default)]
pub struct HotTopicParts {
    pub topic: Option<HotTopicItem>,
    pub threads: Vec<PersonalizedFeedItem>,
    pub related_forums: Vec<ForumSearchItem>,
    pub has_more: bool,
}

/// 解析话题详情响应（话题简介、封面、置顶/热议贴与相关吧）。
pub fn hot_topic_parts(v: &Value) -> HotTopicParts {
    let data = v.get("data").filter(|d| d.is_object()).unwrap_or(v);
    let mut rows = Vec::new();
    let mut seen_tids = std::collections::HashSet::new();
    for list in [
        &data["top_thread"],
        &data["relate_thread"]["top_thread"],
        &data["relate_thread"]["thread_list"],
        &data["relate_thread"]["feed_list"],
        &data["relate_thread"]["list"],
        &data["thread_list"],
        &data["feed_list"],
        &data["hot_thread"],
        &data["topic_thread"],
        &data["new_thread"],
    ] {
        for row in list.as_array().into_iter().flatten() {
            let candidate = if row["thread_info"].is_object() {
                &row["thread_info"]
            } else if row["thread"].is_object() {
                &row["thread"]
            } else {
                row
            };
            let tid = num(&candidate["tid"]).max(num(&candidate["id"]));
            if tid > 0 && !seen_tids.insert(tid) {
                continue;
            }
            rows.push(candidate.clone());
        }
    }
    let has_more_flag = |node: &Value| {
        if node.get("has_more").is_some() {
            Some(num(&node["has_more"]) != 0 || string(&node["has_more"]) == "1")
        } else if node["page"].get("has_more").is_some() {
            Some(num(&node["page"]["has_more"]) != 0 || string(&node["page"]["has_more"]) == "1")
        } else {
            None
        }
    };
    let has_more = if rows.is_empty() {
        false
    } else {
        has_more_flag(&data["relate_thread"])
            .or_else(|| has_more_flag(data))
            .unwrap_or(false)
    };
    HotTopicParts {
        topic: hot_topic_item(&data["topic_info"]),
        threads: personalized_feed(&serde_json::json!({ "thread_list": rows }), 1)
            .map(|p| p.items)
            .unwrap_or_default(),
        related_forums: crate::dossier::forum_search_results(
            &serde_json::json!({ "forum_list": data["relate_forum"] }),
        ),
        has_more,
    }
}

pub(super) fn search_rows(v: &Value) -> impl Iterator<Item = &Value> {
    v["data"]["post_list"]
        .as_array()
        .or_else(|| v["data"]["thread_list"].as_array())
        .into_iter()
        .flatten()
        .filter(|row| search_row_tid(row) > 0)
}

pub(super) fn search_row_tid(row: &Value) -> i64 {
    num(&row["tid"]).max(num(&row["thread_id"]))
}

/// 搜索结果的作者名与头像标识（官方在 `user.portrait` 中返回完整图片地址）。
pub(super) fn search_row_author(row: &Value) -> (String, String) {
    let user = if row["user"].is_object() {
        &row["user"]
    } else {
        &row["author"]
    };
    let name = first_text(&[&user["show_nickname"], &user["name_show"], &user["user_name"]]);
    let portrait = clean(&string(&user["portrait"]));
    let portrait = portrait.rsplit('/').next().unwrap_or_default().to_string();
    (name, portrait)
}

/// 解析全站 / 吧内搜帖结果；`fid` 与 `fname` 仅在响应未带贴吧信息时兜底。
pub fn thread_search_results(
    v: &Value,
    fid: Option<i64>,
    fname: Option<&str>,
) -> Vec<ThreadSearchResultItem> {
    search_rows(v)
        .map(|row| {
            let (author_name, author_portrait) = search_row_author(row);
            let row_fid = extract_forum_id_json(row);
            let row_fname = extract_forum_name_json(row);
            ThreadSearchResultItem {
                tid: search_row_tid(row),
                fid: if row_fid > 0 { row_fid } else { fid.unwrap_or(0) },
                fname: if row_fname.is_empty() {
                    fname.unwrap_or_default().to_string()
                } else {
                    row_fname
                },
                title: strip_html_tags(&string(&row["title"])),
                snippet: strip_html_tags(&string(&row["content"])),
                author_name,
                author_portrait,
                reply_num: first_count(&[&row["reply_num"], &row["post_num"]]),
                created_at: first_count(&[&row["create_time"], &row["time"]]),
                source: "online".to_string(),
            }
        })
        .collect()
}

/// 把搜帖结果转成与首页推荐流一致的卡片，保留图片、互动数与贴吧资料。
#[cfg(test)]
pub fn search_threads_as_feed(v: &Value) -> Vec<PersonalizedFeedItem> {
    search_rows(v)
        .map(|row| {
            let (author_name, author_portrait) = search_row_author(row);
            let forum = &row["forum_info"];
            let images = row["media"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| {
                    ["small_pic", "big_pic", "water_pic", "vpic"]
                        .into_iter()
                        .map(|key| string(&m[key]))
                        .find(|s| s.starts_with("https://") || s.starts_with("http://"))
                })
                .take(3)
                .collect();
            let create_time = first_count(&[&row["create_time"], &row["time"]]);
            PersonalizedFeedItem {
                tid: search_row_tid(row),
                fid: num(&row["forum_id"]).max(num(&row["fid"])).max(0),
                fname: first_text(&[&row["forum_name"], &row["fname"]]),
                title: strip_html_tags(&string(&row["title"])).trim().to_string(),
                excerpt: clean_feed_excerpt(&strip_html_tags(&string(&row["content"]))),
                author_name,
                author_avatar: avatar(&author_portrait),
                author_portrait,
                reply_num: first_count(&[&row["reply_num"], &row["post_num"]]),
                agree_num: first_count(&[&row["like_num"], &row["agree_num"]]),
                create_time,
                last_time: create_time.max(num(&row["modified_time"])),
                images,
                forum_avatar: first_text(&[&forum["avatar"]]),
                forum_member_num: first_count(&[&forum["member_num"], &forum["concern_num"]]),
                forum_post_num: abbreviated_count(&forum["post_num"]),
                share_num: abbreviated_count(&row["share_num"]),
                ..Default::default()
            }
        })
        .collect()
}

/// 解析 `/c/f/excellent/personalized` 首页个性化推荐流（严格过滤广告 / 推广 / 直播 / 已删帖）。
pub fn personalized_feed(v: &Value, page: u32) -> Result<PersonalizedFeedPage> {
    let list = match v.get("thread_list") {
        Some(Value::Array(arr)) => arr.as_slice(),
        Some(Value::Null) | Some(Value::String(_)) => &[],
        None if v.is_object() => &[],
        _ => return Err(TiebaError::Protocol("首页推荐列表")),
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

    let mut items = Vec::with_capacity(list.len());
    for t in list {
        if !t.is_object() {
            continue;
        }
        // 严格过滤广告、推广、直播与已删除内容
        if num(&t["is_tiebaplus_ad"]) == 1
            || num(&t["is_ad"]) == 1
            || num(&t["is_livepost"]) == 1
            || num(&t["is_deleted"]) == 1
            || num(&t["ala_info"]["live_status"]) > 0
            || num(&t["ala_info"]["live_id"]) > 0
            || num(&t["author"]["ala_info"]["live_status"]) > 0
            || num(&t["author"]["ala_live_info"]["live_status"]) > 0
        {
            continue;
        }
        let author = if t.get("author").is_some_and(Value::is_object) {
            &t["author"]
        } else {
            let author_id = num(&t["author_id"]);
            user_map.get(&author_id).copied().unwrap_or(&Value::Null)
        };
        if num(&author["ala_info"]["live_status"]) > 0
            || num(&author["ala_live_info"]["live_status"]) > 0
        {
            continue;
        }

        let tid = num(&t["tid"]).max(num(&t["id"]));
        if tid <= 0 {
            continue;
        }
        let title = string(&t["title"]).trim().to_string();
        let raw_excerpt = extract_raw_feed_excerpt(t);
        let mut excerpt = clean_feed_excerpt(&raw_excerpt);

        let mut images = Vec::with_capacity(3);
        if let Some(media) = t.get("media").and_then(Value::as_array) {
            for m in media {
                if images.len() >= 3 {
                    break;
                }
                let url = [
                    string(&m["src_pic"]),
                    string(&m["big_pic"]),
                    string(&m["origin_pic"]),
                ]
                .into_iter()
                .map(|s| s.trim().to_string())
                .find(|s| s.starts_with("https://") || s.starts_with("http://"));
                if let Some(u) = url
                    && !images.contains(&u)
                {
                    images.push(u);
                }
            }
        }
        if images.is_empty() {
            let video_cover = extract_movideo_cover_from_text(&raw_excerpt)
                .or_else(|| extract_movideo_cover_from_json_parts(t))
                .or_else(|| {
                    normalize_movideo_thumbnail(&string(&t["video_info"]["thumbnail_url"]))
                })
                .or_else(|| {
                    normalize_movideo_thumbnail(&string(&t["video_info"]["first_frame_cover"]))
                });
            if let Some(cover) = video_cover {
                images.push(cover);
            }
        }
        if excerpt.trim() == "[视频]" && !images.is_empty() {
            excerpt.clear();
        }
        if title.is_empty() && excerpt.is_empty() && images.is_empty() {
            continue;
        }

        let author_portrait = clean(&string(&author["portrait"]));
        let author_avatar = avatar(&author_portrait);
        let mut author_name = string(&author["name_show"]);
        if author_name.is_empty() {
            author_name = string(&author["name"]);
        }

        let agree_num = [
            num(&t["agree_num"]),
            num(&t["agree"]["agree_num"]),
            num(&t["agree"]["diff_agree_num"]),
        ]
        .into_iter()
        .find(|&n| n > 0)
        .unwrap_or(0);
        let last_time = [num(&t["last_time_int"]), num(&t["last_time"])]
            .into_iter()
            .find(|&n| n > 0)
            .unwrap_or(0);

        let forum_info = &t["forum_info"];
        let (hot_topic_id, hot_topic_name, hot_topic_rank, hot_topic_tag) = feed_hot_topic(t);
        items.push(PersonalizedFeedItem {
            tid,
            fid: num(&t["fid"]).max(num(&t["forum_id"])).max(0),
            fname: {
                let f = string(&t["fname"]);
                if !f.is_empty() {
                    f
                } else {
                    string(&t["forum_name"])
                }
            },
            title,
            excerpt,
            author_name,
            author_portrait,
            author_avatar,
            reply_num: num(&t["reply_num"]).max(0),
            agree_num,
            view_num: num(&t["view_num"]).max(0),
            create_time: num(&t["create_time"]).max(0),
            last_time,
            images,
            is_good: num(&t["is_good"]) != 0,
            forum_avatar: first_text(&[
                &forum_info["avatar"],
                &t["forum_avatar"],
                &t["forum"]["avatar"],
                &forum_info["forum_avatar"],
            ]),
            forum_member_num: first_count(&[
                &forum_info["member_num"],
                &forum_info["concern_num"],
                &t["member_num"],
            ]),
            forum_post_num: first_count(&[&forum_info["post_num"], &t["post_num"]]),
            is_forum_followed: num(&t["is_liked"]) == 1 || num(&forum_info["is_like"]) == 1,
            share_num: first_count(&[&t["share_num"], &t["thread_share_num"]]),
            hot_topic_id,
            hot_topic_name,
            hot_topic_rank,
            hot_topic_tag,
        });
    }

    let has_more = if items.is_empty() {
        false
    } else if v.get("has_more").is_some() {
        num(&v["has_more"]) != 0 || string(&v["has_more"]) == "1"
    } else if v["page"].get("has_more").is_some() {
        num(&v["page"]["has_more"]) != 0 || string(&v["page"]["has_more"]) == "1"
    } else {
        // 上游未显式返回 has_more 字段时，只要本页非空即视为可能仍有下一页。
        true
    };
    Ok(PersonalizedFeedPage {
        items,
        has_more,
        page: page.max(1),
    })
}

/// 从 `/c/f/excellent/personalized` 响应中提取 `(tid, first_post_id)` 映射，供点赞缓存预热。
pub fn extract_personalized_first_post_ids(v: &Value) -> Vec<(i64, i64)> {
    let Some(list) = v.get("thread_list").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(list.len());
    for t in list {
        if !t.is_object() {
            continue;
        }
        if num(&t["is_tiebaplus_ad"]) == 1
            || num(&t["is_ad"]) == 1
            || num(&t["is_livepost"]) == 1
            || num(&t["is_deleted"]) == 1
        {
            continue;
        }
        let tid = num(&t["tid"]).max(num(&t["id"]));
        if tid <= 0 {
            continue;
        }
        let first_pid = [
            num(&t["first_post_id"]),
            num(&t["post_id"]),
            num(&t["thread_info"]["first_post_id"]),
            num(&t["first_post"]["id"]),
            num(&t["first_post"]["pid"]),
            num(&t["pid"]),
        ]
        .into_iter()
        .find(|&n| n > 0);
        if let Some(pid) = first_pid {
            out.push((tid, pid));
        }
    }
    out
}

