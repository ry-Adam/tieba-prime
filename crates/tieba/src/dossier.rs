//! 用户检索与吧内公开信息的响应转换。
use crate::parse::{
    abbreviated_count, avatar, bawu_role, clean, clean_portrait, clean_user_name,
    display_name_fallback, is_visually_blank_name, num, string, strip_html_tags,
};
use chrono::DateTime;
use serde_json::Value;
use std::collections::HashSet;
use tieba_prime_domain::*;

fn field<'a>(v: &'a Value, names: &[&str]) -> &'a Value {
    names
        .iter()
        .find_map(|k| v.get(k).filter(|x| !x.is_null()))
        .unwrap_or(&Value::Null)
}

fn count(value: &Value) -> Option<u32> {
    string(value).parse().ok()
}

pub fn search_item(u: &UserCard, kind: &str) -> UserSearchItem {
    let portrait = clean_portrait(&u.portrait);
    let user_name = clean_user_name(&u.user_name);
    let nick_name = display_name_fallback(&u.nick_name, &user_name, &portrait, u.user_id);
    let avatar_url = if u.avatar_url.is_empty() {
        avatar(&portrait)
    } else {
        u.avatar_url.clone()
    };
    UserSearchItem {
        portrait,
        user_id: u.user_id,
        tieba_uid: u.tieba_uid,
        user_name,
        nick_name,
        avatar_url,
        intro: String::new(),
        fans_num: u.fan_num,
        tb_age: u.tb_age.clone(),
        ip_location: u.ip_location.clone(),
        match_kind: kind.into(),
        match_source: Some(kind.into()),
        aliases: vec![],
        is_followed: u.is_followed,
    }
}

pub fn search_results(data: &Value, resolved: Option<&UserCard>) -> Vec<UserSearchItem> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    if let Some(u) = resolved {
        let item = search_item(u, "exact");
        if !item.portrait.is_empty() {
            seen.insert(item.portrait.clone());
            items.push(item);
        }
    }
    for (key, kind) in [("exactMatch", "exact"), ("fuzzyMatch", "fuzzy")] {
        let matches = &data[key];
        let rows = matches
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(matches));
        for row in rows {
            let u = row
                .get("user")
                .or_else(|| row.get("userInfo"))
                .unwrap_or(row);
            let portrait = clean_portrait(&string(field(
                u,
                &["encry_uid", "portrait", "userPortrait"],
            )));
            if portrait.is_empty() {
                continue;
            }
            let user_name = clean_user_name(&string(field(u, &["name", "user_name", "userName", "un"])));
            let raw_nick = string(field(
                u,
                &[
                    "show_nickname",
                    "user_nickname",
                    "nick_name",
                    "nickName",
                    "nickname",
                    "name_show",
                    "nameShow",
                ],
            ));
            let nick_name = display_name_fallback(&raw_nick, &user_name, &portrait, 0);
            let intro = string(field(u, &["intro", "introText", "signature"]));
            let tieba_uid = num(field(u, &["tieba_uid", "tiebaUid", "tb_uid"]));
            let fans_num = num(field(u, &["fans_num", "fansNum", "fans_count", "fans"]));
            let tb_age = string(field(u, &["tb_age", "tbAge", "tieba_age"]));
            let ip_location = string(field(
                u,
                &["ip_address", "ipAddress", "ip_location", "ipLocation"],
            ));
            let raw_avatar = string(field(u, &["avatar", "avatar_url", "head_url", "user_avatar"]));
            let avatar_url = if raw_avatar.is_empty() {
                avatar(&portrait)
            } else {
                raw_avatar
            };
            if !seen.insert(portrait.clone()) {
                if let Some(existing) = items.iter_mut().find(|x| x.portrait == portrait) {
                    if existing.user_name.is_empty() && !user_name.is_empty() {
                        existing.user_name = user_name;
                    }
                    if is_visually_blank_name(&existing.nick_name)
                        && !is_visually_blank_name(&nick_name)
                    {
                        existing.nick_name = nick_name;
                    }
                    if existing.intro.is_empty() && !intro.is_empty() {
                        existing.intro = intro;
                    }
                    if existing.fans_num == 0 && fans_num > 0 {
                        existing.fans_num = fans_num;
                    }
                    if existing.tieba_uid == 0 && tieba_uid > 0 {
                        existing.tieba_uid = tieba_uid;
                    }
                    if existing.tb_age.is_empty() && !tb_age.is_empty() {
                        existing.tb_age = tb_age;
                    }
                    if existing.ip_location.is_empty() && !ip_location.is_empty() {
                        existing.ip_location = ip_location;
                    }
                    if existing.avatar_url.is_empty() && !avatar_url.is_empty() {
                        existing.avatar_url = avatar_url;
                    }
                }
                continue;
            }
            items.push(UserSearchItem {
                avatar_url,
                portrait,
                user_id: num(field(u, &["user_id", "userId", "uid", "id"])),
                tieba_uid,
                user_name,
                nick_name,
                intro,
                fans_num,
                tb_age,
                ip_location,
                match_kind: kind.into(),
                match_source: Some(kind.into()),
                aliases: vec![],
                is_followed: num(field(
                    u,
                    &["has_concerned", "is_like", "is_followed", "is_follow"],
                )) != 0,
            });
        }
    }
    items
}

/// 从 `/c/s/searchpost` 正文 HTML 中提取所有 `<a ... portrait="...">昵称</a>` 锚点，
/// 返回 `(clean_portrait, anchor_nick)` 列表。
pub fn extract_nickname_anchors(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        let Some(rel_start) = lower[cursor..].find("<a") else {
            break;
        };
        let tag_start = cursor + rel_start;
        let after_a = tag_start + 2;
        if after_a < bytes.len()
            && !bytes[after_a].is_ascii_whitespace()
            && bytes[after_a] != b'>'
        {
            cursor = after_a;
            continue;
        }
        let Some(rel_gt) = html[after_a..].find('>') else {
            break;
        };
        let tag_end = after_a + rel_gt;
        let attrs = &html[after_a..tag_end];
        let content_start = tag_end + 1;
        let Some(rel_close) = lower[content_start..].find("</a>") else {
            cursor = content_start;
            continue;
        };
        let content_end = content_start + rel_close;
        cursor = content_end + 4;

        if let Some(raw_portrait) = extract_html_attr(attrs, "portrait") {
            let portrait = clean_portrait(&raw_portrait);
            if portrait.is_empty() {
                continue;
            }
            let inner = strip_html_tags(&html[content_start..content_end]);
            let nick = inner.trim().trim_start_matches('@').trim().to_string();
            if !nick.is_empty() {
                out.push((portrait, nick));
            }
        }
    }
    out
}

fn extract_html_attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let needle = name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut offset = 0usize;
    while let Some(pos) = lower[offset..].find(&needle) {
        let start = offset + pos;
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric() && bytes[start - 1] != b'_' && bytes[start - 1] != b'-';
        let after_name = start + needle.len();
        if !before_ok {
            offset = after_name;
            continue;
        }
        let rest = attrs[after_name..].trim_start();
        let Some(after_eq) = rest.strip_prefix('=') else {
            offset = after_name;
            continue;
        };
        let val_rest = after_eq.trim_start();
        if let Some(stripped) = val_rest.strip_prefix('"') {
            let end = stripped.find('"')?;
            return Some(stripped[..end].to_string());
        } else if let Some(stripped) = val_rest.strip_prefix('\'') {
            let end = stripped.find('\'')?;
            return Some(stripped[..end].to_string());
        } else {
            let end = val_rest
                .find(|c: char| c.is_ascii_whitespace() || c == '>')
                .unwrap_or(val_rest.len());
            return Some(val_rest[..end].to_string());
        }
    }
    None
}

/// 从 `/c/s/searchpost` 原始 JSON 收集匹配目标昵称的候选 `(portrait -> (matched_nick, is_exact, count))`。
pub fn collect_nickname_candidates_from_searchpost(
    v: &Value,
    nickname: &str,
    counts: &mut std::collections::HashMap<String, (String, bool, usize)>,
) {
    let q = nickname.trim();
    if q.is_empty() {
        return;
    }
    let q_lower = q.to_lowercase();
    let list = v
        .get("post_list")
        .and_then(Value::as_array)
        .or_else(|| v.get("data").and_then(|d| d.get("post_list")).and_then(Value::as_array));
    let Some(rows) = list else {
        return;
    };

    let mut record = |portrait: String, matched_nick: String, is_exact: bool| {
        if portrait.is_empty() || matched_nick.is_empty() {
            return;
        }
        counts
            .entry(portrait)
            .and_modify(|entry| {
                entry.2 += 1;
                if is_exact && !entry.1 {
                    entry.0 = matched_nick.clone();
                    entry.1 = true;
                }
            })
            .or_insert((matched_nick, is_exact, 1));
    };

    for row in rows {
        let content = string(&row["content"]);
        if !content.is_empty() {
            for (portrait, anchor_nick) in extract_nickname_anchors(&content) {
                if anchor_nick.eq_ignore_ascii_case(q) {
                    record(portrait, anchor_nick, true);
                } else if anchor_nick.to_lowercase().contains(&q_lower) {
                    record(portrait, anchor_nick, false);
                }
            }
        }
        if let Some(author) = row.get("author").filter(|a| a.is_object()) {
            let portrait = clean_portrait(&string(field(
                author,
                &["portrait", "user_portrait", "encry_uid"],
            )));
            if !portrait.is_empty() {
                for key in ["name_show", "nick_name", "show_nickname", "name", "user_name"] {
                    let cand = string(&author[key]).trim().to_string();
                    if cand.is_empty() {
                        continue;
                    }
                    if cand.eq_ignore_ascii_case(q) {
                        record(portrait.clone(), cand, true);
                        break;
                    } else if cand.to_lowercase().contains(&q_lower) {
                        record(portrait.clone(), cand, false);
                        break;
                    }
                }
            }
        }
    }
}

fn footprint(
    v: &Value,
    fid: i64,
    fname: &str,
    source: FootprintSource,
) -> Option<UserForumFootprint> {
    if fid <= 0 || fname.is_empty() {
        return None;
    }
    let is_follow = if source == FootprintSource::PublicFollow {
        Some(true)
    } else {
        match &v["is_follow"] {
            Value::Bool(b) => Some(*b),
            value => match count(value) {
                Some(1) => Some(true),
                Some(0) => Some(false),
                _ => None,
            },
        }
    };
    let level = count(field(v, &["level_id", "level", "user_level"])).unwrap_or_default();
    let sign_days = count(&v["sign_days"]);
    let post_count = count(field(v, &["thread_num", "post_count"])).unwrap_or_default();
    let role = match &v["bawu_role"] {
        Value::Object(_) => bawu_role(&string(&v["bawu_role"]["role_name"])),
        _ => bawu_role(&string(field(v, &["role_name", "bawu_role"]))),
    };
    if is_follow != Some(true)
        && level == 0
        && sign_days.unwrap_or_default() == 0
        && post_count == 0
        && role == BawuRole::None
    {
        return None;
    }
    Some(UserForumFootprint {
        fid,
        fname: fname.into(),
        avatar_url: string(field(v, &["avatar", "avatar_url", "forum_avatar"])),
        is_follow,
        level,
        level_name: string(&v["level_name"]),
        post_count,
        sign_days,
        bawu_role: role,
        sources: vec![source],
        last_active_at: None,
    })
}

pub fn follows(response: &Value) -> Vec<UserForumFootprint> {
    let data = response.get("data").unwrap_or(response);
    let list = &data["forum_list"];
    let mut seen = HashSet::new();
    [list, &list["non-gconforum"], &list["gconforum"]]
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|row| {
            let fid = num(field(row, &["id", "forum_id", "fid"]));
            let fname = string(field(row, &["name", "forum_name", "fname"]));
            footprint(row, fid, &fname, FootprintSource::PublicFollow)
        })
        .filter(|f| seen.insert(f.fid))
        .collect()
}

pub fn forum_level(response: &Value, fid: i64, fname: &str) -> Option<UserForumFootprint> {
    let data = response.get("data").unwrap_or(response);
    let nested = field(
        data,
        &["user_forum_level_info", "forum_level_info", "user_info"],
    );
    let info = if nested.is_object() && data.get("level_id").is_none() {
        nested
    } else {
        data
    };
    let returned_fid = num(field(info, &["forum_id", "fid"]));
    if returned_fid > 0 && returned_fid != fid {
        return None;
    }
    footprint(info, fid, fname, FootprintSource::ProbedLevel)
}

pub fn forum_posts(
    response: &Value,
    fid: i64,
    fname: &str,
    user_name: &str,
) -> Vec<ContentSnapshot> {
    forum_posts_for_target(response, fid, fname, user_name, None)
}

/// 当已知目标用户的稳定 `portrait` 时，必须同时核对作者头像，避免同名/昵称碰撞误归属。
pub fn forum_posts_for_target(
    response: &Value,
    fid: i64,
    fname: &str,
    user_name: &str,
    expected_portrait: Option<&str>,
) -> Vec<ContentSnapshot> {
    let expected_portrait = expected_portrait.map(clean).filter(|p| !p.is_empty());
    let data = response.get("data").unwrap_or(response);
    let mut seen = HashSet::new();
    field(data, &["post_list", "thread_list", "list"])
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let author = row.get("author").filter(|a| a.is_object()).unwrap_or(row);
            let mut name = string(field(author, &["user_name", "name", "author_name"]));
            if name.is_empty() {
                name = string(field(row, &["user_name", "author_name"]));
            }
            let mut author_portrait =
                clean(&string(field(author, &["portrait", "user_portrait"])));
            if author_portrait.is_empty() {
                author_portrait = clean(&string(field(row, &["portrait", "author_portrait"])));
            }
            let row_fid = num(field(row, &["forum_id", "fid"]));
            let row_fname = string(field(row, &["forum_name", "fname"]));
            // 搜索可能包含相似用户名、引用和跨吧结果，不能直接归给目标用户。
            if name != user_name
                || (row_fid > 0 && row_fid != fid)
                || (!row_fname.is_empty() && row_fname != fname)
                || (row_fid <= 0 && row_fname.is_empty())
                || num(&row["is_ad"]) != 0
            {
                return None;
            }
            if let Some(expected) = expected_portrait.as_deref()
                && (author_portrait.is_empty() || author_portrait != expected)
            {
                return None;
            }
            let tid = num(field(row, &["thread_id", "tid"]));
            let pid = num(field(row, &["post_id", "pid"]));
            let cid = if row.get("is_floor").is_some() && num(&row["is_floor"]) == 0 {
                0
            } else {
                num(field(row, &["sub_post_id", "cid"]))
            };
            if tid <= 0 || !seen.insert((tid, pid, cid)) {
                return None;
            }
            let id = if cid > 0 {
                format!("{fid}:{tid}:c:{cid}")
            } else if pid > 0 {
                format!("{fid}:{tid}:p:{pid}")
            } else {
                format!("{fid}:{tid}:t:0")
            };
            let nick = string(field(author, &["name_show", "nick_name"]));
            let floor = num(&row["floor"]);
            Some(ContentSnapshot {
                id,
                fid,
                fname: fname.into(),
                tid,
                pid: (pid > 0).then_some(pid),
                cid: (cid > 0).then_some(cid),
                floor: (floor > 0).then_some(floor),
                portrait: author_portrait,
                author_name: if nick.is_empty() { name } else { nick },
                title: string(field(row, &["title", "thread_title"])),
                content: string(field(row, &["content", "post_content", "abstract"])),
                images: vec![],
                source: "search_fallback".into(),
                created_at: DateTime::from_timestamp(num(field(row, &["create_time", "time"])), 0)
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// 解析全站原生搜吧响应（兼容 `/mo/q/search/forum` 与 `/suggestion`）。
/// 按贴吧名称归一化去重，精确匹配结果排在首位。
pub fn forum_search_results(payload: &Value) -> Vec<ForumSearchItem> {
    let data = payload.get("data").unwrap_or(payload);
    let mut exact = Vec::new();
    let mut fuzzy = Vec::new();
    let mut seen = HashSet::new();

    let push_row = |row: &Value, is_exact: bool, out_exact: &mut Vec<ForumSearchItem>, out_fuzzy: &mut Vec<ForumSearchItem>, seen: &mut HashSet<String>| {
        let obj = row
            .get("forum")
            .or_else(|| row.get("forumInfo"))
            .filter(|v| v.is_object())
            .unwrap_or(row);
        let raw_name = string(field(
            obj,
            &["forum_name", "fname", "name", "f_name", "query_match"],
        ));
        let fname = raw_name.trim().trim_end_matches('吧').trim().to_string();
        if fname.is_empty() {
            return;
        }
        let norm_key = fname.to_lowercase();
        if !seen.insert(norm_key) {
            return;
        }
        let fid = num(field(obj, &["forum_id", "fid", "id"]));
        let avatar_url = string(field(
            obj,
            &["fpic", "avatar", "avatar_url", "f_pic", "forum_avatar", "pic"],
        ));
        let slogan = strip_html_tags(&string(field(
            obj,
            &["slogan", "desc", "forum_desc", "forum_slogan", "description"],
        )));
        // 官方搜索同时返回「63.3W」缩写与 `_ori` 精确值，优先取精确值
        let member_num = abbreviated_count(field(
            obj,
            &["concern_num_ori", "member_num", "member_count", "concern_num", "user_num"],
        ));
        let post_num = abbreviated_count(field(
            obj,
            &["post_num_ori", "post_num", "thread_num", "post_count", "thread_count"],
        ));
        let item = ForumSearchItem {
            fid,
            fname,
            avatar_url,
            slogan,
            member_num,
            post_num,
            is_followed: false,
        };
        if is_exact {
            out_exact.push(item);
        } else {
            out_fuzzy.push(item);
        }
    };

    for (key, is_exact) in [
        ("exactMatch", true),
        ("exact_match", true),
        ("fuzzyMatch", false),
        ("fuzzy_match", false),
        ("forum_list", false),
        ("suggestion_list", false),
        ("list", false),
    ] {
        let bucket = &data[key];
        if bucket.is_null() {
            continue;
        }
        if let Some(arr) = bucket.as_array() {
            for row in arr {
                push_row(row, is_exact, &mut exact, &mut fuzzy, &mut seen);
            }
        } else if bucket.is_object() {
            push_row(bucket, is_exact, &mut exact, &mut fuzzy, &mut seen);
        }
    }

    // `/suggestion` 兜底返回 `query_match.search_data`（部分版本挂在根节点而非 `data` 下）。
    for bucket in [
        data.pointer("/query_match/search_data"),
        payload.pointer("/query_match/search_data"),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(arr) = bucket.as_array() {
            for row in arr {
                push_row(row, false, &mut exact, &mut fuzzy, &mut seen);
            }
        } else if bucket.is_object() {
            push_row(bucket, false, &mut exact, &mut fuzzy, &mut seen);
        }
    }

    exact.extend(fuzzy);
    exact
}

fn author_matches_target(
    author_portrait: &str,
    author_user_name: &str,
    author_nick_name: &str,
    expected_portrait: &str,
    target_user_name: &str,
    target_nick_name: &str,
) -> bool {
    let ep = clean(expected_portrait);
    let ap = clean(author_portrait);
    if !ep.is_empty() && !ap.is_empty() {
        return ap == ep;
    }
    let tu = target_user_name.trim();
    let tn = target_nick_name.trim();
    let au = author_user_name.trim();
    let an = author_nick_name.trim();
    (!tu.is_empty() && (!au.is_empty() && au.eq_ignore_ascii_case(tu)))
        || (!tn.is_empty() && (!an.is_empty() && an == tn))
        || (!tu.is_empty() && (!an.is_empty() && an == tu))
        || (!tn.is_empty() && (!au.is_empty() && au == tn))
}

/// 解析 `/c/s/searchpost` 全站（`kw=""`）按作者检索结果，严格核验作者身份防串人。
pub fn global_user_posts(
    response: &Value,
    user_name: &str,
    nick_name: &str,
    expected_portrait: &str,
) -> Vec<ContentSnapshot> {
    let data = response.get("data").unwrap_or(response);
    let mut seen = HashSet::new();
    let ep = clean(expected_portrait);
    field(data, &["post_list", "thread_list", "list"])
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            if num(&row["is_ad"]) != 0 {
                return None;
            }
            let author = row.get("author").filter(|a| a.is_object()).unwrap_or(row);
            let mut au = string(field(author, &["user_name", "name", "author_name"]));
            if au.is_empty() {
                au = string(field(row, &["user_name", "author_name"]));
            }
            let mut an = string(field(
                author,
                &["name_show", "nick_name", "show_nickname", "nickname"],
            ));
            if an.is_empty() {
                an = string(field(row, &["name_show", "nick_name", "show_nickname"]));
            }
            let mut ap = clean(&string(field(author, &["portrait", "user_portrait"])));
            if ap.is_empty() {
                ap = clean(&string(field(row, &["portrait", "author_portrait"])));
            }
            let raw_title = string(field(row, &["title", "thread_title"]));
            let raw_content = string(field(row, &["content", "post_content", "abstract"]));
            // 当目标 portrait 明确时，严格要求作者 portrait 或正文 `<a portrait="...">` 锚点精确匹配，
            // 彻底过滤所有同名路人。
            let portrait_verified = if !ep.is_empty() {
                if !ap.is_empty() {
                    ap == ep
                } else {
                    extract_nickname_anchors(&raw_content)
                        .into_iter()
                        .chain(extract_nickname_anchors(&raw_title))
                        .any(|(anchor_p, _)| clean(&anchor_p) == ep)
                }
            } else {
                author_matches_target(&ap, &au, &an, &ep, user_name, nick_name)
            };
            if !portrait_verified {
                return None;
            }
            let fid = crate::parse::extract_forum_id_json(row);
            let fname = crate::parse::extract_forum_name_json(row)
                .trim()
                .trim_end_matches('吧')
                .to_string();
            let tid = num(field(row, &["tid", "thread_id"]));
            let pid = num(field(row, &["pid", "post_id"]));
            let cid = num(field(row, &["cid", "comment_id"]));
            if tid <= 0 || (fid <= 0 && fname.is_empty()) {
                return None;
            }
            let id = if cid > 0 {
                format!("{fid}:{tid}:c:{cid}")
            } else if pid > 0 {
                format!("{fid}:{tid}:p:{pid}")
            } else {
                format!("{fid}:{tid}:t:0")
            };
            if !seen.insert(id.clone()) {
                return None;
            }
            let floor = num(&row["floor"]);
            let final_portrait = if !ap.is_empty() { ap } else { ep.clone() };
            let final_name = if !an.is_empty() {
                an
            } else if !au.is_empty() {
                au
            } else if !nick_name.trim().is_empty() {
                nick_name.trim().to_string()
            } else {
                user_name.trim().to_string()
            };
            Some(ContentSnapshot {
                id,
                fid,
                fname,
                tid,
                pid: (pid > 0).then_some(pid),
                cid: (cid > 0).then_some(cid),
                floor: (floor > 0).then_some(floor),
                portrait: final_portrait,
                author_name: final_name,
                title: strip_html_tags(&raw_title),
                content: strip_html_tags(&raw_content),
                images: vec![],
                source: "search_fallback".into(),
                created_at: DateTime::from_timestamp(num(field(row, &["create_time", "time"])), 0)
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// 解析网页公开检索 `/f/search/ures` HTML，严格核验作者名防串人。
#[cfg(test)]
pub fn global_user_posts_html(
    html_body: &str,
    user_name: &str,
    nick_name: &str,
    expected_portrait: &str,
) -> Vec<ContentSnapshot> {
    use scraper::{Html, Selector};
    let doc = Html::parse_document(html_body);
    let Ok(item_sel) = Selector::parse(".s_post") else {
        return Vec::new();
    };
    let title_sel = Selector::parse("a.bluelink").ok();
    let body_sel = Selector::parse(".p_content").ok();
    let forum_sel = Selector::parse("a.p_forum").ok();
    let author_sel = Selector::parse("a.p_author").ok();
    let date_sel = Selector::parse("font.p_date").ok();
    let ep = clean(expected_portrait);
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for node in doc.select(&item_sel) {
        let author_text = author_sel
            .as_ref()
            .and_then(|s| node.select(s).next())
            .map(|el| el.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        if !author_matches_target("", &author_text, &author_text, &ep, user_name, nick_name) {
            continue;
        }
        let Some(title_el) = title_sel.as_ref().and_then(|s| node.select(s).next()) else {
            continue;
        };
        let href = title_el.value().attr("href").unwrap_or_default();
        let tid = href
            .split("/p/")
            .nth(1)
            .and_then(|s| s.split(['?', '#', '/']).next())
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        if tid <= 0 {
            continue;
        }
        let pid = href
            .split('#')
            .nth(1)
            .and_then(|s| s.parse::<i64>().ok())
            .or_else(|| {
                href.split("pid=")
                    .nth(1)
                    .and_then(|s| s.split('&').next())
                    .and_then(|s| s.parse::<i64>().ok())
            })
            .filter(|v| *v > 0);
        let id = match pid {
            Some(p) => format!("0:{tid}:p:{p}"),
            None => format!("0:{tid}:t:0"),
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let title = strip_html_tags(&title_el.text().collect::<String>())
            .trim()
            .to_string();
        let content = body_sel
            .as_ref()
            .and_then(|s| node.select(s).next())
            .map(|el| strip_html_tags(&el.text().collect::<String>()).trim().to_string())
            .unwrap_or_default();
        let fname = forum_sel
            .as_ref()
            .and_then(|s| node.select(s).next())
            .map(|el| {
                el.text()
                    .collect::<String>()
                    .trim()
                    .trim_end_matches('吧')
                    .to_string()
            })
            .unwrap_or_default();
        let date_text = date_sel
            .as_ref()
            .and_then(|s| node.select(s).next())
            .map(|el| el.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        let created_at = chrono::NaiveDateTime::parse_from_str(&date_text, "%Y-%m-%d %H:%M")
            .ok()
            .and_then(|ndt| {
                use chrono::TimeZone;
                let offset = chrono::FixedOffset::east_opt(8 * 3600)?;
                offset.from_local_datetime(&ndt).single()
            })
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .unwrap_or_default();
        let final_name = if !author_text.is_empty() {
            author_text
        } else if !nick_name.trim().is_empty() {
            nick_name.trim().to_string()
        } else {
            user_name.trim().to_string()
        };
        out.push(ContentSnapshot {
            id,
            fid: 0,
            fname,
            tid,
            pid,
            cid: None,
            floor: None,
            portrait: ep.clone(),
            author_name: final_name,
            title,
            content,
            images: vec![],
            source: "search_fallback".into(),
            created_at,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse, wire};
    use serde_json::json;

    #[test]
    fn search_keeps_resolved_identity_then_exact_then_fuzzy() {
        let card = parse::card(&wire::User {
            id: 21,
            portrait: "tb.1.a".into(),
            name_show: "小月".into(),
            ..Default::default()
        })
        .unwrap();
        let data = json!({
            "exactMatch":{"userId":"22","tiebaUid":"12345","portrait":"tb.1.b?size=1","nickName":"月光","fansNum":"5"},
            "fuzzyMatch":[
                {"portrait":"tb.1.a?size=2","intro":"喜欢拍照"},
                {"portrait":"tb.1.b"},
                {"user_id":23,"portrait":"tb.1.c","name_show":"月色"},
                {"user_id":24}
            ]
        });
        let items = search_results(&data, Some(&card));
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].intro, "喜欢拍照");
        assert_eq!(items[0].user_id, 21);
        assert_eq!(items[0].match_kind, "exact");
        assert_eq!(items[1].match_kind, "exact");
        assert_eq!(items[1].portrait, "tb.1.b");
        assert_eq!(items[1].tieba_uid, 12345);
        assert_eq!(items[1].fans_num, 5);
        assert_eq!(items[2].nick_name, "月色");
        assert_eq!(items[2].match_kind, "fuzzy");
        assert!(search_results(&Value::Null, None).is_empty());
    }

    #[test]
    fn search_results_normalizes_full_portrait_url_and_reads_show_nickname() {
        let card = parse::card(&wire::User {
            id: 99,
            portrait: "tb.1.deadbeef.DemoFixturePortrait00001".into(),
            name: "示例账户名".into(),
            name_show: "示例用户甲".into(),
            ..Default::default()
        })
        .unwrap();
        let data = json!({
            "exactMatch": {
                "id": "99",
                "name": "示例账户名",
                "show_nickname": "示例用户甲",
                "encry_uid": "tb.1.deadbeef.DemoFixturePortrait00001",
                "portrait": "https://gss0.bdstatic.com/6LZ1dD3d1sgCo2Kml5_Y_D3/sys/portrait/item/tb.1.deadbeef.DemoFixturePortrait00001?t=1700000001.jpg",
                "intro": "这是一条签名",
                "fans_num": "42"
            },
            "fuzzyMatch": [
                {
                    "id": "100",
                    "name": "示例官方号",
                    "show_nickname": "示例官方小助手",
                    "portrait": "https://gss0.bdstatic.com/6LZ1dD3d1sgCo2Kml5_Y_D3/sys/portrait/item/tb.1.cafebabe.DemoFixturePortrait00002?t=1700000001.jpg"
                }
            ]
        });
        let items = search_results(&data, Some(&card));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].portrait, "tb.1.deadbeef.DemoFixturePortrait00001");
        assert_eq!(items[0].nick_name, "示例用户甲");
        assert_eq!(items[0].intro, "这是一条签名");
        assert_eq!(items[0].fans_num, 42);
        assert!(!items[0].avatar_url.contains("https://gss0.bdstatic.com"));
        assert_eq!(
            items[0].avatar_url,
            "https://himg.bdimg.com/sys/portrait/item/tb.1.deadbeef.DemoFixturePortrait00001"
        );

        assert_eq!(items[1].portrait, "tb.1.cafebabe.DemoFixturePortrait00002");
        assert_eq!(items[1].nick_name, "示例官方小助手");
        assert_eq!(items[1].user_name, "示例官方号");
        assert_eq!(
            items[1].avatar_url,
            "https://himg.bdimg.com/sys/portrait/item/tb.1.cafebabe.DemoFixturePortrait00002"
        );
    }

    #[test]
    fn extract_nickname_anchors_handles_quotes_attr_order_and_spaces() {
        let html = concat!(
            r#"回复 <a href="javascript:;" portrait="tb.1.deadbeef.DemoFixturePortrait00001?t=1" class="at"> 示例用户甲</a> : 哈哈"#,
            r#" 以及 <A class='at' PORTRAIT = 'https://gss0.bdstatic.com/sys/portrait/item/tb.1.abcd.efg.jpg'>@<em>TestNick</em> </A>"#,
        );
        let anchors = extract_nickname_anchors(html);
        assert_eq!(anchors.len(), 2);
        assert_eq!(
            anchors[0],
            (
                "tb.1.deadbeef.DemoFixturePortrait00001".to_string(),
                "示例用户甲".to_string()
            )
        );
        assert_eq!(
            anchors[1],
            ("tb.1.abcd.efg".to_string(), "TestNick".to_string())
        );

        let payload = json!({
            "post_list": [
                {
                    "content": r#"回复 <a portrait="tb.1.deadbeef.DemoFixturePortrait00001" class="at"> 示例用户甲</a> : 测试"#,
                    "author": {"portrait": "tb.1.other", "name_show": "路人甲"}
                }
            ]
        });
        let mut counts = std::collections::HashMap::new();
        collect_nickname_candidates_from_searchpost(&payload, "示例用户甲", &mut counts);
        let hit = counts
            .get("tb.1.deadbeef.DemoFixturePortrait00001")
            .expect("should find exact nickname anchor");
        assert_eq!(hit.0, "示例用户甲");
        assert!(hit.1);
        assert_eq!(hit.2, 1);
    }

    #[test]
    fn follow_groups_are_distinct_from_forum_levels() {
        let response = json!({"forum_list":{
            "non-gconforum":[{"id":"11","name":"城市漫游","level_id":"12"}],
            "gconforum":[{"id":11,"name":"城市漫游"},{"id":12,"name":"胶片日记"}]
        }});
        let forums = follows(&response);
        assert_eq!(forums.len(), 2);
        assert_eq!(forums[0].level, 12);
        assert!(
            forums
                .iter()
                .all(|fp| fp.is_follow == Some(true)
                    && fp.sources == [FootprintSource::PublicFollow])
        );
        for empty in [
            Value::Null,
            json!({}),
            json!({"forum_list":[]}),
            json!({"data":{"is_follow":"0","level_id":0,"sign_days":0,"thread_num":"0","bawu_role":0}}),
        ] {
            assert!(follows(&empty).is_empty());
            assert!(forum_level(&empty, 11, "城市漫游").is_none());
        }
        let info = json!({"data":{"is_follow":false,"level_id":"3","level_name":"新人","sign_days":"9","thread_num":2,"role_name":"assist"}});
        let fp = forum_level(&info, 11, "城市漫游").unwrap();
        assert_eq!(fp.is_follow, Some(false));
        assert_eq!(fp.level, 3);
        assert_eq!(fp.sign_days, Some(9));
        assert_eq!(fp.post_count, 2);
        assert_eq!(fp.bawu_role, BawuRole::Manager);
        assert_eq!(fp.sources, [FootprintSource::ProbedLevel]);
    }

    #[test]
    fn post_hits_must_match_author_and_forum() {
        let hit = json!({"tid":"31","pid":"53","cid":"89","fname":"城市漫游","author":{"name":"luna","name_show":"月光晒台","portrait":"tb.1.luna?x"},"title":"雨后","content":"好看","time":"1790003061"});
        let data = json!({"post_list":[hit,hit,
            {"tid":32,"fname":"城市漫游","author":{"name":"other","name_show":"luna"}},
            {"tid":33,"fname":"胶片日记","author":{"name":"luna"}},
            {"tid":34,"fid":12,"fname":"城市漫游","author":{"name":"luna"}},
            {"tid":35,"fname":"城市漫游","author":{"name":"luna"},"is_ad":1}
        ]});
        let posts = forum_posts(&data, 11, "城市漫游", "luna");
        assert_eq!(posts.len(), 1);
        let post = &posts[0];
        assert_eq!((post.tid, post.pid, post.cid), (31, Some(53), Some(89)));
        assert_eq!(post.portrait, "tb.1.luna");
        assert_eq!(post.created_at.timestamp(), 1790003061);
        assert_eq!(post.source, "search_fallback");
        assert_eq!(post.id, "11:31:c:89");
        assert!(forum_posts(&Value::Null, 11, "城市漫游", "luna").is_empty());
    }

    #[test]
    fn forum_posts_for_target_verifies_portrait_and_distinct_ids() {
        let data = json!({
            "post_list": [
                {"tid": 31, "pid": 53, "fname": "城市漫游", "author": {"name": "luna", "portrait": "tb.1.luna?t=1"}, "content": "楼层"},
                {"tid": 31, "pid": 53, "cid": 53, "fname": "城市漫游", "author": {"name": "luna", "portrait": "tb.1.luna"}, "content": "楼中楼"},
                {"tid": 31, "pid": 0, "fname": "城市漫游", "author": {"name": "luna", "portrait": "tb.1.luna"}, "content": "主题摘要"},
                {"tid": 31, "pid": 54, "fname": "城市漫游", "author": {"name": "luna", "portrait": "tb.1.impostor"}, "content": "冒名"},
                {"tid": 31, "pid": 55, "fname": "城市漫游", "author": {"name": "luna"}, "content": "无头像"}
            ]
        });
        let posts = forum_posts_for_target(&data, 11, "城市漫游", "luna", Some("tb.1.luna?x=2"));
        assert_eq!(posts.len(), 3);
        let ids: HashSet<_> = posts.iter().map(|p| p.id.as_str()).collect();
        assert!(ids.contains("11:31:p:53"));
        assert!(ids.contains("11:31:c:53"));
        assert!(ids.contains("11:31:t:0"));
    }

    #[test]
    fn forum_search_results_dedups_and_orders_exact_first() {
        let payload = serde_json::json!({
            "data": {
                "fuzzyMatch": [
                    {"forum_id": 2, "forum_name": "Rust语言", "member_num": 1200, "thread_num": 340, "slogan": "学习讨论"},
                    {"forum_id": 1, "forum_name": "rust吧", "member_num": 500, "thread_num": 100, "slogan": "dup"}
                ],
                "exactMatch": {
                    "forum_id": 1,
                    "forum_name": "Rust",
                    "avatar": "https://imgsrc.baidu.com/rust.png",
                    "slogan": "<b>系统编程</b>",
                    "member_num": 9800,
                    "post_num": 42000
                }
            }
        });
        let items = forum_search_results(&payload);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].fid, 1);
        assert_eq!(items[0].fname, "Rust");
        assert_eq!(items[0].slogan, "系统编程");
        assert_eq!(items[0].member_num, 9800);
        assert_eq!(items[0].post_num, 42000);
        assert_eq!(items[1].fname, "Rust语言");
    }

    #[test]
    fn global_user_posts_strictly_filters_wrong_authors_and_mentions() {
        let payload = serde_json::json!({
            "data": {
                "post_list": [
                    {"forum_id": 7, "forum_name": "显卡吧", "tid": 101, "pid": 201, "floor": 3, "author": {"user_name": "alice", "name_show": "爱丽丝", "portrait": "tb.1.alice?t=1"}, "title": "实测", "content": "不错", "time": 1700000000},
                    {"forum_id": 8, "forum_name": "手机吧", "tid": 102, "pid": 202, "floor": 1, "author": {"user_name": "bob", "name_show": "鲍勃", "portrait": "tb.1.bob"}, "title": "提到爱丽丝", "content": "我觉得爱丽丝说得对", "time": 1700000010},
                    {"forum_id": 9, "forum_name": "数码吧", "tid": 103, "pid": 203, "floor": 2, "author": {"user_name": "alice", "name_show": "爱丽丝", "portrait": "tb.1.impostor"}, "title": "冒名", "content": "假冒", "time": 1700000020}
                ]
            }
        });
        let found = global_user_posts(&payload, "alice", "爱丽丝", "tb.1.alice?x=9");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].tid, 101);
        assert_eq!(found[0].fid, 7);
        assert_eq!(found[0].source, "search_fallback");
    }

    #[test]
    fn global_user_posts_html_extracts_verified_author_posts() {
        let html = r#"
            <div class="s_post">
                <a class="bluelink" href="/p/9001#12345">标题一</a>
                <div class="p_content">内容 <em>一</em></div>
                <a class="p_forum">显卡吧</a>
                <a class="p_author">alice</a>
                <font class="p_date">2025-05-01 12:30</font>
            </div>
            <div class="s_post">
                <a class="bluelink" href="/p/9002#12346">标题二</a>
                <div class="p_content">提到 alice 但作者不是</div>
                <a class="p_forum">手机吧</a>
                <a class="p_author">other_user</a>
                <font class="p_date">2025-05-01 12:31</font>
            </div>
        "#;
        let found = global_user_posts_html(html, "alice", "爱丽丝", "tb.1.alice");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].tid, 9001);
        assert_eq!(found[0].pid, Some(12345));
        assert_eq!(found[0].fname, "显卡");
        assert_eq!(found[0].title, "标题一");
        assert_eq!(found[0].content, "内容 一");
        assert_eq!(found[0].source, "search_fallback");
    }

    #[test]
    fn global_user_posts_strictly_matches_portrait_and_anchor_filtering_same_name_strangers() {
        let target_portrait = "tb.1.deadbeef.DemoPortrait00001";
        let resp = serde_json::json!({
            "data": {
                "post_list": [
                    {
                        "tid": 1001,
                        "pid": 2001,
                        "fname": "示例吧",
                        "title": "作者字段直匹配",
                        "content": "公开回复示例",
                        "author": {
                            "user_name": "demo_real_user",
                            "name_show": "示例用户",
                            "portrait": "tb.1.deadbeef.DemoPortrait00001?t=99"
                        }
                    },
                    {
                        "tid": 1002,
                        "pid": 2002,
                        "fname": "示例讨论",
                        "title": "锚点匹配",
                        "content": "回复 <a portrait=\"tb.1.deadbeef.DemoPortrait00001?t=1\">示例用户</a> : 你好",
                        "author": {
                            "user_name": "",
                            "name_show": ""
                        }
                    },
                    {
                        "tid": 1003,
                        "pid": 2003,
                        "fname": "示例吧",
                        "title": "同名路人无portrait",
                        "content": "冒充或同名发言",
                        "author": {
                            "user_name": "demo_real_user",
                            "name_show": "示例用户"
                        }
                    },
                    {
                        "tid": 1004,
                        "pid": 2004,
                        "fname": "示例吧",
                        "title": "同名路人portrait不符",
                        "content": "其他人的帖子",
                        "author": {
                            "user_name": "demo_real_user",
                            "name_show": "示例用户",
                            "portrait": "tb.1.cafebabe.OtherUser00002"
                        }
                    }
                ]
            }
        });
        let found = global_user_posts(&resp, "demo_real_user", "示例用户", target_portrait);
        let tids: Vec<i64> = found.iter().map(|i| i.tid).collect();
        assert_eq!(tids, vec![1001, 1002]);
    }

    #[test]
    fn global_user_posts_extracts_nested_forum_info_name_and_id() {
        let target_portrait = "tb.1.deadbeef.TargetUser0001";
        let resp = serde_json::json!({
            "data": {
                "post_list": [
                    {
                        "tid": 9001,
                        "pid": 9002,
                        "forum_info": { "forum_id": 777, "forum_name": "嵌套测试吧" },
                        "title": "嵌套吧名测试",
                        "content": "正文",
                        "author": { "user_name": "u", "name_show": "n", "portrait": target_portrait }
                    }
                ]
            }
        });
        let found = global_user_posts(&resp, "u", "n", target_portrait);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].fid, 777);
        assert_eq!(found[0].fname, "嵌套测试");
    }

    #[test]
    fn forum_search_results_parses_suggestion_query_match_and_fpic() {
        let resp = serde_json::json!({
            "query_match": {
                "search_data": [
                    {
                        "forum_id": 12345,
                        "fname": "Rust",
                        "fpic": "https://imgsa.baidu.com/forum/pic/item/demo.jpg",
                        "member_num": 4200,
                        "thread_num": 1500
                    }
                ]
            }
        });
        let items = forum_search_results(&resp);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].fid, 12345);
        assert_eq!(items[0].fname, "Rust");
        assert_eq!(
            items[0].avatar_url,
            "https://imgsa.baidu.com/forum/pic/item/demo.jpg"
        );
    }
}
