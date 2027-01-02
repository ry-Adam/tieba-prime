//! 通用贴吧链接与短链解析接口 (`POST /api/links/resolve`)
//!
//! - 支持从多句分享文本/口令中提取首个贴吧/百度链接或自定义协议
//! - 支持 UTF-8 优先、GBK/GB18030 回退的百分号解码
//! - 支持本地解包 `jump2.bdimg.com/safecheck/index?url=...`
//! - 支持 `com.baidu.tieba://unidispatch/*`、`tbopen://`、`tieba://`、`tiebaprime://`
//! - 仅在非 `fixture_mode` 下对严格白名单域名执行只读短链重定向展开，复用 `system.rs` DNS/IP SSRF 防护

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Duration;

use axum::{Json, extract::State, http::header};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::routes::system::{is_forbidden_outbound_ip, resolve_and_validate_public_addrs};
use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

const MAX_INPUT_BYTES: usize = 8192;
const MAX_HOPS: u8 = 5;
const TOTAL_RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);
const RESOLVE_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36";

const ALLOWED_EXACT_HOSTS: &[&str] = &[
    "tieba.baidu.com",
    "c.tieba.baidu.com",
    "wapp.baidu.com",
    "tiebac.baidu.com",
    "m.tieba.com",
    "jump2.bdimg.com",
    "jump.bdimg.com",
    "tieba.baidu.com.cn",
    "mbd.baidu.com",
    "mr.baidu.com",
    "dwz.cn",
    "tb.cn",
];

const ALLOWED_HOST_SUFFIXES: &[&str] = &[".tieba.baidu.com", ".bdimg.com"];

const SHORT_LINK_HOSTS: &[&str] = &["dwz.cn", "tb.cn", "mr.baidu.com", "mbd.baidu.com"];

const CUSTOM_SCHEMES: &[&str] = &[
    "com.baidu.tieba://",
    "tbopen://",
    "tiebaprime://",
    "tieba://",
];

const DANGEROUS_SCHEME_PREFIXES: &[&str] =
    &["javascript:", "data:", "file:", "vbscript:", "blob:"];

#[derive(Debug, Deserialize)]
pub struct ResolveLinkRequest {
    #[serde(alias = "url")]
    pub input: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedLinkKind {
    Thread,
    Forum,
    User,
    Search,
    Hottopic,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResolvedLink {
    pub raw: String,
    pub resolved_url: Option<String>,
    pub kind: ResolvedLinkKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tid: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cid: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub see_lz: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kw: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fid: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub portrait: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tieba_uid: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    pub hops: u8,
}

impl ResolvedLink {
    fn unknown(raw: impl Into<String>) -> Self {
        Self {
            raw: raw.into(),
            resolved_url: None,
            kind: ResolvedLinkKind::Unknown,
            tid: None,
            pid: None,
            cid: None,
            see_lz: None,
            kw: None,
            fid: None,
            tab: None,
            portrait: None,
            username: None,
            tieba_uid: None,
            uid: None,
            query: None,
            topic: None,
            hops: 0,
        }
    }

    fn with_meta(mut self, raw: String, resolved_url: Option<String>, hops: u8) -> Self {
        self.raw = raw;
        self.resolved_url = resolved_url;
        self.hops = hops;
        self
    }

    fn is_known(&self) -> bool {
        self.kind != ResolvedLinkKind::Unknown
    }
}

/// `POST /api/links/resolve` — 解析任意贴吧链接、分享口令、自定义协议或官方短链
pub async fn resolve_link(
    State(state): State<AppState>,
    Json(req): Json<ResolveLinkRequest>,
) -> ApiResult<ResolvedLink> {
    if req.input.len() > MAX_INPUT_BYTES {
        return Err(ApiError::bad_request("链接文本过长，最多支持 8192 字节"));
    }
    let result = resolve_link_with_mode(&req.input, state.config.fixture_mode).await;
    ok_json(result)
}

async fn resolve_link_with_mode(input: &str, fixture_mode: bool) -> ResolvedLink {
    let raw = input.trim().to_string();
    if raw.is_empty() || starts_with_dangerous_scheme(&raw) {
        return ResolvedLink::unknown(raw);
    }

    let Some(candidate) = extract_candidate_url(&raw) else {
        return ResolvedLink::unknown(raw);
    };

    if starts_with_dangerous_scheme(&candidate) {
        return ResolvedLink::unknown(raw);
    }

    if is_custom_scheme(&candidate) {
        return parse_custom_scheme_recursive(&candidate, 0)
            .unwrap_or_else(|| ResolvedLink::unknown(raw.clone()))
            .with_meta(raw, Some(candidate), 0);
    }

    let Ok(initial_url) = Url::parse(&candidate) else {
        return ResolvedLink::unknown(raw);
    };

    if !is_allowed_http_url(&initial_url) {
        return ResolvedLink::unknown(raw);
    }

    // 1. 先尝试本地 safecheck 解包与直接解析（不发起任何网络请求）
    let (local_url, local_hops, local_custom, local_rejected) =
        unwrap_local_safecheck(initial_url, 0);
    if local_rejected {
        return ResolvedLink::unknown(raw);
    }
    if let Some(custom) = local_custom {
        let mut parsed = parse_custom_scheme_recursive(&custom, local_hops)
            .unwrap_or_else(|| ResolvedLink::unknown(raw.clone()));
        parsed.raw = raw;
        parsed.resolved_url = Some(custom);
        parsed.hops = local_hops;
        return parsed;
    }

    if let Some(parsed) = parse_http_tieba_url(&local_url) {
        return parsed.with_meta(raw, Some(local_url.to_string()), local_hops);
    }

    // 2. fixture_mode 下严禁外网请求，仅走确定性本地短链映射
    if fixture_mode {
        if let Some((mock_target, extra_hops)) = resolve_fixture_short_link(&local_url) {
            let hops = local_hops.saturating_add(extra_hops).min(MAX_HOPS);
            if let Ok(target_url) = Url::parse(mock_target)
                && is_allowed_http_url(&target_url)
                && let Some(parsed) = parse_http_tieba_url(&target_url)
            {
                return parsed.with_meta(raw, Some(target_url.to_string()), hops);
            }
        }
        return ResolvedLink::unknown(raw);
    }

    // 3. 在线模式：仅对允许列表内的短链域名（或尚未识别出目标的贴吧域名）做严格 SSRF 防护只读重定向展开
    if !should_expand_via_network(&local_url) || local_hops >= MAX_HOPS {
        return ResolvedLink::unknown(raw);
    }

    match tokio::time::timeout(
        TOTAL_RESOLVE_TIMEOUT,
        expand_redirects_safely(local_url, local_hops),
    )
    .await
    {
        Ok(Some(mut resolved)) => {
            resolved.raw = raw;
            resolved
        }
        _ => ResolvedLink::unknown(raw),
    }
}

fn should_expand_via_network(url: &Url) -> bool {
    let Some(host) = normalized_host(url) else {
        return false;
    };
    SHORT_LINK_HOSTS.contains(&host.as_str()) || is_allowed_host(&host)
}

fn starts_with_dangerous_scheme(s: &str) -> bool {
    let compact: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .take(24)
        .collect::<String>()
        .to_ascii_lowercase();
    DANGEROUS_SCHEME_PREFIXES
        .iter()
        .any(|prefix| compact.starts_with(prefix))
}

fn is_custom_scheme(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    CUSTOM_SCHEMES.iter().any(|p| lower.starts_with(p))
}

fn normalized_host(url: &Url) -> Option<String> {
    let h = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if h.is_empty() { None } else { Some(h) }
}

/// 严格校验主机名是否属于贴吧/百度/短链允许列表，拒绝直连 IP、localhost 与内网域名。
pub(crate) fn is_allowed_host(raw_host: &str) -> bool {
    let host = raw_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        let _ = is_forbidden_outbound_ip(ip);
        return false;
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return false;
    }
    if ALLOWED_EXACT_HOSTS.contains(&host.as_str()) {
        return true;
    }
    ALLOWED_HOST_SUFFIXES.iter().any(|suffix| {
        host.len() > suffix.len() && host.ends_with(suffix) && !host[..host.len() - suffix.len()].ends_with('.')
    })
}

/// 严格校验 HTTP(S) URL：禁止认证信息、非 80/443 端口、IP 字面量及非白名单域名。
pub(crate) fn is_allowed_http_url(url: &Url) -> bool {
    let scheme = url.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if let Some(port) = url.port()
        && port != 80
        && port != 443
    {
        return false;
    }
    normalized_host(url).is_some_and(|h| is_allowed_host(&h))
}

fn is_url_terminator(ch: char) -> bool {
    ch.is_whitespace()
        || ch.is_control()
        || matches!(
            ch,
            '<' | '>'
                | '"'
                | '\''
                | '`'
                | '，'
                | '。'
                | '；'
                | '！'
                | '？'
                | '、'
                | '：'
                | '（'
                | '）'
                | '【'
                | '】'
                | '「'
                | '」'
                | '『'
                | '』'
                | '《'
                | '》'
                | '“'
                | '”'
                | '‘'
                | '’'
        )
}

fn trim_trailing_url_punct(mut s: &str) -> &str {
    while let Some(last) = s.chars().next_back() {
        let should_trim = matches!(last, '.' | ',' | ';' | ':' | ']' | '}' | '!' | '?')
            || (last == ')' && s.matches(')').count() > s.matches('(').count());
        if should_trim {
            s = &s[..s.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    s
}

/// 从任意单链接或多句分享文本/口令中提取首个贴吧/百度/自定义协议候选 URL；
/// 若未命中允许列表，则回退为首个 URL（后续会安全判定为 `unknown`）。
fn extract_candidate_url(text: &str) -> Option<String> {
    let mut first_any: Option<String> = None;
    let lower = text.to_ascii_lowercase();
    let lower_bytes = lower.as_bytes();
    let mut i = 0usize;

    let scheme_prefixes: &[&str] = &[
        "com.baidu.tieba://",
        "tbopen://",
        "tiebaprime://",
        "tieba://",
        "https://",
        "http://",
    ];

    while i < lower_bytes.len() {
        let mut matched: Option<&str> = None;
        for &prefix in scheme_prefixes {
            if lower_bytes[i..].starts_with(prefix.as_bytes()) {
                // 确保协议不是另一个单词或危险协议的后缀
                let prev_ok = i == 0
                    || !text[..i]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
                if prev_ok {
                    matched = Some(prefix);
                    break;
                }
            }
        }
        if let Some(prefix) = matched {
            let start = i;
            let mut end = start + prefix.len();
            while end < text.len() {
                let Some(ch) = text.get(end..).and_then(|s| s.chars().next()) else {
                    break;
                };
                if is_url_terminator(ch) {
                    break;
                }
                end += ch.len_utf8();
            }
            let cand = trim_trailing_url_punct(&text[start..end]).to_string();
            if !cand.is_empty() {
                if is_custom_scheme(&cand) {
                    return Some(cand);
                }
                if let Ok(u) = Url::parse(&cand)
                    && is_allowed_http_url(&u)
                {
                    return Some(cand);
                }
                if first_any.is_none() {
                    first_any = Some(cand);
                }
            }
            i = end.max(start + 1);
            continue;
        }
        // 按 UTF-8 字符边界推进
        let ch_len = text[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    if let Some(url) = first_any {
        return Some(url);
    }

    // 兜底：识别裸域名（例如 `tieba.baidu.com/p/12345` 或 `dwz.cn/fixture-thread-1`）
    for host in ALLOWED_EXACT_HOSTS {
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find(host) {
            let start = search_from + rel;
            let after_host = start + host.len();
            let prev_ok = start == 0
                || !text[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '/' | '@' | '-' | '_'));
            let next_ok = after_host == text.len()
                || text[after_host..]
                    .chars()
                    .next()
                    .is_some_and(|c| matches!(c, '/' | '?' | '#'));
            if prev_ok && next_ok {
                let mut end = after_host;
                while end < text.len() {
                    let Some(ch) = text.get(end..).and_then(|s| s.chars().next()) else {
                        break;
                    };
                    if is_url_terminator(ch) {
                        break;
                    }
                    end += ch.len_utf8();
                }
                let bare = trim_trailing_url_punct(&text[start..end]);
                return Some(format!("https://{bare}"));
            }
            search_from = after_host;
        }
    }

    None
}

fn is_safecheck_url(url: &Url) -> bool {
    let Some(host) = normalized_host(url) else {
        return false;
    };
    let is_jump_host =
        host == "jump2.bdimg.com" || host == "jump.bdimg.com" || host.ends_with(".bdimg.com");
    is_jump_host && url.path().to_ascii_lowercase().contains("safecheck")
}

/// 本地解包 `jump2.bdimg.com/safecheck/index?url=...`（无需网络）。
/// 返回 `(当前URL, 累计跳数, 若解包出自定义协议, 是否因危险/越界域名被拒绝)`。
fn unwrap_local_safecheck(initial: Url, initial_hops: u8) -> (Url, u8, Option<String>, bool) {
    let mut current = initial;
    let mut hops = initial_hops;

    while hops < MAX_HOPS && is_safecheck_url(&current) {
        let params = parse_raw_query_map(current.query());
        let Some(raw_target) = first_non_empty(&params, &["url", "target", "jumpurl"]) else {
            break;
        };
        let mut target = raw_target.trim().to_string();
        // 处理偶发双重编码
        if !target.contains("://") && target.to_ascii_lowercase().contains("%3a%2f%2f") {
            target = decode_percent_utf8_or_gbk(&target, false);
        }
        if starts_with_dangerous_scheme(&target) {
            return (current, hops, None, true);
        }
        if is_custom_scheme(&target) {
            return (current, hops.saturating_add(1), Some(target), false);
        }
        let Ok(next_url) = Url::parse(&target) else {
            return (current, hops, None, true);
        };
        if !is_allowed_http_url(&next_url) {
            return (current, hops, None, true);
        }
        hops = hops.saturating_add(1);
        current = next_url;
    }

    (current, hops, None, false)
}

fn resolve_fixture_short_link(url: &Url) -> Option<(&'static str, u8)> {
    let host = normalized_host(url)?;
    let path = url.path().trim_end_matches('/');
    match (host.as_str(), path) {
        ("dwz.cn", "/fixture-thread-1")
        | ("tb.cn", "/fixture-thread-1")
        | ("mr.baidu.com", "/fixture-thread-1") => Some(("https://tieba.baidu.com/p/3001", 1)),
        ("dwz.cn", "/fixture-thread-2") => Some(("https://tieba.baidu.com/p/3002", 1)),
        ("dwz.cn", "/fixture-forum-1") => {
            Some(("https://tieba.baidu.com/f?kw=%E5%9F%8E%E5%B8%82%E6%BC%AB%E6%B8%B8&fid=1001", 1))
        }
        ("dwz.cn", "/fixture-user-1") => Some((
            "https://tieba.baidu.com/home/main?id=tb.1.fixture&un=%E6%97%A0%E5%90%8D%E8%A1%8C%E8%80%85",
            1,
        )),
        _ => None,
    }
}

async fn expand_redirects_safely(initial_url: Url, initial_hops: u8) -> Option<ResolvedLink> {
    let mut current = initial_url;
    let mut hops = initial_hops;

    loop {
        if hops >= MAX_HOPS {
            break;
        }
        if !is_allowed_http_url(&current) {
            return None;
        }
        let host = normalized_host(&current)?;
        let port = current
            .port_or_known_default()
            .unwrap_or(if current.scheme() == "https" { 443 } else { 80 });
        let addrs = resolve_and_validate_public_addrs(&host, port).await.ok()?;
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(4))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .use_rustls_tls()
            .resolve_to_addrs(&host, &addrs)
            .build()
            .ok()?;

        // 绝不附带 Cookie、Authorization 或任何账号凭证
        let resp = client
            .get(current.clone())
            .header(header::USER_AGENT, RESOLVE_USER_AGENT)
            .send()
            .await
            .ok()?;

        if !resp.status().is_redirection() {
            break;
        }
        let loc = resp.headers().get(header::LOCATION)?.to_str().ok()?.trim();
        if loc.is_empty() || starts_with_dangerous_scheme(loc) {
            return None;
        }
        hops = hops.saturating_add(1);

        if is_custom_scheme(loc) {
            let mut parsed = parse_custom_scheme_recursive(loc, hops)?;
            parsed.resolved_url = Some(loc.to_string());
            parsed.hops = hops;
            return Some(parsed);
        }

        let next_url = current.join(loc).ok()?;
        if !is_allowed_http_url(&next_url) {
            return None;
        }

        let (unwrapped, total_hops, custom_opt, rejected) = unwrap_local_safecheck(next_url, hops);
        if rejected {
            return None;
        }
        if let Some(custom) = custom_opt {
            let mut parsed = parse_custom_scheme_recursive(&custom, total_hops)?;
            parsed.resolved_url = Some(custom);
            parsed.hops = total_hops;
            return Some(parsed);
        }
        if let Some(parsed) = parse_http_tieba_url(&unwrapped) {
            return Some(parsed.with_meta(String::new(), Some(unwrapped.to_string()), total_hops));
        }

        current = unwrapped;
        hops = total_hops;
    }

    parse_http_tieba_url(&current)
        .map(|parsed| parsed.with_meta(String::new(), Some(current.to_string()), hops))
}

/// 解析 HTTP(S) 贴吧页面 URL（仅做本地结构化解析）。
fn parse_http_tieba_url(url: &Url) -> Option<ResolvedLink> {
    let path = url.path();
    let path_lower = path.to_ascii_lowercase();
    let params = parse_raw_query_map(url.query());
    let fragment = url.fragment();

    // 1. /p/<tid>
    if let Some(rest) = path_lower.strip_prefix("/p/") {
        let seg = rest.split('/').next().unwrap_or("");
        let tid_str = seg.strip_suffix(".html").unwrap_or(seg);
        if let Some(tid) = parse_positive_i64(tid_str) {
            let mut out = ResolvedLink::unknown(url.as_str());
            out.kind = ResolvedLinkKind::Thread;
            out.tid = Some(tid);
            out.pid = first_i64(&params, &["pid", "post_id"]).or_else(|| parse_fragment_pid(fragment));
            out.cid = first_i64(&params, &["cid", "comment_id"]);
            out.see_lz = first_bool(&params, &["see_lz", "lz", "only_lz"]);
            out.kw = first_non_empty(&params, &["kw", "fname", "forum_name"]);
            out.fid = first_i64(&params, &["fid", "forum_id"]);
            return Some(out);
        }
    }

    // 2. /f/search/*
    if path_lower.starts_with("/f/search") {
        let query = first_non_empty(&params, &["qw", "word", "query", "q"]);
        let kw = first_non_empty(&params, &["kw", "fname"]);
        if query.is_some() || kw.is_some() {
            let mut out = ResolvedLink::unknown(url.as_str());
            out.kind = ResolvedLinkKind::Search;
            out.query = query;
            out.kw = kw;
            out.fid = first_i64(&params, &["fid", "forum_id"]);
            return Some(out);
        }
    }

    // 3. /hottopic/*
    if let Some(rest) = path_lower.strip_prefix("/hottopic/") {
        let mut out = ResolvedLink::unknown(url.as_str());
        out.kind = ResolvedLinkKind::Hottopic;
        out.topic = first_non_empty(&params, &["topic_name", "name", "topic", "word", "topic_id"])
            .or_else(|| {
                let raw_rest = &path["/hottopic/".len()..];
                let tail = raw_rest
                    .split('/')
                    .rfind(|s| !s.is_empty() && !matches!(*s, "browse" | "hottopic"))?;
                let decoded = decode_percent_utf8_or_gbk(tail, false);
                (!decoded.trim().is_empty()).then_some(decoded)
            })
            .or_else(|| {
                let trimmed = rest.trim_matches('/');
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            });
        return Some(out);
    }

    // 4. /home/main 或用户主页路径
    if path_lower.starts_with("/home/") || path_lower.starts_with("/i/sys/user_json") {
        let portrait = first_non_empty(&params, &["id", "portrait"]);
        let username = first_non_empty(&params, &["un", "username", "user_name", "nick"]);
        let tieba_uid = first_i64(&params, &["tieba_uid", "tuid"]);
        let uid = first_i64(&params, &["uid", "user_id"]);
        if portrait.is_some() || username.is_some() || tieba_uid.is_some() || uid.is_some() {
            let mut out = ResolvedLink::unknown(url.as_str());
            out.kind = ResolvedLinkKind::User;
            out.portrait = portrait;
            out.username = username;
            out.tieba_uid = tieba_uid;
            out.uid = uid;
            return Some(out);
        }
    }

    // 5. /f, /f/good, /mo/q/m, /m, /share/thread, /index/tbwise/*
    if matches!(
        path_lower.trim_end_matches('/'),
        "/f" | "/f/good" | "/mo/q/m" | "/mo/q/checkurl" | "/mo/q/post" | "/m" | "/share/thread"
    ) || path_lower.starts_with("/index/tbwise/")
    {
        if let Some(tid) = first_i64(&params, &["kz", "tid", "thread_id"]) {
            let mut out = ResolvedLink::unknown(url.as_str());
            out.kind = ResolvedLinkKind::Thread;
            out.tid = Some(tid);
            out.pid = first_i64(&params, &["pid", "post_id"]).or_else(|| parse_fragment_pid(fragment));
            out.cid = first_i64(&params, &["cid", "comment_id"]);
            out.see_lz = first_bool(&params, &["see_lz", "lz", "only_lz"]);
            out.kw = first_non_empty(&params, &["kw", "fname", "forum_name"]);
            out.fid = first_i64(&params, &["fid", "forum_id"]);
            return Some(out);
        }
        let kw = first_non_empty(&params, &["kw", "fname", "forum_name"]);
        let fid = first_i64(&params, &["fid", "forum_id"]);
        if kw.is_some() || fid.is_some() {
            let mut out = ResolvedLink::unknown(url.as_str());
            out.kind = ResolvedLinkKind::Forum;
            out.kw = kw;
            out.fid = fid;
            out.tab = first_non_empty(&params, &["tab"]).or_else(|| {
                (path_lower.trim_end_matches('/') == "/f/good").then(|| "good".to_string())
            });
            return Some(out);
        }
    }

    // 6. 泛用参数兜底（如 /mo/q/... 携带 kz/tid/obj_param2）
    if let Some(tid) = first_i64(&params, &["kz", "tid", "thread_id"]) {
        let mut out = ResolvedLink::unknown(url.as_str());
        out.kind = ResolvedLinkKind::Thread;
        out.tid = Some(tid);
        out.pid = first_i64(&params, &["pid", "post_id"]).or_else(|| parse_fragment_pid(fragment));
        out.cid = first_i64(&params, &["cid", "comment_id"]);
        out.see_lz = first_bool(&params, &["see_lz", "lz", "only_lz"]);
        out.kw = first_non_empty(&params, &["kw", "fname", "forum_name"]);
        out.fid = first_i64(&params, &["fid", "forum_id"]);
        return Some(out);
    }

    None
}

fn parse_custom_scheme_recursive(raw: &str, depth: u8) -> Option<ResolvedLink> {
    if depth > MAX_HOPS || starts_with_dangerous_scheme(raw) {
        return None;
    }

    let url = Url::parse(raw).ok()?;
    let scheme = url.scheme().to_ascii_lowercase();
    if !matches!(
        scheme.as_str(),
        "com.baidu.tieba" | "tbopen" | "tieba" | "tiebaprime"
    ) {
        return None;
    }

    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let path = url.path();
    let path_lower = path.to_ascii_lowercase();
    let mut params = parse_raw_query_map(url.query());

    // 合并嵌套的 obj_param2 / extra 参数（支持 URL 编码 JSON 或 query string）
    let mut nested_urls: Vec<String> = Vec::new();
    for key in ["obj_param2", "extra", "param", "params"] {
        if let Some(val) = params.get(key).cloned() {
            merge_nested_params(&val, &mut params, &mut nested_urls);
        }
    }
    for key in ["jumpurl", "url", "target", "redirect_url", "h5_url"] {
        if let Some(val) = params.get(key).cloned() {
            nested_urls.push(val);
        }
    }

    // 处理 unidispatch 动作
    if host == "unidispatch" {
        let action = path_lower.trim_matches('/');
        if action == "webview" {
            return resolve_nested_targets(&nested_urls, depth);
        }
        return parse_action_params(action, &params, &nested_urls, depth);
    }

    // 处理 tbopen:// 包装链接（通常把真实目标放在 jumpurl / url / extra 里）
    if scheme == "tbopen" {
        if let Some(res) = resolve_nested_targets(&nested_urls, depth) {
            return Some(res);
        }
        return parse_http_tieba_url(&url);
    }

    // 处理 tieba:// / tiebaprime:// 短协议
    if host == "p" || host == "thread" || host == "pb" {
        let seg = path.trim_matches('/');
        let tid = parse_positive_i64(seg).or_else(|| first_i64(&params, &["tid", "kz", "thread_id"]));
        if let Some(tid) = tid {
            let mut out = ResolvedLink::unknown(raw);
            out.kind = ResolvedLinkKind::Thread;
            out.tid = Some(tid);
            out.pid = first_i64(&params, &["pid", "post_id"]).or_else(|| parse_fragment_pid(url.fragment()));
            out.cid = first_i64(&params, &["cid", "comment_id"]);
            out.see_lz = first_bool(&params, &["see_lz", "lz", "only_lz"]);
            out.kw = first_non_empty(&params, &["kw", "fname", "forum_name"]);
            out.fid = first_i64(&params, &["fid", "forum_id"]);
            return Some(out);
        }
    }
    if host == "f" || host == "forum" || host == "frs" {
        let seg = path.trim_matches('/');
        let mut out = ResolvedLink::unknown(raw);
        out.kind = ResolvedLinkKind::Forum;
        if !seg.is_empty() {
            if let Some(fid) = parse_positive_i64(seg) {
                out.fid = Some(fid);
            } else {
                out.kw = Some(decode_percent_utf8_or_gbk(seg, false));
            }
        }
        out.kw = first_non_empty(&params, &["kw", "fname", "forum_name"]).or(out.kw);
        out.fid = first_i64(&params, &["fid", "forum_id"]).or(out.fid);
        out.tab = first_non_empty(&params, &["tab"]);
        if out.kw.is_some() || out.fid.is_some() {
            return Some(out);
        }
    }
    if host == "user" || host == "usercenter" {
        let seg = path.trim_matches('/');
        let mut out = ResolvedLink::unknown(raw);
        out.kind = ResolvedLinkKind::User;
        if !seg.is_empty() {
            out.portrait = Some(decode_percent_utf8_or_gbk(seg, false));
        }
        out.portrait = first_non_empty(&params, &["portrait", "id"]).or(out.portrait);
        out.username = first_non_empty(&params, &["un", "username", "user_name", "nick"]);
        out.tieba_uid = first_i64(&params, &["tieba_uid", "tuid"]);
        out.uid = first_i64(&params, &["uid", "user_id"]);
        if out.portrait.is_some()
            || out.username.is_some()
            || out.tieba_uid.is_some()
            || out.uid.is_some()
        {
            return Some(out);
        }
    }
    if host == "search" {
        return parse_action_params("search", &params, &nested_urls, depth);
    }
    if host == "hottopic" {
        let seg = path.trim_matches('/');
        let mut out = ResolvedLink::unknown(raw);
        out.kind = ResolvedLinkKind::Hottopic;
        out.topic = first_non_empty(&params, &["topic_name", "topic", "name", "word", "topic_id"])
            .or_else(|| (!seg.is_empty()).then(|| decode_percent_utf8_or_gbk(seg, false)));
        return Some(out);
    }

    // 尝试解析内嵌路径（如 tieba://home/main?id=... 或 tieba://f?kw=...）
    if let Some(parsed) = parse_http_tieba_url(&url) {
        return Some(parsed);
    }

    // 尝试从 nested URLs 解析
    resolve_nested_targets(&nested_urls, depth)
}

fn parse_action_params(
    action: &str,
    params: &HashMap<String, String>,
    nested_urls: &[String],
    depth: u8,
) -> Option<ResolvedLink> {
    let mut out = ResolvedLink::unknown("");
    match action {
        "pb" | "thread" => {
            let tid = first_i64(params, &["tid", "kz", "thread_id"])?;
            out.kind = ResolvedLinkKind::Thread;
            out.tid = Some(tid);
            out.pid = first_i64(params, &["pid", "post_id"]);
            out.cid = first_i64(params, &["cid", "comment_id"]);
            out.see_lz = first_bool(params, &["see_lz", "lz", "only_lz"]);
            out.kw = first_non_empty(params, &["kw", "fname", "forum_name"]);
            out.fid = first_i64(params, &["fid", "forum_id"]);
            Some(out)
        }
        "frs" | "forum" => {
            let kw = first_non_empty(params, &["kw", "fname", "forum_name"]);
            let fid = first_i64(params, &["fid", "forum_id"]);
            if kw.is_none() && fid.is_none() {
                return resolve_nested_targets(nested_urls, depth);
            }
            out.kind = ResolvedLinkKind::Forum;
            out.kw = kw;
            out.fid = fid;
            out.tab = first_non_empty(params, &["tab"]);
            Some(out)
        }
        "usercenter" | "user" | "profile" => {
            let portrait = first_non_empty(params, &["portrait", "id"]);
            let username = first_non_empty(params, &["un", "username", "user_name", "nick"]);
            let tieba_uid = first_i64(params, &["tieba_uid", "tuid"]);
            let uid = first_i64(params, &["uid", "user_id"]);
            if portrait.is_none() && username.is_none() && tieba_uid.is_none() && uid.is_none() {
                return resolve_nested_targets(nested_urls, depth);
            }
            out.kind = ResolvedLinkKind::User;
            out.portrait = portrait;
            out.username = username;
            out.tieba_uid = tieba_uid;
            out.uid = uid;
            Some(out)
        }
        "search" => {
            let query = first_non_empty(params, &["qw", "word", "query", "q"]);
            let kw = first_non_empty(params, &["kw", "fname", "forum_name"]);
            if query.is_none() && kw.is_none() {
                return resolve_nested_targets(nested_urls, depth);
            }
            out.kind = ResolvedLinkKind::Search;
            out.query = query;
            out.kw = kw;
            out.fid = first_i64(params, &["fid", "forum_id"]);
            Some(out)
        }
        "hottopic" | "topic" => {
            let topic = first_non_empty(params, &["topic_name", "topic", "name", "word", "topic_id"]);
            if topic.is_none() {
                return resolve_nested_targets(nested_urls, depth);
            }
            out.kind = ResolvedLinkKind::Hottopic;
            out.topic = topic;
            Some(out)
        }
        _ => resolve_nested_targets(nested_urls, depth),
    }
}

fn resolve_nested_targets(nested_urls: &[String], depth: u8) -> Option<ResolvedLink> {
    if depth >= MAX_HOPS {
        return None;
    }
    for raw_nested in nested_urls {
        let mut target = raw_nested.trim().to_string();
        if !target.contains("://") && target.to_ascii_lowercase().contains("%3a%2f%2f") {
            target = decode_percent_utf8_or_gbk(&target, false);
        }
        if target.is_empty() || starts_with_dangerous_scheme(&target) {
            continue;
        }
        if is_custom_scheme(&target) {
            if let Some(parsed) = parse_custom_scheme_recursive(&target, depth.saturating_add(1))
                && parsed.is_known()
            {
                return Some(parsed);
            }
            continue;
        }
        if let Ok(u) = Url::parse(&target)
            && is_allowed_http_url(&u)
        {
            let (unwrapped, _, custom_opt, rejected) = unwrap_local_safecheck(u, depth);
            if rejected {
                continue;
            }
            if let Some(c) = custom_opt
                && let Some(parsed) = parse_custom_scheme_recursive(&c, depth.saturating_add(1))
            {
                return Some(parsed);
            }
            if let Some(parsed) = parse_http_tieba_url(&unwrapped) {
                return Some(parsed);
            }
        }
    }
    None
}

fn merge_nested_params(
    raw_value: &str,
    params: &mut HashMap<String, String>,
    nested_urls: &mut Vec<String>,
) {
    let mut candidate = raw_value.trim().to_string();
    // 兼容双重百分号编码（例如 %257B...%257D）
    if !candidate.starts_with('{')
        && !candidate.contains('=')
        && candidate.contains('%')
    {
        candidate = decode_percent_utf8_or_gbk(&candidate, true);
    }

    if candidate.starts_with('{')
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&candidate)
    {
        for (k, v) in map {
            let key = k.to_ascii_lowercase();
            let val_str = match v {
                Value::String(s) => s,
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            if matches!(
                key.as_str(),
                "jumpurl" | "url" | "target" | "redirect_url" | "h5_url"
            ) {
                nested_urls.push(val_str);
            } else {
                params.entry(key).or_insert(val_str);
            }
        }
        return;
    }

    if candidate.contains('=') {
        for (k, v) in parse_raw_query_map(Some(&candidate)) {
            if matches!(
                k.as_str(),
                "jumpurl" | "url" | "target" | "redirect_url" | "h5_url"
            ) {
                nested_urls.push(v);
            } else {
                params.entry(k).or_insert(v);
            }
        }
    }
}

/// 解析原始 query string，严格保留非法 UTF-8 字节以支持 GBK/GB18030 回退解码。
fn parse_raw_query_map(raw_query: Option<&str>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(q) = raw_query else {
        return map;
    };
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_percent_utf8_or_gbk(k, true)
            .trim()
            .to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        let val = decode_percent_utf8_or_gbk(v, true);
        map.entry(key).or_insert(val);
    }
    map
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 百分号解码字节序列：优先 UTF-8，若非合法 UTF-8 则回退 GB18030（兼容 GBK/GB2312）。
pub(crate) fn decode_percent_utf8_or_gbk(raw: &str, plus_as_space: bool) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if plus_as_space && b == b'+' {
            out.push(b' ');
        } else {
            out.push(b);
        }
        i += 1;
    }
    if let Ok(utf8) = std::str::from_utf8(&out) {
        utf8.to_string()
    } else {
        let (decoded, _, _) = encoding_rs::GB18030.decode(&out);
        decoded.into_owned()
    }
}

fn first_non_empty(params: &HashMap<String, String>, keys: &[&str]) -> Option<String> {
    for &key in keys {
        if let Some(val) = params.get(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn parse_positive_i64(s: &str) -> Option<i64> {
    let trimmed = s.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<i64>().ok().filter(|&v| v > 0)
}

fn first_i64(params: &HashMap<String, String>, keys: &[&str]) -> Option<i64> {
    for &key in keys {
        if let Some(val) = params.get(key)
            && let Some(n) = parse_positive_i64(val)
        {
            return Some(n);
        }
    }
    None
}

fn first_bool(params: &HashMap<String, String>, keys: &[&str]) -> Option<bool> {
    for &key in keys {
        if let Some(val) = params.get(key) {
            match val.trim().to_ascii_lowercase().as_str() {
                "1" | "true" => return Some(true),
                "0" | "false" => return Some(false),
                _ => {}
            }
        }
    }
    None
}

fn parse_fragment_pid(fragment: Option<&str>) -> Option<i64> {
    let frag = fragment?.trim();
    if frag.is_empty() {
        return None;
    }
    if let Some(n) = parse_positive_i64(frag) {
        return Some(n);
    }
    for prefix in ["post_content_", "lzl_", "pid=", "p"] {
        if let Some(rest) = frag.strip_prefix(prefix)
            && let Some(n) = parse_positive_i64(rest)
        {
            return Some(n);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use tower::ServiceExt;

    #[test]
    fn decodes_percent_gbk_and_utf8() {
        assert_eq!(decode_percent_utf8_or_gbk("%C9%E3%D3%B0", true), "摄影");
        assert_eq!(
            decode_percent_utf8_or_gbk("%E6%91%84%E5%BD%B1", true),
            "摄影"
        );
        assert_eq!(decode_percent_utf8_or_gbk("hello+world", true), "hello world");
        assert_eq!(decode_percent_utf8_or_gbk("hello+world", false), "hello+world");
    }

    #[tokio::test]
    async fn parses_thread_forum_user_search_and_hottopic_urls() {
        // /p/<tid> with pid, cid, see_lz, and fragment fallback
        let t = resolve_link_with_mode(
            "https://tieba.baidu.com/p/123456789?pid=987654&cid=112233&see_lz=1",
            true,
        )
        .await;
        assert_eq!(t.kind, ResolvedLinkKind::Thread);
        assert_eq!(t.tid, Some(123456789));
        assert_eq!(t.pid, Some(987654));
        assert_eq!(t.cid, Some(112233));
        assert_eq!(t.see_lz, Some(true));
        assert_eq!(t.hops, 0);

        let tf = resolve_link_with_mode("https://tieba.baidu.com/p/456789#778899", true).await;
        assert_eq!(tf.kind, ResolvedLinkKind::Thread);
        assert_eq!(tf.tid, Some(456789));
        assert_eq!(tf.pid, Some(778899));

        // /f?kw=<GBK>&tab=good
        let f_gbk = resolve_link_with_mode(
            "https://tieba.baidu.com/f?kw=%C9%E3%D3%B0&tab=good&fid=42",
            true,
        )
        .await;
        assert_eq!(f_gbk.kind, ResolvedLinkKind::Forum);
        assert_eq!(f_gbk.kw.as_deref(), Some("摄影"));
        assert_eq!(f_gbk.tab.as_deref(), Some("good"));
        assert_eq!(f_gbk.fid, Some(42));

        // /f?kz=<tid>&pid=...
        let fkz = resolve_link_with_mode(
            "https://tieba.baidu.com/f?kz=555666&pid=777&kw=%C9%E3%D3%B0",
            true,
        )
        .await;
        assert_eq!(fkz.kind, ResolvedLinkKind::Thread);
        assert_eq!(fkz.tid, Some(555666));
        assert_eq!(fkz.pid, Some(777));
        assert_eq!(fkz.kw.as_deref(), Some("摄影"));

        // /mo/q/m?kz=<tid>&pid=...
        let mo = resolve_link_with_mode(
            "https://wapp.baidu.com/mo/q/m?kz=998877&pid=665544&see_lz=0",
            true,
        )
        .await;
        assert_eq!(mo.kind, ResolvedLinkKind::Thread);
        assert_eq!(mo.tid, Some(998877));
        assert_eq!(mo.pid, Some(665544));
        assert_eq!(mo.see_lz, Some(false));

        // /home/main?id=tb.1.xxx&un=...
        let u = resolve_link_with_mode(
            "https://tieba.baidu.com/home/main?id=tb.1.abcdef123&un=%C9%E3%D3%B0%CA%A6&tieba_uid=888999&uid=12345",
            true,
        )
        .await;
        assert_eq!(u.kind, ResolvedLinkKind::User);
        assert_eq!(u.portrait.as_deref(), Some("tb.1.abcdef123"));
        assert_eq!(u.username.as_deref(), Some("摄影师"));
        assert_eq!(u.tieba_uid, Some(888999));
        assert_eq!(u.uid, Some(12345));

        // /f/search/res?qw=...
        let s = resolve_link_with_mode(
            "https://tieba.baidu.com/f/search/res?qw=%C9%E3%D3%B0%BC%BC%C7%C9&kw=%C9%E3%D3%B0",
            true,
        )
        .await;
        assert_eq!(s.kind, ResolvedLinkKind::Search);
        assert_eq!(s.query.as_deref(), Some("摄影技巧"));
        assert_eq!(s.kw.as_deref(), Some("摄影"));

        // /hottopic/...
        let ht = resolve_link_with_mode(
            "https://tieba.baidu.com/hottopic/browse/hottopic?topic_name=%E5%9F%8E%E5%B8%82%E6%BC%AB%E6%B8%B8",
            true,
        )
        .await;
        assert_eq!(ht.kind, ResolvedLinkKind::Hottopic);
        assert_eq!(ht.topic.as_deref(), Some("城市漫游"));
    }

    #[tokio::test]
    async fn unwraps_safecheck_and_extracts_from_share_text() {
        let wrapped = "快来看看吧！【帖子】https://jump2.bdimg.com/safecheck/index?url=https%3A%2F%2Ftieba.baidu.com%2Fp%2F3001%3Fpid%3D9001，点击打开";
        let res = resolve_link_with_mode(wrapped, true).await;
        assert_eq!(res.kind, ResolvedLinkKind::Thread);
        assert_eq!(res.tid, Some(3001));
        assert_eq!(res.pid, Some(9001));
        assert_eq!(res.hops, 1);

        // safecheck wrapping evil.com MUST be rejected as unknown
        let evil = resolve_link_with_mode(
            "https://jump2.bdimg.com/safecheck/index?url=http%3A%2F%2Fevil.com%2Fphish",
            true,
        )
        .await;
        assert_eq!(evil.kind, ResolvedLinkKind::Unknown);
        assert_eq!(evil.resolved_url, None);
        assert_eq!(evil.hops, 0);

        // safecheck wrapping javascript: MUST be rejected
        let js = resolve_link_with_mode(
            "https://jump2.bdimg.com/safecheck/index?url=javascript%3Aalert(1)",
            true,
        )
        .await;
        assert_eq!(js.kind, ResolvedLinkKind::Unknown);
        assert_eq!(js.resolved_url, None);
        assert_eq!(js.hops, 0);

        // Multi-sentence share text where an external link appears before a Tieba link
        let mixed = "来源 https://example.org/info 帖子直达：https://tieba.baidu.com/p/3002?see_lz=1）";
        let mixed_res = resolve_link_with_mode(mixed, true).await;
        assert_eq!(mixed_res.kind, ResolvedLinkKind::Thread);
        assert_eq!(mixed_res.tid, Some(3002));
        assert_eq!(mixed_res.see_lz, Some(true));
    }

    #[tokio::test]
    async fn parses_custom_schemes_and_nested_obj_param2() {
        let pb = resolve_link_with_mode(
            "com.baidu.tieba://unidispatch/pb?obj_param2=%7B%22tid%22%3A12345%2C%22pid%22%3A67890%2C%22see_lz%22%3A1%7D",
            true,
        )
        .await;
        assert_eq!(pb.kind, ResolvedLinkKind::Thread);
        assert_eq!(pb.tid, Some(12345));
        assert_eq!(pb.pid, Some(67890));
        assert_eq!(pb.see_lz, Some(true));

        let frs = resolve_link_with_mode(
            "com.baidu.tieba://unidispatch/frs?extra=%7B%22kw%22%3A%22%E8%83%B6%E7%89%87%E6%97%A5%E8%AE%B0%22%2C%22fid%22%3A1002%2C%22tab%22%3A%22good%22%7D",
            true,
        )
        .await;
        assert_eq!(frs.kind, ResolvedLinkKind::Forum);
        assert_eq!(frs.kw.as_deref(), Some("胶片日记"));
        assert_eq!(frs.fid, Some(1002));
        assert_eq!(frs.tab.as_deref(), Some("good"));

        let user = resolve_link_with_mode(
            "com.baidu.tieba://unidispatch/usercenter?portrait=tb.1.abc&un=%C9%E3%D3%B0",
            true,
        )
        .await;
        assert_eq!(user.kind, ResolvedLinkKind::User);
        assert_eq!(user.portrait.as_deref(), Some("tb.1.abc"));
        assert_eq!(user.username.as_deref(), Some("摄影"));

        let search = resolve_link_with_mode(
            "com.baidu.tieba://unidispatch/search?qw=%E9%AA%91%E8%A1%8C",
            true,
        )
        .await;
        assert_eq!(search.kind, ResolvedLinkKind::Search);
        assert_eq!(search.query.as_deref(), Some("骑行"));

        let tbopen = resolve_link_with_mode(
            "tbopen://m.tieba.com/tb/native/open?jumpurl=https%3A%2F%2Ftieba.baidu.com%2Fp%2F3011",
            true,
        )
        .await;
        assert_eq!(tbopen.kind, ResolvedLinkKind::Thread);
        assert_eq!(tbopen.tid, Some(3011));

        let tieba_short = resolve_link_with_mode("tieba://p/3021", true).await;
        assert_eq!(tieba_short.kind, ResolvedLinkKind::Thread);
        assert_eq!(tieba_short.tid, Some(3021));

        let tp = resolve_link_with_mode("tiebaprime://forum/1003", true).await;
        assert_eq!(tp.kind, ResolvedLinkKind::Forum);
        assert_eq!(tp.fid, Some(1003));
    }

    #[tokio::test]
    async fn resolves_fixture_short_links_offline() {
        let res = resolve_link_with_mode("复制这段话打开 https://dwz.cn/fixture-thread-1", true).await;
        assert_eq!(res.kind, ResolvedLinkKind::Thread);
        assert_eq!(res.tid, Some(3001));
        assert_eq!(res.resolved_url.as_deref(), Some("https://tieba.baidu.com/p/3001"));
        assert_eq!(res.hops, 1);

        let forum = resolve_link_with_mode("https://dwz.cn/fixture-forum-1", true).await;
        assert_eq!(forum.kind, ResolvedLinkKind::Forum);
        assert_eq!(forum.kw.as_deref(), Some("城市漫游"));
        assert_eq!(forum.fid, Some(1001));
        assert_eq!(forum.hops, 1);
    }

    #[tokio::test]
    async fn rejects_dangerous_schemes_and_ssrf_targets() {
        for bad in [
            "javascript:alert('https://tieba.baidu.com/p/1')",
            "data:text/html,<a href='https://tieba.baidu.com/p/1'>x</a>",
            "file:///etc/passwd",
            "http://127.0.0.1/p/12345",
            "http://127.0.0.1:8080/api/health",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/p/12345",
            "http://localhost/p/12345",
            "https://evil.com/p/12345",
            "https://tieba.baidu.com.evil.com/p/12345",
            "https://user:pass@tieba.baidu.com/p/12345",
            "https://tieba.baidu.com:8443/p/12345",
            "",
            "   ",
        ] {
            let res = resolve_link_with_mode(bad, false).await;
            assert_eq!(
                res.kind,
                ResolvedLinkKind::Unknown,
                "expected unknown for dangerous/disallowed input: {bad}"
            );
            assert_eq!(res.hops, 0, "expected 0 hops for: {bad}");
            assert_eq!(res.resolved_url, None, "expected no resolved_url for: {bad}");
        }
    }

    #[tokio::test]
    async fn http_route_handler_accepts_input_and_url_alias() {
        let state = AppState::init(crate::ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            mode: "local".to_string(),
            fixture_mode: true,
            database_url: "sqlite::memory:".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();
        let app = crate::routes::build_router(state);

        // 1. `input` field with fixture short link
        let req1 = Request::builder()
            .method(Method::POST)
            .uri("/api/links/resolve")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"input":"https://dwz.cn/fixture-thread-1"}"#))
            .unwrap();
        let res1 = app.clone().oneshot(req1).await.unwrap();
        assert_eq!(res1.status(), StatusCode::OK);
        let body1 = axum::body::to_bytes(res1.into_body(), 16 * 1024).await.unwrap();
        let json1: Value = serde_json::from_slice(&body1).unwrap();
        assert_eq!(json1["ok"], true);
        assert_eq!(json1["data"]["kind"], "thread");
        assert_eq!(json1["data"]["tid"], 3001);
        assert_eq!(json1["data"]["hops"], 1);

        // 2. `url` alias with GBK forum URL
        let req2 = Request::builder()
            .method(Method::POST)
            .uri("/api/links/resolve")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"url":"https://tieba.baidu.com/f?kw=%C9%E3%D3%B0&tab=good"}"#,
            ))
            .unwrap();
        let res2 = app.oneshot(req2).await.unwrap();
        assert_eq!(res2.status(), StatusCode::OK);
        let body2 = axum::body::to_bytes(res2.into_body(), 16 * 1024).await.unwrap();
        let json2: Value = serde_json::from_slice(&body2).unwrap();
        assert_eq!(json2["ok"], true);
        assert_eq!(json2["data"]["kind"], "forum");
        assert_eq!(json2["data"]["kw"], "摄影");
        assert_eq!(json2["data"]["tab"], "good");
    }
}
