use super::*;

pub fn forum(v: &Value) -> Result<Forum> {
    let fid = num(&v["id"]);
    let fname = string(&v["name"]);
    if fid <= 0 || fname.is_empty() {
        return Err(TiebaError::NotFound("贴吧"));
    }
    Ok(Forum {
        fid,
        fname,
        avatar_url: string(&v["avatar"]),
        slogan: string(&v["slogan"]),
        member_num: num(&v["member_num"]),
        post_num: num(&v["post_num"]),
        thread_num: num(&v["thread_num"]),
        nav_tabs: Vec::new(),
        bawu_role: BawuRole::None,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: None,
        is_pinned: false,
        patrol_enabled: false,
        active_preset_id: None,
        updated_at: Utc::now(),
    })
}

/// 将 protobuf `FeedForum` 的真实关注数 / 贴子数 / 主题数传递到领域模型 `Forum`。
#[cfg(test)]
pub fn feed_forum(f: &w::FeedForum) -> Forum {
    Forum {
        fid: f.id,
        fname: f.name.clone(),
        avatar_url: String::new(),
        slogan: String::new(),
        member_num: i64::from(f.member_num.max(0)),
        post_num: i64::from(f.post_num.max(0)),
        thread_num: i64::from(f.thread_num.max(0)),
        nav_tabs: Vec::new(),
        bawu_role: BawuRole::None,
        mod_check_status: ModCheckStatus::Confirmed,
        managed_by_account_id: None,
        is_pinned: false,
        patrol_enabled: false,
        active_preset_id: None,
        updated_at: Utc::now(),
    }
}

/// 解析 `/mg/f/getFrsData` 返回的贴吧真实关注数 / 贴子数 / 主题数及分类导航页签。
pub fn forum_meta_fallback(v: &Value) -> Option<(i64, i64, i64, Vec<ForumNavTab>)> {
    for k in ["errno", "no"] {
        if let Some(raw) = v.get(k)
            && string(raw).parse::<i64>().is_ok_and(|code| code != 0)
        {
            return None;
        }
    }
    let data = v.get("data").filter(|d| d.is_object()).unwrap_or(v);
    let forum = &data["forum"];
    let member_num = num(&forum["member_num"]).max(0);
    let post_num = num(&forum["post_num"]).max(0);
    let thread_num = num(&forum["thread_num"]).max(0);

    let mut nav_tabs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let tab_arrays = [
        data["nav_tab_info"].as_array(),
        data["nav_tab_info"]["tab_list"].as_array(),
        data["nav_tab_info"]["menu"].as_array(),
        data["frs_tab_info"].as_array(),
    ];
    for arr in tab_arrays.into_iter().flatten() {
        for tab in arr {
            let tab_id = num(&tab["tab_id"]).max(num(&tab["id"]));
            let tab_name = {
                let s = string(&tab["tab_name"]);
                if !s.trim().is_empty() {
                    s.trim().to_string()
                } else {
                    string(&tab["name"]).trim().to_string()
                }
            };
            if tab_name.is_empty() || !seen.insert((tab_id, tab_name.clone())) {
                continue;
            }
            let tab_type = num(&tab["tab_type"]) as i32;
            let is_general_tab = num(&tab["is_general_tab"]) != 0
                || tab.get("is_general_tab").and_then(Value::as_bool) == Some(true);
            nav_tabs.push(ForumNavTab {
                tab_id,
                tab_name,
                tab_type,
                is_general_tab,
            });
        }
        if !nav_tabs.is_empty() {
            break;
        }
    }

    if member_num == 0 && post_num == 0 && thread_num == 0 && nav_tabs.is_empty() {
        return None;
    }
    Some((member_num, post_num, thread_num, nav_tabs))
}

/// 解析 `/mg/f/getFrsData` JSON 响应中的完整吧元信息（含精华子分类与等级经验）。
#[allow(dead_code)]
pub fn forum_feed_meta_from_json(v: &Value) -> tieba_prime_domain::ForumFeedMeta {
    let meta = forum_meta_fallback(v);
    let f = v
        .get("forum")
        .or_else(|| v.pointer("/data/forum"))
        .filter(|x| x.is_object());
    let mut good_classifies = Vec::new();
    if let Some(arr) = f
        .and_then(|fo| fo.get("good_classify"))
        .and_then(Value::as_array)
    {
        for c in arr {
            let class_id = num(&c["class_id"]).max(num(&c["id"])) as i32;
            let class_name = {
                let s = string(&c["class_name"]).trim().to_string();
                if s.is_empty() {
                    string(&c["name"]).trim().to_string()
                } else {
                    s
                }
            };
            if !class_name.is_empty()
                && !good_classifies.iter().any(|x: &tieba_prime_domain::ForumGoodClassify| {
                    x.class_id == class_id && x.class_name == class_name
                })
            {
                good_classifies.push(tieba_prime_domain::ForumGoodClassify {
                    class_id,
                    class_name,
                });
            }
        }
    }
    let slogan = f
        .map(|fo| string(&fo["slogan"]).trim().to_string())
        .filter(|s| !s.is_empty());
    let user_level = f.and_then(|fo| {
        let level_id = num(&fo["level_id"]) as i32;
        if level_id <= 0 {
            return None;
        }
        Some(tieba_prime_domain::ForumUserLevel {
            level_id,
            level_name: string(&fo["level_name"]).trim().to_string(),
            cur_score: num(&fo["cur_score"]).max(0) as i32,
            levelup_score: num(&fo["levelup_score"]).max(0) as i32,
        })
    });
    let avatar_url = f.and_then(|fo| {
        [&fo["avatar"], &fo["forum_avatar"], &fo["small_avatar"]]
            .into_iter()
            .map(string)
            .map(|s| s.trim().to_string())
            .find(|s| !s.is_empty())
    });
    let (member_num, raw_post_num, raw_thread_num, nav_tabs) = match meta {
        Some((m, p, t, tabs)) => (
            (m > 0).then_some(m),
            (p > 0).then_some(p),
            (t > 0).then_some(t),
            tabs,
        ),
        None => (None, None, None, Vec::new()),
    };
    let (post_num, thread_num) =
        if tieba_prime_domain::is_placeholder_forum_stats(raw_post_num, raw_thread_num) {
            (None, None)
        } else {
            (raw_post_num, raw_thread_num)
        };
    tieba_prime_domain::ForumFeedMeta {
        nav_tabs,
        good_classifies,
        member_num,
        post_num,
        thread_num,
        slogan,
        avatar_url,
        user_level,
    }
}

/// 从 JSON 帖子/记录对象中尽可能提取吧 ID（兼容 `forum_id`、`fid`、`forum_info`、`forum`）。
pub fn extract_forum_id_json(row: &Value) -> i64 {
    for candidate in [
        &row["forum_id"],
        &row["fid"],
        &row["forum_info"]["forum_id"],
        &row["forum_info"]["fid"],
        &row["forum_info"]["id"],
        &row["forum"]["forum_id"],
        &row["forum"]["fid"],
        &row["forum"]["id"],
    ] {
        let id = num(candidate);
        if id > 0 {
            return id;
        }
    }
    0
}

/// 从 JSON 帖子/记录对象中尽可能提取非空吧名（兼容 `forum_name`、`fname`、`forum_info.forum_name` 等）。
pub fn extract_forum_name_json(row: &Value) -> String {
    for candidate in [
        &row["forum_name"],
        &row["fname"],
        &row["forum_info"]["forum_name"],
        &row["forum_info"]["fname"],
        &row["forum_info"]["name"],
        &row["forum"]["forum_name"],
        &row["forum"]["fname"],
        &row["forum"]["name"],
    ] {
        let s = string(candidate);
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::new()
}

