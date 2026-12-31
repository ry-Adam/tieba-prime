use super::*;

pub fn bawu_role(name: &str) -> BawuRole {
    match name {
        "manager" | "profess_admin" | "fourth_admin" | "admin" | "吧主" => BawuRole::Admin,
        "assist" | "小吧主" => BawuRole::Manager,
        "" | "0" | "none" | "unknown" => BawuRole::None,
        _ => BawuRole::Assistant,
    }
}

pub fn team(groups: &[w::Group]) -> Vec<BawuMember> {
    let mut list = Vec::new();
    for g in groups {
        for m in &g.role_info {
            let role = bawu_role(if m.role_name.is_empty() {
                g.role_name.as_str()
            } else {
                m.role_name.as_str()
            });
            if role == BawuRole::None {
                continue;
            }
            list.push(BawuMember {
                user_id: m.user_id,
                portrait: clean(&m.portrait),
                user_name: clean_user_name(&m.user_name),
                nick_name: m.name_show.clone(),
                role,
            });
        }
    }
    list
}

pub(super) fn find_bawu_log_time_span(s: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    for i in 0..len {
        if !bytes[i].is_ascii_digit() {
            continue;
        }
        // 形如 `2025-12-30 12:58` 或 `2025-12-30 12:58:01`
        if i + 16 <= len
            && bytes[i..i + 4].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 4] == b'-'
            && bytes[i + 5..i + 7].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 7] == b'-'
            && bytes[i + 8..i + 10].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 10] == b' '
            && bytes[i + 11..i + 13].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 13] == b':'
            && bytes[i + 14..i + 16].iter().all(|b| b.is_ascii_digit())
        {
            let mut end = i + 16;
            if end + 3 <= len
                && bytes[end] == b':'
                && bytes[end + 1..end + 3].iter().all(|b| b.is_ascii_digit())
            {
                end += 3;
            }
            return Some((i, end));
        }
        // 形如 `12月30日 12:58` 或 `1月5日 09:08`
        let mut p = i;
        while p < len && p - i < 2 && bytes[p].is_ascii_digit() {
            p += 1;
        }
        if p == i || !s[p..].starts_with('月') {
            continue;
        }
        p += '月'.len_utf8();
        let day_start = p;
        while p < len && p - day_start < 2 && bytes[p].is_ascii_digit() {
            p += 1;
        }
        if p == day_start || !s[p..].starts_with('日') {
            continue;
        }
        p += '日'.len_utf8();
        while p < len && bytes[p] == b' ' {
            p += 1;
        }
        if p + 5 <= len
            && bytes[p..p + 2].iter().all(|b| b.is_ascii_digit())
            && bytes[p + 2] == b':'
            && bytes[p + 3..p + 5].iter().all(|b| b.is_ascii_digit())
        {
            return Some((i, p + 5));
        }
    }
    None
}

pub(super) fn is_raw_portrait(s: &str) -> bool {
    let t = s.trim();
    t.starts_with("tb.1.") && t.len() > 8 && !t.contains(char::is_whitespace)
}

/// 规整吧务日志的展示目标与详情摘要：
/// - 避免原始 `tb.1.xxx` 直接作为标题展示；
/// - 将粘连的 `用户名：xxx昵称：yyy12月30日 12:58正文` 拆分为清晰的展示名、原帖时间与内容摘要；
/// - 同步剥离 `(_ImageToUpload_)` 等上传占位符。
pub fn normalize_bawu_log_item(item: &mut BawuLogItem) {
    let raw_detail = clean_feed_excerpt(&item.detail);
    if raw_detail.is_empty() {
        item.detail.clear();
        return;
    }

    let mut work = raw_detail.as_str();
    let mut user_name = String::new();
    let mut nick_name = String::new();
    let mut post_time = String::new();

    if let Some(after_un) = work.strip_prefix("用户名：").or_else(|| work.strip_prefix("用户名:")) {
        if let Some(nick_pos) = after_un.find("昵称：").or_else(|| after_un.find("昵称:")) {
            user_name = after_un[..nick_pos].trim().to_string();
            let after_nick_label = after_un[nick_pos..]
                .strip_prefix("昵称：")
                .or_else(|| after_un[nick_pos..].strip_prefix("昵称:"))
                .unwrap_or("");
            if let Some((t_start, t_end)) = find_bawu_log_time_span(after_nick_label) {
                nick_name = after_nick_label[..t_start].trim().to_string();
                post_time = after_nick_label[t_start..t_end].trim().to_string();
                work = after_nick_label[t_end..].trim();
            } else {
                let mut parts = after_nick_label.trim().splitn(2, char::is_whitespace);
                nick_name = parts.next().unwrap_or_default().trim().to_string();
                work = parts.next().unwrap_or_default().trim();
            }
        } else if let Some((t_start, t_end)) = find_bawu_log_time_span(after_un) {
            user_name = after_un[..t_start].trim().to_string();
            post_time = after_un[t_start..t_end].trim().to_string();
            work = after_un[t_end..].trim();
        }
    } else if let Some(after_nick) = work.strip_prefix("昵称：").or_else(|| work.strip_prefix("昵称:")) {
        if let Some((t_start, t_end)) = find_bawu_log_time_span(after_nick) {
            nick_name = after_nick[..t_start].trim().to_string();
            post_time = after_nick[t_start..t_end].trim().to_string();
            work = after_nick[t_end..].trim();
        }
    } else if let Some((t_start, t_end)) = find_bawu_log_time_span(work) {
        let prefix = work[..t_start].trim();
        let suffix = work[t_end..].trim();
        if !prefix.is_empty() && !suffix.is_empty() {
            post_time = work[t_start..t_end].trim().to_string();
            work = suffix;
            if is_raw_portrait(&item.target) && prefix.chars().count() <= 32 {
                nick_name = prefix.to_string();
            }
        }
    }

    let display_author = match (nick_name.is_empty(), user_name.is_empty()) {
        (false, false) if nick_name != user_name => format!("{nick_name}（{user_name}）"),
        (false, _) => nick_name,
        (true, false) => user_name,
        (true, true) => String::new(),
    };

    if is_raw_portrait(&item.target) && !display_author.is_empty() {
        item.target = display_author;
    }

    let clean_body = work.trim();
    item.detail = match (clean_body.is_empty(), post_time.is_empty()) {
        (false, false) => format!("{clean_body} · {post_time}"),
        (false, true) => clean_body.to_string(),
        (true, false) => format!("发帖时间 {post_time}"),
        (true, true) => {
            if raw_detail == item.target {
                String::new()
            } else {
                raw_detail
            }
        }
    };
}

/// 批量规整吧务日志列表。
pub fn normalize_bawu_logs(items: &mut [BawuLogItem]) {
    for item in items {
        normalize_bawu_log_item(item);
    }
}

pub fn appeal(v: &Value) -> Result<UnblockAppeal> {
    let appeal_id = num(&v["appeal_id"]);
    if appeal_id <= 0 {
        return Err(TiebaError::Protocol("申诉编号"));
    }
    let raw_operator = string(&v["operate_man"]);
    let punisher_name = recover_lossless_gbk_mojibake(&raw_operator).unwrap_or(raw_operator);
    Ok(UnblockAppeal {
        appeal_id,
        user_id: num(&v["user_id"]),
        portrait: clean(&string(&v["portrait"])),
        nick_name: string(&v["user"]["name_show"]),
        appeal_reason: string(&v["appeal_reason"]),
        punisher_name,
        punish_day: num(&v["punish_day_num"]).try_into().unwrap_or_default(),
        punish_reason: string(&v["punish_reason"]),
        appeal_time: num(&v["appeal_time"]),
    })
}

