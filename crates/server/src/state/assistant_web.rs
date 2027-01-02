//! AI 助手联网搜索与公开网页正文抓取（仅当预设开启 `webSearch` 开关时可用）
//!
//! - 主搜索后端：DuckDuckGo Lite 静态 HTML（零 API Key、零 JS、无需反爬绕过）
//! - 自动降级后端（海外/国内弱网或主源无命中时）：Wikipedia MediaWiki API（中/英）+ 百度百科开放卡片 API
//! - `fetch_web_page` 具备严格 SSRF 防护：仅允许 http/https，解析 DNS 后拦截回环、内网、链路本地与云元数据网段，
//!   同时禁止重定向跳入内网地址。
//! - 零新增第三方 crate 依赖（仅复用 `reqwest` / `serde_json` / `tokio`）。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use reqwest::Url;
use serde_json::{Value, json};

const BROWSER_UA: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Mobile Safari/537.36";
const APP_UA: &str = concat!(
    "TiebaPrime/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/ry-Adam/tieba-prime)"
);
const MAX_FETCH_BYTES: usize = 512 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

fn build_http_client(user_agent: &str, follow_redirects: bool) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(Duration::from_secs(6))
        .user_agent(user_agent);
    if !follow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    builder.build().map_err(|e| anyhow!("初始化 HTTP 客户端失败：{e}"))
}

#[derive(Debug, Clone)]
pub struct WebSearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub source: &'static str,
}

/// 执行联网搜索：优先 DuckDuckGo Lite，主源不可达或无命中时自动回退至维基百科与百度百科。
pub async fn run_web_search(query: &str, limit: usize) -> Result<(String, Value)> {
    let q = query.trim();
    if q.is_empty() {
        bail!("搜索关键词不能为空");
    }
    let limit = limit.clamp(1, 10);

    let mut hits: Vec<WebSearchHit> = Vec::new();
    let mut backends_tried: Vec<&'static str> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    backends_tried.push("duckduckgo_lite");
    match search_ddg_lite(q, limit).await {
        Ok(items) if !items.is_empty() => {
            hits.extend(items);
        }
        Ok(_) => {}
        Err(e) => {
            tracing::debug!("web_search duckduckgo_lite 失败：{e}");
            errors.push(format!("duckduckgo_lite: {e}"));
        }
    }

    if hits.len() < 3 {
        let (wiki_res, baike_res) = tokio::join!(
            search_wikipedia(q, limit.min(5)),
            search_baidu_baike(q),
        );
        backends_tried.push("wikipedia");
        match wiki_res {
            Ok(items) => hits.extend(items),
            Err(e) => errors.push(format!("wikipedia: {e}")),
        }
        backends_tried.push("baidu_baike");
        match baike_res {
            Ok(Some(item)) => hits.push(item),
            Ok(None) => {}
            Err(e) => errors.push(format!("baidu_baike: {e}")),
        }
    }

    let mut seen_urls = std::collections::HashSet::new();
    hits.retain(|h| {
        let key = h.url.trim().to_ascii_lowercase();
        !key.is_empty() && seen_urls.insert(key)
    });
    hits.truncate(limit);

    let items_json: Vec<Value> = hits
        .iter()
        .map(|h| {
            json!({
                "title": h.title,
                "url": h.url,
                "snippet": h.snippet,
                "source": h.source,
            })
        })
        .collect();

    let summary = if hits.is_empty() {
        format!("联网搜索「{q}」未找到公开结果")
    } else {
        format!("联网搜索「{q}」命中 {} 条公开结果", hits.len())
    };
    let payload = json!({
        "query": q,
        "count": hits.len(),
        "results": items_json,
        "backends": backends_tried,
        "errors": if hits.is_empty() { Value::from(errors) } else { Value::Array(Vec::new()) },
    });
    Ok((summary, payload))
}

async fn search_ddg_lite(query: &str, limit: usize) -> Result<Vec<WebSearchHit>> {
    let client = build_http_client(BROWSER_UA, true)?;
    let url = Url::parse_with_params("https://lite.duckduckgo.com/lite/", &[("q", query)])?;
    let resp = client
        .get(url)
        .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("HTTP {}", resp.status());
    }
    let body = read_bounded_text(resp, MAX_FETCH_BYTES).await?;
    Ok(parse_ddg_lite_html(&body, limit))
}

/// 纯标准库解析 DuckDuckGo Lite HTML 的 `result-link` 与 `result-snippet`
pub(crate) fn parse_ddg_lite_html(html: &str, limit: usize) -> Vec<WebSearchHit> {
    let mut links: Vec<(String, String)> = Vec::new();
    let mut snippets: Vec<String> = Vec::new();

    // 1. 提取 <a ... class="...result-link..." ...>...</a>
    let mut scan = html;
    while let Some(a_pos) = find_ascii_ci(scan, "<a") {
        let after_a = &scan[a_pos..];
        let Some(tag_end) = after_a.find('>') else {
            break;
        };
        let open_tag = &after_a[..=tag_end];
        let rest = &after_a[tag_end + 1..];
        let Some(close_rel) = find_ascii_ci(rest, "</a>") else {
            break;
        };
        let inner = &rest[..close_rel];
        scan = &rest[close_rel + 4..];

        if find_ascii_ci(open_tag, "result-link").is_some()
            && let Some(raw_href) = extract_attr(open_tag, "href")
        {
            let clean_url = unwrap_ddg_redirect(&decode_html_entities(&raw_href));
            let title = clean_inline_html(inner);
            if !title.is_empty()
                && (clean_url.starts_with("http://") || clean_url.starts_with("https://"))
            {
                links.push((clean_url, title));
            }
        }
    }

    // 2. 提取 <td ... class="...result-snippet..." ...>...</td>
    let mut scan_td = html;
    while let Some(td_pos) = find_ascii_ci(scan_td, "<td") {
        let after_td = &scan_td[td_pos..];
        let Some(tag_end) = after_td.find('>') else {
            break;
        };
        let open_tag = &after_td[..=tag_end];
        let rest = &after_td[tag_end + 1..];
        let Some(close_rel) = find_ascii_ci(rest, "</td>") else {
            break;
        };
        let inner = &rest[..close_rel];
        scan_td = &rest[close_rel + 5..];

        if find_ascii_ci(open_tag, "result-snippet").is_some() {
            snippets.push(clean_inline_html(inner));
        }
    }

    links
        .into_iter()
        .enumerate()
        .take(limit)
        .map(|(idx, (url, title))| WebSearchHit {
            title,
            url,
            snippet: snippets.get(idx).cloned().unwrap_or_default(),
            source: "web",
        })
        .collect()
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    h.windows(n.len())
        .position(|w| w.eq_ignore_ascii_case(n))
}

fn extract_attr(tag: &str, attr_name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let name_bytes = attr_name.as_bytes();
    let mut i = 0;
    while i + name_bytes.len() < bytes.len() {
        if bytes[i..i + name_bytes.len()].eq_ignore_ascii_case(name_bytes) {
            let prev_ok = i == 0 || bytes[i - 1].is_ascii_whitespace();
            if prev_ok {
                let mut j = i + name_bytes.len();
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'=' {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                        let quote = bytes[j];
                        let start = j + 1;
                        if let Some(end_rel) = bytes[start..].iter().position(|&b| b == quote) {
                            return Some(tag[start..start + end_rel].to_string());
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn unwrap_ddg_redirect(raw: &str) -> String {
    let normalized = if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw.to_string()
    };
    if let Ok(parsed) = Url::parse(&normalized) {
        for (k, v) in parsed.query_pairs() {
            if k == "uddg" && (v.starts_with("http://") || v.starts_with("https://")) {
                return v.into_owned();
            }
        }
    }
    normalized
}

fn percent_encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

async fn search_wikipedia(query: &str, limit: usize) -> Result<Vec<WebSearchHit>> {
    let client = build_http_client(APP_UA, true)?;
    let is_cjk = query.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
    let host = if is_cjk {
        "zh.wikipedia.org"
    } else {
        "en.wikipedia.org"
    };
    let limit_str = limit.to_string();
    let url = Url::parse_with_params(
        &format!("https://{host}/w/api.php"),
        &[
            ("action", "query"),
            ("list", "search"),
            ("srsearch", query),
            ("utf8", "1"),
            ("format", "json"),
            ("srlimit", &limit_str),
        ],
    )?;
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        bail!("HTTP {}", resp.status());
    }
    let val: Value = resp.json().await?;
    let mut out = Vec::new();
    if let Some(arr) = val
        .get("query")
        .and_then(|q| q.get("search"))
        .and_then(Value::as_array)
    {
        for item in arr.iter().take(limit) {
            let title = item.get("title").and_then(Value::as_str).unwrap_or("").trim();
            if title.is_empty() {
                continue;
            }
            let snippet = clean_inline_html(
                item.get("snippet").and_then(Value::as_str).unwrap_or(""),
            );
            let encoded = percent_encode_path_segment(&title.replace(' ', "_"));
            out.push(WebSearchHit {
                title: title.to_string(),
                url: format!("https://{host}/wiki/{encoded}"),
                snippet,
                source: "wikipedia",
            });
        }
    }
    Ok(out)
}

async fn search_baidu_baike(query: &str) -> Result<Option<WebSearchHit>> {
    let clean_key = query.trim();
    if clean_key.is_empty() || clean_key.chars().count() > 24 {
        return Ok(None);
    }
    let client = build_http_client(APP_UA, true)?;
    let url = Url::parse_with_params(
        "https://baike.baidu.com/api/openapi/BaikeLemmaCardApi",
        &[
            ("scope", "103"),
            ("format", "json"),
            ("appid", "379020"),
            ("bk_key", clean_key),
        ],
    )?;
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: Value = resp.json().await?;
    let title = val.get("title").and_then(Value::as_str).unwrap_or("").trim();
    let desc = val
        .get("abstract")
        .and_then(Value::as_str)
        .or_else(|| val.get("desc").and_then(Value::as_str))
        .unwrap_or("")
        .trim();
    let link = val.get("url").and_then(Value::as_str).unwrap_or("").trim();
    if title.is_empty() || desc.is_empty() || link.is_empty() {
        return Ok(None);
    }
    Ok(Some(WebSearchHit {
        title: title.to_string(),
        url: link.to_string(),
        snippet: truncate_chars(desc, 260),
        source: "baidu_baike",
    }))
}

/// 抓取公开网页纯文本正文（带严格 SSRF 校验与最多 3 跳安全重定向）
pub async fn run_fetch_web_page(raw_url: &str, max_chars: usize) -> Result<(String, Value)> {
    let max_chars = max_chars.clamp(400, 10_000);
    let mut current = parse_and_validate_public_url(raw_url).await?;
    let client = build_http_client(BROWSER_UA, false)?;

    let mut hops = 0usize;
    let resp = loop {
        let r = client
            .get(current.clone())
            .header("Accept", "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5")
            .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
            .send()
            .await?;
        if r.status().is_redirection() {
            hops += 1;
            if hops > 3 {
                bail!("网页重定向次数过多");
            }
            let loc = r
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| anyhow!("网页重定向缺少 Location"))?;
            let next = current.join(loc)?;
            current = parse_and_validate_public_url(next.as_str()).await?;
            continue;
        }
        break r;
    };

    if !resp.status().is_success() {
        bail!("抓取网页失败：HTTP {}", resp.status());
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !content_type.is_empty()
        && !content_type.contains("text/")
        && !content_type.contains("json")
        && !content_type.contains("xml")
        && !content_type.contains("xhtml")
    {
        bail!("不支持抓取非文本类型的网页资源（{content_type}）");
    }

    let raw = read_bounded_text(resp, MAX_FETCH_BYTES).await?;
    let (title, body) = extract_readable_text(&raw, max_chars);
    let summary = if title.is_empty() {
        format!("已读取网页正文（{} 字）", body.chars().count())
    } else {
        format!(
            "已读取网页「{}」（{} 字）",
            truncate_chars(&title, 40),
            body.chars().count()
        )
    };
    Ok((
        summary,
        json!({
            "url": current.as_str(),
            "title": title,
            "content": body,
        }),
    ))
}

async fn parse_and_validate_public_url(raw: &str) -> Result<Url> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|e| anyhow!("无效网址：{e}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => bail!("仅支持 http/https 公开网页，不允许协议：{other}"),
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow!("网址缺少主机名"))?
        .to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        bail!("不允许访问本机或局域网地址");
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            bail!("不允许访问内网、回环或保留网段地址");
        }
        return Ok(parsed);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    let addrs = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|e| anyhow!("域名解析失败：{e}"))?;
    let mut resolved_any = false;
    for sock in addrs {
        resolved_any = true;
        if is_forbidden_ip(sock.ip()) {
            bail!("目标域名解析到内网或保留网段地址，已拒绝访问");
        }
    }
    if !resolved_any {
        bail!("目标域名未解析到可用地址");
    }
    Ok(parsed)
}

pub(crate) fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

fn is_forbidden_ipv4(v4: Ipv4Addr) -> bool {
    let [a, b, _, _] = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0)
        || (a == 198 && (b == 18 || b == 19))
}

fn is_forbidden_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_forbidden_ipv4(mapped);
    }
    let seg0 = v6.segments()[0];
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || (seg0 & 0xfe00) == 0xfc00
        || (seg0 & 0xffc0) == 0xfe80
}

async fn read_bounded_text(mut resp: reqwest::Response, max_bytes: usize) -> Result<String> {
    let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
    while let Some(chunk) = resp.chunk().await? {
        let remain = max_bytes.saturating_sub(buf.len());
        if remain == 0 {
            break;
        }
        let take = chunk.len().min(remain);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= max_bytes {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn strip_tag_blocks(input: &str, tag: &str) -> String {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = find_ascii_ci(rest, &open_pat) {
        out.push_str(&rest[..start]);
        let after = &rest[start + open_pat.len()..];
        let boundary_ok = after
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/');
        if !boundary_ok {
            out.push_str(&rest[start..start + open_pat.len()]);
            rest = after;
            continue;
        }
        if let Some(end_rel) = find_ascii_ci(after, &close_pat) {
            out.push(' ');
            rest = &after[end_rel + close_pat.len()..];
        } else {
            break;
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn extract_readable_text(html: &str, max_chars: usize) -> (String, String) {
    let title = find_ascii_ci(html, "<title")
        .and_then(|start| {
            let after = &html[start..];
            let gt = after.find('>')?;
            let inner = &after[gt + 1..];
            let end = find_ascii_ci(inner, "</title>")?;
            Some(clean_inline_html(&inner[..end]))
        })
        .unwrap_or_default();

    let mut cleaned = html.to_string();
    for tag in ["script", "style", "noscript", "svg", "iframe", "nav", "footer", "header"] {
        cleaned = strip_tag_blocks(&cleaned, tag);
    }

    let mut raw_text = String::with_capacity(cleaned.len() / 2);
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in cleaned.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let tag_name = tag_buf
                    .trim_start_matches('/')
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('/')
                    .to_ascii_lowercase();
                if matches!(
                    tag_name.as_str(),
                    "p" | "div" | "br" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                        | "section" | "article" | "blockquote"
                ) {
                    raw_text.push('\n');
                } else {
                    raw_text.push(' ');
                }
                tag_buf.clear();
            } else if tag_buf.len() < 48 {
                tag_buf.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else {
            raw_text.push(ch);
        }
    }

    let decoded = decode_html_entities(&raw_text);
    let mut lines = Vec::new();
    for line in decoded.lines() {
        let compact: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !compact.is_empty() {
            lines.push(compact);
        }
    }
    let text = truncate_chars(&lines.join("\n"), max_chars);
    (title, text)
}

fn clean_inline_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
                out.push(' ');
            }
        } else if ch == '<' {
            in_tag = true;
        } else {
            out.push(ch);
        }
    }
    let decoded = decode_html_entities(&out);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&mdash;", "—")
        .replace("&hellip;", "…")
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ddg_lite_unwraps_uddg_and_extracts_snippets() {
        let sample = r#"
        <table>
          <tr><td><a rel="nofollow" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fhearthstone.huijiwiki.com%2Fwiki%2FCard%2F42395&amp;rut=abc" class='result-link'>萨隆苦囚 - 炉石传说中文维基</a></td></tr>
          <tr><td class='result-snippet'>登场 <b>这还得熬多久</b>…… How long can this go on?</td></tr>
        </table>
        "#;
        let hits = parse_ddg_lite_html(sample, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "萨隆苦囚 - 炉石传说中文维基");
        assert_eq!(
            hits[0].url,
            "https://hearthstone.huijiwiki.com/wiki/Card/42395"
        );
        assert!(hits[0].snippet.contains("这还得熬多久"));
    }

    #[test]
    fn ssrf_blocks_private_loopback_and_metadata_ips() {
        assert!(is_forbidden_ip("127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("10.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("192.168.1.5".parse().unwrap()));
        assert!(is_forbidden_ip("169.254.169.254".parse().unwrap()));
        assert!(is_forbidden_ip("100.64.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("::1".parse().unwrap()));
        assert!(is_forbidden_ip("fe80::1".parse().unwrap()));
        assert!(is_forbidden_ip("fc00::1".parse().unwrap()));
        assert!(!is_forbidden_ip("93.184.216.34".parse().unwrap()));
        assert!(!is_forbidden_ip(
            "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()
        ));
    }

    #[test]
    fn extract_readable_text_strips_scripts_and_tags() {
        let html = "<html><head><title>测试标题 &amp; 副标</title><style>body{color:red}</style></head><body><script>alert(1)</script><h1>正标题</h1><p>第一段内容。</p><p>第二段内容。</p></body></html>";
        let (title, body) = extract_readable_text(html, 500);
        assert_eq!(title, "测试标题 & 副标");
        assert!(!body.contains("alert(1)"));
        assert!(!body.contains("color:red"));
        assert!(body.contains("第一段内容。"));
        assert!(body.contains("第二段内容。"));
    }
}
