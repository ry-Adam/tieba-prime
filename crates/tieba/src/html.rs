use crate::{Result, TiebaError, UserTarget, parse, parse_user_target};
use chrono::NaiveDateTime;
use scraper::{ElementRef, Html, Selector};
use tieba_prime_domain::{BanListEntry, BawuLogItem, ForumBlacklistEntry, RecycleBinItem};

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("固定选择器")
}
fn text(e: ElementRef<'_>) -> String {
    e.text().collect::<String>().trim().into()
}
fn time(s: &str) -> Result<i64> {
    let s = s.split_whitespace().collect::<String>();
    NaiveDateTime::parse_from_str(&s, "%Y-%m-%d%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(&s, "%Y-%m-%d%H:%M:%S"))
        .map(|t| t.and_utc().timestamp() - 8 * 3600)
        .map_err(|_| TiebaError::Protocol("吧务操作时间"))
}
fn portrait(e: ElementRef<'_>) -> Option<String> {
    if let Some(href) = e.attr("href") {
        if let Ok(UserTarget::Portrait(p)) = parse_user_target(href) {
            let cleaned = parse::clean_portrait(&p);
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
        if let Some(p) = extract_portrait_from_url(href) {
            return Some(p);
        }
    }
    for attr_name in ["attr-portrait", "data-portrait", "portrait"] {
        if let Some(raw) = e.attr(attr_name) {
            let cleaned = parse::clean_portrait(raw);
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    if let Some(field) = e.attr("data-field")
        && let Some(p) = extract_portrait_from_json(field)
    {
        return Some(p);
    }
    None
}

fn extract_tb_portrait_token(raw: &str) -> Option<String> {
    let mut rest = raw;
    while let Some(idx) = rest.find("tb.") {
        let candidate_full = &rest[idx..];
        let end = candidate_full
            .find(|c: char| {
                !c.is_ascii_alphanumeric() && !matches!(c, '.' | '_' | '-')
            })
            .unwrap_or(candidate_full.len());
        let token = candidate_full[..end].trim_end_matches('.');
        let mut parts = token.splitn(3, '.');
        let prefix = parts.next();
        let ver = parts.next();
        let id = parts.next();
        if prefix == Some("tb")
            && ver.is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            && id.is_some_and(|s| !s.is_empty())
        {
            return Some(parse::clean_portrait(token));
        }
        rest = &rest[idx + 3..];
    }
    None
}

fn extract_portrait_from_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // 优先匹配显式 `portrait=` 查询参数
    for sep in ["?portrait=", "&portrait="] {
        if let Some((_, tail)) = trimmed.split_once(sep) {
            let val = tail
                .split(['&', '#', '"', '\'', ' '])
                .next()
                .unwrap_or_default();
            let cleaned = parse::clean_portrait(val);
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    // 头像 CDN `/portrait/item/<id>?t=...` 或 `/portraitn/item/<id>?t=...`
    if trimmed.contains("/portrait/item/") || trimmed.contains("/portraitn/item/") {
        let cleaned = parse::clean_portrait(trimmed);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    // 通用 `/home/main?id=tb.1...` 等 URL 中内嵌的 tb.<digits>.<id>
    extract_tb_portrait_token(trimmed)
}

fn extract_portrait_from_json(raw: &str) -> Option<String> {
    let decoded = raw.replace("&quot;", "\"");
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded)
        && let Some(s) = v.get("portrait").and_then(serde_json::Value::as_str)
    {
        let cleaned = parse::clean_portrait(s);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    extract_tb_portrait_token(&decoded)
}

fn extract_row_portrait(row: ElementRef<'_>, action_link: ElementRef<'_>) -> String {
    if let Some(p) = portrait(action_link) {
        return p;
    }
    for el in row.select(&sel("[attr-portrait], [data-portrait], [portrait]")) {
        for attr_name in ["attr-portrait", "data-portrait", "portrait"] {
            if let Some(raw) = el.attr(attr_name) {
                let cleaned = parse::clean_portrait(raw);
                if !cleaned.is_empty() {
                    return cleaned;
                }
            }
        }
    }
    for el in row.select(&sel("a[href]")) {
        if let Some(p) = portrait(el) {
            return p;
        }
    }
    for el in row.select(&sel("[data-field]")) {
        if let Some(field) = el.attr("data-field")
            && let Some(p) = extract_portrait_from_json(field)
        {
            return p;
        }
    }
    for img in row.select(&sel("img")) {
        for attr_name in ["src", "data-original", "data-src"] {
            if let Some(src) = img.attr(attr_name)
                && let Some(p) = extract_portrait_from_url(src)
            {
                return p;
            }
        }
    }
    String::new()
}

pub fn blocks(html: &str) -> Result<Vec<BanListEntry>> {
    let doc = Html::parse_fragment(html);
    let mut list = Vec::new();
    for row in doc.select(&sel("li")) {
        let a = row
            .select(&sel("a[attr-uid]"))
            .next()
            .ok_or(TiebaError::Protocol("封禁用户"))?;
        let attr = |k| a.attr(k).unwrap_or_default();
        let ts = row
            .select(&sel(".block_list_item_time"))
            .next()
            .ok_or(TiebaError::Protocol("封禁时间"))?;
        list.push(BanListEntry {
            user_id: attr("attr-uid")
                .parse()
                .map_err(|_| TiebaError::Protocol("封禁用户编号"))?,
            user_name: attr("attr-un").into(),
            nick_name: attr("attr-nn").into(),
            portrait: extract_row_portrait(row, a),
            day: attr("attr-blockday")
                .parse()
                .map_err(|_| TiebaError::Protocol("封禁天数"))?,
            block_time: time(&text(ts))?,
        });
    }
    Ok(list)
}

pub fn logs(html: &str, kind: &str, fid: i64, page: u32) -> Result<Vec<BawuLogItem>> {
    let doc = Html::parse_document(html);
    let body = doc
        .select(&sel("tbody"))
        .next()
        .ok_or(TiebaError::Protocol("吧务日志，请检查账号权限"))?;
    let mut out = Vec::new();
    for (i, row) in body.select(&sel("tr")).enumerate() {
        let cells: Vec<_> = row.select(&sel("td")).collect();
        if cells.len() == 1 && cells[0].attr("colspan").is_some() {
            continue;
        }
        let (action, operator, detail) = if kind == "post" { (1, 2, 0) } else { (2, 4, 3) };
        if cells.len() < operator + 2 {
            return Err(TiebaError::Protocol("日志列"));
        }
        let target = cells[0]
            .select(&sel("a"))
            .find_map(portrait)
            .unwrap_or_else(|| text(cells[0]));
        out.push(BawuLogItem {
            id: format!("{kind}-{fid}-{page}-{i}"),
            log_type: kind.into(),
            operator: text(cells[operator]),
            target,
            action: text(cells[action]),
            detail: text(cells[detail]),
            operated_at: time(&text(cells[operator + 1]))?,
        });
    }
    Ok(out)
}

pub fn recycle_bin(html: &str, fid: i64) -> Result<Vec<RecycleBinItem>> {
    let doc = Html::parse_document(html);
    let mut out = Vec::new();
    for row in doc.select(&sel("tbody tr, li.recycle_item, tr[data-tid]")) {
        let cells: Vec<_> = row.select(&sel("td")).collect();
        if cells.len() == 1 && cells[0].attr("colspan").is_some() {
            continue;
        }
        let tid = row
            .attr("data-tid")
            .or_else(|| row.select(&sel("[data-tid]")).next().and_then(|e| e.attr("data-tid")))
            .and_then(|v| v.parse::<i64>().ok())
            .or_else(|| {
                row.select(&sel("a[href*='/p/']")).next().and_then(|a| {
                    let href = a.attr("href")?;
                    let after = href.split("/p/").nth(1)?;
                    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
                    digits.parse::<i64>().ok()
                })
            })
            .unwrap_or(0);
        if tid <= 0 {
            continue;
        }
        let pid = row
            .attr("data-pid")
            .or_else(|| row.select(&sel("[data-pid]")).next().and_then(|e| e.attr("data-pid")))
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|v| *v > 0);
        let title = cells
            .first()
            .map(|c| text(*c))
            .unwrap_or_else(|| row.select(&sel(".title, a")).next().map(text).unwrap_or_default());
        let content = cells
            .get(1)
            .map(|c| text(*c))
            .unwrap_or_else(|| title.clone());
        let author_name = cells
            .get(2)
            .map(|c| text(*c))
            .unwrap_or_default();
        let author_portrait = row
            .select(&sel("a"))
            .find_map(portrait)
            .unwrap_or_default();
        let operator = cells.get(3).map(|c| text(*c)).unwrap_or_default();
        let deleted_at = cells
            .get(4)
            .and_then(|c| time(&text(*c)).ok())
            .unwrap_or(0);
        out.push(RecycleBinItem {
            fid,
            tid,
            pid,
            title,
            content,
            author_name,
            author_portrait,
            operator,
            deleted_at,
            is_thread: pid.is_none(),
        });
    }
    Ok(out)
}

pub fn blacklist(html: &str) -> Result<Vec<ForumBlacklistEntry>> {
    let doc = Html::parse_document(html);
    let mut out = Vec::new();
    for row in doc.select(&sel("tbody tr, li.black_list_item, tr[data-uid]")) {
        let cells: Vec<_> = row.select(&sel("td")).collect();
        if cells.len() == 1 && cells[0].attr("colspan").is_some() {
            continue;
        }
        let user_id = row
            .attr("data-uid")
            .or_else(|| row.select(&sel("[attr-uid]")).next().and_then(|e| e.attr("attr-uid")))
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        let link = row.select(&sel("a")).next();
        let portrait_val = link
            .and_then(portrait)
            .or_else(|| {
                row.select(&sel("[attr-portrait]"))
                    .next()
                    .and_then(|e| e.attr("attr-portrait"))
                    .map(|p| parse::clean(p.trim()))
            })
            .unwrap_or_default();
        let nick_name = link
            .map(text)
            .filter(|s| !s.is_empty())
            .or_else(|| cells.first().map(|c| text(*c)))
            .unwrap_or_default();
        if user_id <= 0 && portrait_val.is_empty() && nick_name.is_empty() {
            continue;
        }
        let user_name = row
            .select(&sel("[attr-un]"))
            .next()
            .and_then(|e| e.attr("attr-un"))
            .unwrap_or(&nick_name)
            .to_string();
        let operator = cells.get(1).map(|c| text(*c)).unwrap_or_default();
        let added_at = cells
            .get(2)
            .and_then(|c| time(&text(*c)).ok())
            .unwrap_or(0);
        out.push(ForumBlacklistEntry {
            user_id,
            user_name,
            nick_name,
            portrait: portrait_val,
            added_at,
            operator,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mobile_blocks_and_pc_logs() {
        let list=blocks(r#"<ul><li><a attr-uid="12" attr-un="user" attr-nn="小&amp;鱼" attr-blockday="90"></a><span class="block_list_item_time">2025-01-01 08:00</span></li></ul>"#).unwrap();
        assert_eq!(
            (list[0].day, list[0].block_time, list[0].nick_name.as_str()),
            (90, 1735689600, "小&鱼")
        );
        let list=logs(r#"<table><tr><td><a href="/home/main?id=tb.1.u">昵称</a></td><td></td><td>封禁</td><td>1天</td><td>吧主</td><td>2025-01-01 08:00</td></tr></table>"#,"user",1,1).unwrap();
        assert_eq!(list[0].target, "tb.1.u");
        assert!(logs("<html>请登录</html>", "post", 1, 1).is_err());
    }

    #[test]
    fn blocks_clean_portrait_and_parse_seconds() {
        let list = blocks(
            r#"<ul><li><a attr-uid="12" attr-un="u" attr-nn="n" attr-portrait="tb.1.clean?t=123" attr-blockday="3"></a><span class="block_list_item_time">2025-01-01 08:00:30</span></li></ul>"#,
        )
        .unwrap();
        assert_eq!(list[0].portrait, "tb.1.clean");
        assert_eq!(list[0].block_time, 1735689630);
    }

    #[test]
    fn blocks_extract_portrait_from_sibling_links_data_attrs_and_avatars() {
        let html = r#"<ul>
          <li>
            <a class="user" href="/home/main?id=tb.1.fromhref.abc&amp;fr=pb">甲</a>
            <a class="j_unblock" attr-uid="11" attr-un="u1" attr-nn="甲" attr-blockday="1">解封</a>
            <span class="block_list_item_time">2025-01-01 08:00:30</span>
          </li>
          <li>
            <span class="avatar" data-portrait="tb.1.fromdata?t=12345"></span>
            <a class="j_unblock" attr-uid="12" attr-un="u2" attr-nn="乙" attr-blockday="3">解封</a>
            <span class="block_list_item_time">2025-01-01 08:00:30</span>
          </li>
          <li>
            <div class="meta" data-field='{"portrait":"tb.1.fromjson?t=999"}'></div>
            <a class="j_unblock" attr-uid="13" attr-un="u3" attr-nn="丙" attr-blockday="10">解封</a>
            <span class="block_list_item_time">2025-01-01 08:00:30</span>
          </li>
          <li>
            <img src="https://gss0.bdstatic.com/6LZ1dD3d1sgCo2Kml5_Y_D3/sys/portrait/item/tb.1.fromimg.xyz?t=777" />
            <a class="j_unblock" attr-uid="14" attr-un="u4" attr-nn="丁" attr-blockday="1">解封</a>
            <span class="block_list_item_time">2025-01-01 08:00:30</span>
          </li>
          <li>
            <a class="other" href="/mo/q/bawublock?fid=123">无关链接</a>
            <a class="j_unblock" attr-uid="15" attr-un="u5" attr-nn="戊" attr-blockday="1">解封</a>
            <span class="block_list_item_time">2025-01-01 08:00:30</span>
          </li>
        </ul>"#;
        let list = blocks(html).unwrap();
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].portrait, "tb.1.fromhref.abc");
        assert_eq!(list[1].portrait, "tb.1.fromdata");
        assert_eq!(list[2].portrait, "tb.1.fromjson");
        assert_eq!(list[3].portrait, "tb.1.fromimg.xyz");
        assert_eq!(list[4].portrait, "");
    }
}
