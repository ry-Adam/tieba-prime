//! 快速初筛条件匹配器与站内外链接识别

use aho_corasick::AhoCorasick;
use tieba_prime_domain::{InspectTraceHit, QuickCondition};

use crate::safe_regex::user_regex_is_match;

use super::EvalContext;

/// 贴吧站内与官方图片域名白名单（含子域），不得误判为站外外链
pub const INTERNAL_TIEBA_HOSTS: &[&str] = &[
    "tieba.baidu.com",
    "c.tieba.baidu.com",
    "tiebac.baidu.com",
    "wapp.baidu.com",
    "tiebapic.baidu.com",
    "imgsa.baidu.com",
    "tb1.bdstatic.com",
    "tb2.bdstatic.com",
    "jump2.bdimg.com",
];

/// 判断 host 是否属于贴吧站内/官方图片域名（精确匹配或子域）
pub fn is_internal_tieba_host(raw_host: &str) -> bool {
    let trimmed = raw_host.trim().trim_end_matches('.').to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.starts_with('.') {
        return false;
    }
    // 拒绝带 userinfo 伪装或端口后畸形串，只接受纯主机名
    let after_userinfo = trimmed.rsplit('@').next().unwrap_or(&trimmed);
    let host = if after_userinfo.starts_with('[') {
        return false;
    } else {
        after_userinfo
            .split(':')
            .next()
            .unwrap_or("")
            .trim_end_matches('.')
    };
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return false;
    }
    INTERNAL_TIEBA_HOSTS.iter().any(|allowed| {
        host == *allowed
            || (host.len() > allowed.len()
                && host.ends_with(allowed)
                && host.as_bytes()[host.len() - allowed.len() - 1] == b'.')
    })
}

fn is_url_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '"' | '\''
                | '<'
                | '>'
                | ')'
                | ']'
                | '}'
                | ','
                | ';'
                | '，'
                | '。'
                | '；'
                | '！'
                | '？'
                | '、'
                | '）'
                | '】'
                | '》'
                | '」'
                | '』'
                | '”'
                | '’'
        )
}

fn extract_authority_and_rest(after_scheme: &str) -> (&str, &str) {
    let split_at = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    (&after_scheme[..split_at], &after_scheme[split_at..])
}

fn has_nested_external_scheme(rest: &str) -> bool {
    let lower = rest.to_ascii_lowercase();
    lower.contains("http://")
        || lower.contains("https://")
        || lower.contains("http%3a")
        || lower.contains("https%3a")
        || lower.contains("pan.baidu.com")
        || lower.contains("pan.quark.cn")
        || lower.contains("123pan.com")
        || lower.contains("alipan.com")
        || lower.contains("pan.xunlei.com")
        || lower.contains("lanzou")
        || lower.contains("b23.tv")
        || lower.contains("t.me/")
        || lower.contains("t.cn/")
        || lower.contains("dwz.cn")
        || lower.contains("suo.im")
        || lower.contains("tinyurl.com")
        || lower.contains("bit.ly")
}

/// 将已规整为小写的文本中合法的贴吧站内/官方图片 URL 替换为空格，
/// 保留所有站外 URL、伪装 host（如 tieba.baidu.com.evil.com、@evil.com）与含嵌套跳转/网盘参数的链接。
pub fn strip_internal_tieba_urls(lowered: &str) -> String {
    let mut out = String::with_capacity(lowered.len());
    let mut rest = lowered;
    while !rest.is_empty() {
        let scheme_hit = rest
            .find("https://")
            .map(|i| (i, "https://".len()))
            .into_iter()
            .chain(rest.find("http://").map(|i| (i, "http://".len())))
            .min_by_key(|(i, _)| *i);

        let bare_hit = INTERNAL_TIEBA_HOSTS
            .iter()
            .filter_map(|domain| {
                let mut search_from = 0usize;
                while let Some(rel) = rest[search_from..].find(domain) {
                    let abs = search_from + rel;
                    let valid_left = abs == 0
                        || rest[..abs]
                            .chars()
                            .next_back()
                            .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '-' && c != '.');
                    if valid_left {
                        return Some(abs);
                    }
                    search_from = abs + domain.len();
                }
                None
            })
            .min();

        let (start, scheme_len) = match (scheme_hit, bare_hit) {
            (Some((si, sl)), Some(bi)) if si <= bi => (si, sl),
            (Some((si, sl)), None) => (si, sl),
            (_, Some(bi)) => (bi, 0),
            (None, None) => {
                out.push_str(rest);
                break;
            }
        };

        // 防止 bare_hit 落在已扫描的某段非站内链接路径或前缀里
        out.push_str(&rest[..start]);
        let token_slice = &rest[start..];
        let token_end = token_slice
            .find(is_url_delimiter)
            .unwrap_or(token_slice.len());
        let token = &token_slice[..token_end];
        let after_scheme = &token[scheme_len..];
        let (authority, path_and_query) = extract_authority_and_rest(after_scheme);
        let safe_bare_boundary = scheme_len > 0
            || start == 0
            || rest[..start]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '-' && c != '.' && c != '/' && c != '@' && c != ':');

        if safe_bare_boundary
            && is_internal_tieba_host(authority)
            && !has_nested_external_scheme(path_and_query)
        {
            out.push(' ');
        } else {
            out.push_str(token);
        }
        rest = &token_slice[token_end..];
    }
    out
}

/// 判断文本是否包含外链、脱敏变体外链或网盘引流链接（放行纯贴吧站内/官方图片链接）
pub fn has_external_link(text: &str) -> bool {
    let lowered = text
        .to_lowercase()
        .replace("hxxps://", "https://")
        .replace("hxxp://", "http://")
        .replace("[.]", ".")
        .replace("[dot]", ".")
        .replace("(dot)", ".");
    let sanitized = strip_internal_tieba_urls(&lowered);
    sanitized.contains("http://")
        || sanitized.contains("https://")
        || sanitized.contains("www.")
        || sanitized.contains("pan.baidu.com")
        || sanitized.contains("pan.quark.cn")
        || sanitized.contains("123pan.com")
        || sanitized.contains("alipan.com")
        || sanitized.contains("pan.xunlei.com")
        || sanitized.contains("lanzou")
        || sanitized.contains("b23.tv")
        || sanitized.contains("t.me/")
}

fn content_type_label(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "thread" => "主题帖",
        "post" => "楼层回复",
        "comment" => "楼中楼",
        _ => "帖子内容",
    }
}

/// 字面关键词归一化：剥离 Emoji 变体选择符（U+FE0E/U+FE0F，保留 U+200D ZWJ 避免破坏复合 Emoji），并转小写。
pub(crate) fn normalize_keyword_text(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\u{FE0E}' && c != '\u{FE0F}')
        .flat_map(char::to_lowercase)
        .collect()
}

/// 快速条件匹配器。
/// - 结构化字段（内容类型、等级区间、IP 归属地、用户标签、图片、外链）按「全部满足」计算；
/// - 文本触发条件（`keywords` 与 `regex_patterns`）在任意一项非空时，命中任一关键字或任一正则即视为命中。
pub struct QuickConditionMatcher;

impl QuickConditionMatcher {
    pub fn matches(cond: &QuickCondition, ctx: &EvalContext) -> bool {
        Self::explain(cond, ctx).0
    }

    /// 带显式可选等级的快速条件匹配入口，避免将未知/缺失等级（`None`）误判为明确的 Lv.0 萌新。
    pub fn matches_with_level(
        cond: &QuickCondition,
        ctx: &EvalContext,
        author_level: Option<u32>,
    ) -> bool {
        Self::explain_with_level(cond, ctx, author_level).0
    }

    /// 返回 `(是否命中, 自然中文命中/未命中说明轨迹)`，与 `matches` 共用唯一逻辑源。
    pub fn explain(cond: &QuickCondition, ctx: &EvalContext) -> (bool, Vec<InspectTraceHit>) {
        Self::explain_with_level(cond, ctx, Some(ctx.author_level))
    }

    /// 返回 `(是否命中, 自然中文命中/未命中说明轨迹)`，显式区分未知等级（`None`）与明确 Lv.0（`Some(0)`）。
    /// 支持在 `keywords`、`ip_locations`、`user_tags` 中使用 `!` 前缀表达排除（`NOT`）语义。
    pub fn explain_with_level(
        cond: &QuickCondition,
        ctx: &EvalContext,
        author_level: Option<u32>,
    ) -> (bool, Vec<InspectTraceHit>) {
        let mut hits = Vec::new();
        let make_hit = |label: &str, detail: String| InspectTraceHit {
            stage: "quick_condition".to_string(),
            label: label.to_string(),
            detail,
        };

        if !cond.content_types.is_empty() {
            let ct = ctx.content_type.to_lowercase();
            if !cond.content_types.iter().any(|x| x.to_lowercase() == ct) {
                let expected = cond
                    .content_types
                    .iter()
                    .map(|x| content_type_label(x))
                    .collect::<Vec<_>>()
                    .join(" / ");
                hits.push(make_hit(
                    "内容类型不匹配",
                    format!(
                        "仅检查 {expected}，当前为{}",
                        content_type_label(&ctx.content_type)
                    ),
                ));
                return (false, hits);
            }
            hits.push(make_hit(
                "内容类型符合",
                format!("类型：{}", content_type_label(&ctx.content_type)),
            ));
        }
        if let Some(min) = cond.min_author_level {
            let Some(level) = author_level else {
                hits.push(make_hit(
                    "等级信息缺失",
                    format!("要求至少 Lv.{min}，但当前作者等级未知（未按 Lv.0 处理）"),
                ));
                return (false, hits);
            };
            if level < min {
                hits.push(make_hit(
                    "等级低于门槛",
                    format!("要求至少 Lv.{min}，当前 Lv.{level}"),
                ));
                return (false, hits);
            }
            hits.push(make_hit(
                "等级符合要求",
                format!("当前 Lv.{level} ≥ Lv.{min}"),
            ));
        }
        if let Some(max) = cond.max_author_level {
            let Some(level) = author_level else {
                hits.push(make_hit(
                    "等级信息缺失",
                    format!("要求 Lv.{max} 及以下，但当前作者等级未知（未按 Lv.0 处理）"),
                ));
                return (false, hits);
            };
            if level > max {
                hits.push(make_hit(
                    "等级高于上限",
                    format!("仅关注 Lv.{max} 及以下，当前 Lv.{level}"),
                ));
                return (false, hits);
            }
            hits.push(make_hit(
                "等级符合范围",
                format!("当前 Lv.{level} ≤ Lv.{max}"),
            ));
        }
        if !cond.ip_locations.is_empty() {
            let ip_lower = ctx.author_ip.to_lowercase();
            let mut positive_locs = Vec::new();
            let mut excluded_locs = Vec::new();
            for raw in &cond.ip_locations {
                let s = raw.trim();
                if s.is_empty() {
                    continue;
                }
                if let Some(neg) = s.strip_prefix('!') {
                    let neg = neg.trim();
                    if !neg.is_empty() {
                        excluded_locs.push(neg);
                    }
                } else {
                    positive_locs.push(s);
                }
            }
            if let Some(ex) = excluded_locs
                .iter()
                .find(|loc| ip_lower.contains(&loc.to_lowercase()))
            {
                hits.push(make_hit(
                    "归属地排除",
                    format!("命中排除地区「{ex}」，当前「{}」", ctx.author_ip),
                ));
                return (false, hits);
            }
            if !positive_locs.is_empty() {
                let matched_loc = positive_locs
                    .iter()
                    .find(|loc| ip_lower.contains(&loc.to_lowercase()));
                let Some(loc) = matched_loc else {
                    hits.push(make_hit(
                        "归属地未命中",
                        format!(
                            "目标地区 {}，当前「{}」",
                            positive_locs.join(" / "),
                            ctx.author_ip
                        ),
                    ));
                    return (false, hits);
                };
                hits.push(make_hit("归属地命中", format!("匹配「{loc}」")));
            } else if !excluded_locs.is_empty() {
                hits.push(make_hit(
                    "归属地未命中排除项",
                    format!("未命中排除地区 {}", excluded_locs.join(" / ")),
                ));
            }
        }
        if !cond.user_tags.is_empty() {
            let mut positive_tags = Vec::new();
            let mut excluded_tags = Vec::new();
            for raw in &cond.user_tags {
                let s = raw.trim();
                if s.is_empty() {
                    continue;
                }
                if let Some(neg) = s.strip_prefix('!') {
                    let neg = neg.trim();
                    if !neg.is_empty() {
                        excluded_tags.push(neg);
                    }
                } else {
                    positive_tags.push(s);
                }
            }
            if let Some(ex) = excluded_tags.iter().find(|want| {
                let want_l = want.to_lowercase();
                ctx.user_tags.iter().any(|tag| tag.to_lowercase() == want_l)
            }) {
                hits.push(make_hit("账号标记排除", format!("命中排除标记「{ex}」")));
                return (false, hits);
            }
            if !positive_tags.is_empty() {
                let matched_tag = positive_tags.iter().find(|want| {
                    let want_l = want.to_lowercase();
                    ctx.user_tags.iter().any(|tag| tag.to_lowercase() == want_l)
                });
                let Some(tag) = matched_tag else {
                    hits.push(make_hit(
                        "账号标记未命中",
                        format!("需要标记 {}", positive_tags.join(" / ")),
                    ));
                    return (false, hits);
                };
                hits.push(make_hit("账号标记命中", format!("包含「{tag}」")));
            } else if !excluded_tags.is_empty() {
                hits.push(make_hit(
                    "账号标记未命中排除项",
                    format!("未命中排除标记 {}", excluded_tags.join(" / ")),
                ));
            }
        }
        if let Some(expected) = cond.has_images {
            if ctx.has_images != expected {
                hits.push(make_hit(
                    "配图条件不符",
                    if expected {
                        "要求包含图片，当前无图".to_string()
                    } else {
                        "要求无图内容，当前含图".to_string()
                    },
                ));
                return (false, hits);
            }
            hits.push(make_hit(
                "配图条件符合",
                if expected { "包含图片" } else { "纯文字无图" }.to_string(),
            ));
        }
        if let Some(expected) = cond.has_external_links {
            if ctx.has_external_links != expected {
                hits.push(make_hit(
                    "外链条件不符",
                    if expected {
                        "要求含外部链接，当前未检测到".to_string()
                    } else {
                        "要求无外部链接，当前检测到外链".to_string()
                    },
                ));
                return (false, hits);
            }
            hits.push(make_hit(
                "外链条件符合",
                if expected { "检测到外链" } else { "无外链" }.to_string(),
            ));
        }
        if cond.min_thread_age_days.is_some() || cond.min_inactive_days.is_some() {
            if ctx.is_top || ctx.is_good || ctx.is_protected_user {
                hits.push(make_hit(
                    "防挖坟豁免",
                    "置顶帖、精华帖或受保护用户豁免挖坟判定".to_string(),
                ));
                return (false, hits);
            }
            if let Some(min_age) = cond.min_thread_age_days {
                let actual = ctx.thread_age_days.unwrap_or(0);
                if actual < min_age {
                    hits.push(make_hit(
                        "帖龄未达挖坟阈值",
                        format!("帖龄 {actual} 天 < {min_age} 天"),
                    ));
                    return (false, hits);
                }
            }
            if let Some(min_inactive) = cond.min_inactive_days {
                let actual = ctx.inactive_days.unwrap_or(0);
                if actual < min_inactive {
                    hits.push(make_hit(
                        "沉寂天数未达挖坟阈值",
                        format!("沉寂 {actual} 天 < {min_inactive} 天"),
                    ));
                    return (false, hits);
                }
            }
            hits.push(make_hit(
                "疑似挖坟",
                format!(
                    "帖龄 {} 天 / 沉寂 {} 天（默认仅送待审不直接自动删帖）",
                    ctx.thread_age_days.unwrap_or(0),
                    ctx.inactive_days.unwrap_or(0)
                ),
            ));
        }
        if let Some(max_replies) = cond.flood_max_replies
            && max_replies > 0
        {
            if ctx.is_protected_user {
                hits.push(make_hit(
                    "刷屏豁免",
                    "受保护用户豁免连楼刷屏判定".to_string(),
                ));
                return (false, hits);
            }
            let actual = ctx.flood_count.unwrap_or(0);
            if actual < max_replies {
                hits.push(make_hit(
                    "未达连楼刷屏阈值",
                    format!("窗口内回复 {actual} 次 < {max_replies} 次"),
                ));
                return (false, hits);
            }
            let win = cond
                .flood_window_secs
                .or(ctx.flood_window_secs)
                .unwrap_or(60);
            hits.push(make_hit(
                "连楼刷屏",
                format!("{win} 秒内连续回复 {actual} 次，达到阈值 {max_replies}"),
            ));
        }
        if cond.detect_qr_code {
            let valid_qr_patterns: Vec<String> = cond
                .qr_content_patterns
                .iter()
                .map(|p| p.trim().to_lowercase())
                .filter(|p| !p.is_empty())
                .collect();
            let mut qr_matched = false;
            let mut matched_desc = String::new();
            for raw_qr in &ctx.qr_texts {
                let lowered = raw_qr.to_lowercase();
                let isolated = crate::qr::isolate_qr_text(raw_qr);
                if valid_qr_patterns.is_empty() {
                    qr_matched = true;
                    matched_desc = format!("检测到二维码内容（已隔离：{isolated}）");
                    break;
                }
                if let Some(pat) = valid_qr_patterns
                    .iter()
                    .find(|p| lowered.contains(p.as_str()))
                {
                    qr_matched = true;
                    matched_desc = format!("二维码内容命中「{pat}」（已隔离）");
                    break;
                }
            }
            if !qr_matched {
                hits.push(make_hit(
                    "未命中二维码特征",
                    if ctx.qr_texts.is_empty() {
                        "图片未检测到二维码".to_string()
                    } else {
                        "二维码内容未命中指定规则".to_string()
                    },
                ));
                return (false, hits);
            }
            hits.push(make_hit("二维码特征命中", matched_desc));
        }

        let mut valid_keywords: Vec<String> = Vec::new();
        let mut excluded_keywords: Vec<String> = Vec::new();
        for raw in &cond.keywords {
            if raw.is_empty() {
                continue;
            }
            if let Some(neg) = raw.strip_prefix('!') {
                let norm = normalize_keyword_text(neg.trim());
                if !norm.is_empty() {
                    excluded_keywords.push(norm);
                }
            } else {
                let norm = normalize_keyword_text(raw);
                if !norm.is_empty() {
                    valid_keywords.push(norm);
                }
            }
        }
        let valid_regex: Vec<&str> = cond
            .regex_patterns
            .iter()
            .map(String::as_str)
            .filter(|p| !p.is_empty())
            .collect();

        let has_configured_keywords = cond.keywords.iter().any(|k| !k.is_empty());
        if valid_keywords.is_empty() && excluded_keywords.is_empty() && valid_regex.is_empty() {
            if has_configured_keywords {
                hits.push(make_hit(
                    "关键词无效",
                    "配置的关键词经清洗后为空，未匹配任何内容".to_string(),
                ));
                return (false, hits);
            }
            hits.push(make_hit("全量初筛", "未限制关键词，满足前置条件即进入下一步".to_string()));
            return (true, hits);
        }

        let haystack = format!("{}\n{}", ctx.thread_title, ctx.content);
        let lowered_haystack = normalize_keyword_text(&haystack);

        if !excluded_keywords.is_empty() {
            let matched_excluded = match AhoCorasick::new(&excluded_keywords) {
                Ok(ac) => ac
                    .find(&lowered_haystack)
                    .map(|m| excluded_keywords[m.pattern().as_usize()].clone()),
                Err(_) => excluded_keywords
                    .iter()
                    .find(|k| lowered_haystack.contains(k.as_str()))
                    .cloned(),
            };
            if let Some(ex) = matched_excluded {
                hits.push(make_hit("命中排除关键词", format!("触发排除词「{ex}」")));
                return (false, hits);
            }
            if valid_keywords.is_empty() && valid_regex.is_empty() {
                hits.push(make_hit(
                    "未命中排除关键词",
                    format!("未包含排除词 {}", excluded_keywords.join(" / ")),
                ));
                return (true, hits);
            }
        }

        let matched_kw = if valid_keywords.is_empty() {
            None
        } else {
            match AhoCorasick::new(&valid_keywords) {
                Ok(ac) => ac.find(&lowered_haystack).map(|m| {
                    valid_keywords[m.pattern().as_usize()].clone()
                }),
                Err(_) => valid_keywords
                    .iter()
                    .find(|k| lowered_haystack.contains(k.as_str()))
                    .cloned(),
            }
        };
        if let Some(kw) = matched_kw {
            hits.push(make_hit("关键词命中", format!("命中「{kw}」")));
            return (true, hits);
        }

        for pat in valid_regex {
            let mut matched = false;
            for text in [&ctx.content, &ctx.thread_title, &haystack] {
                match user_regex_is_match(pat, text) {
                    Ok(true) => {
                        matched = true;
                        break;
                    }
                    Ok(false) => {}
                    Err(err) => {
                        tracing::warn!(pattern = %pat, error = %err, "快速条件正则无效或超出安全上限，已跳过");
                        hits.push(make_hit(
                            "匹配规则已跳过",
                            format!("规则「{pat}」写法无效或过于复杂，未参与本次判断"),
                        ));
                        break;
                    }
                }
            }
            if matched {
                hits.push(make_hit("句式规律命中", format!("匹配规则「{pat}」")));
                return (true, hits);
            }
        }

        hits.push(make_hit(
            "未命中特征词或句式",
            "未触发关键词或匹配规则，已直接放行".to_string(),
        ));
        (false, hits)
    }
}

