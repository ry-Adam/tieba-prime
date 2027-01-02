use super::*;

pub fn string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

pub fn num(v: &Value) -> i64 {
    match v {
        Value::Bool(b) => i64::from(*b),
        _ => string(v).parse().unwrap_or_default(),
    }
}

/// 解析计数，兼容「4.1W」「63.3万」「1.2亿」等缩写写法。
pub fn abbreviated_count(v: &Value) -> i64 {
    let raw = string(v);
    let s = raw.trim().trim_end_matches('+');
    if let Ok(n) = s.parse::<i64>() {
        return n.max(0);
    }
    let (body, scale) = match s.chars().last() {
        Some(unit @ ('W' | 'w' | '万')) => (&s[..s.len() - unit.len_utf8()], 1e4),
        Some(unit @ '亿') => (&s[..s.len() - unit.len_utf8()], 1e8),
        _ => (s, 1.0),
    };
    body.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.0)
        .map_or(0, |n| (n * scale).round() as i64)
}

pub(super) fn first_count(values: &[&Value]) -> i64 {
    values.iter().map(|v| abbreviated_count(v)).find(|n| *n > 0).unwrap_or(0)
}

pub(super) fn first_text(values: &[&Value]) -> String {
    values
        .iter()
        .map(|v| string(v).trim().to_string())
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// 规范化贴吧 `portrait`：去掉空白、查询串、片段、完整头像 URL 前缀及图片扩展名，
/// 返回干净的 `tb.1.xxx` 或老格式 portrait ID。
pub fn clean_portrait(raw: &str) -> String {
    let mut s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    if let Some((before_q, _)) = s.split_once('?') {
        s = before_q;
    }
    if let Some((before_hash, _)) = s.split_once('#') {
        s = before_hash;
    }
    s = s.trim().trim_end_matches('/');
    if (s.contains("/portrait/item/")
        || s.contains("/portraitn/item/")
        || s.starts_with("http://")
        || s.starts_with("https://"))
        && let Some((_, tail)) = s.rsplit_once('/')
    {
        s = tail;
    }
    let lower = s.to_ascii_lowercase();
    for ext in [".jpeg", ".jpg", ".png", ".webp", ".gif"] {
        if lower.ends_with(ext) && s.len() > ext.len() {
            s = &s[..s.len() - ext.len()];
            break;
        }
    }
    s.trim().to_string()
}

pub fn clean(s: &str) -> String {
    clean_portrait(s)
}

/// 清洗贴吧用户名：去掉首尾空白，并将资料页脱敏占位符 `"-"` 视为空字符串。
pub fn clean_user_name(raw: &str) -> String {
    let s = raw.trim();
    if s == "-" {
        String::new()
    } else {
        s.to_string()
    }
}

/// 判定字符串是否为「视觉空白」（仅包含空白、控制符、零宽字符、变体选择符、盲文/韩文填充空白等）。
pub fn is_visually_blank_name(s: &str) -> bool {
    !s.chars().any(|c| {
        !(c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                '\u{00AD}'
                    | '\u{034F}'
                    | '\u{180E}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{206F}'
                    | '\u{2800}'
                    | '\u{3164}'
                    | '\u{FE00}'..='\u{FE0F}'
                    | '\u{FEFF}'
                    | '\u{FFA0}'
                    | '\u{E0100}'..='\u{E01EF}'
            ))
    })
}

/// 若昵称为视觉空白，依次回退到清洗后的 `user_name`、`portrait`、`user_id`。
pub fn display_name_fallback(
    nick_name: &str,
    user_name: &str,
    portrait: &str,
    user_id: i64,
) -> String {
    let nick = nick_name.trim();
    if !is_visually_blank_name(nick) && nick != "-" {
        return nick.to_string();
    }
    let uname = clean_user_name(user_name);
    if !uname.is_empty() && !is_visually_blank_name(&uname) {
        return uname;
    }
    let p = portrait.trim();
    if !p.is_empty() {
        return p.to_string();
    }
    if user_id > 0 {
        return user_id.to_string();
    }
    String::new()
}

/// 解析公开用户面板 `https://tieba.baidu.com/home/get/panel?id={portrait}` 的 JSON 响应。
pub fn user_panel(v: &Value) -> Option<UserPanelInfo> {
    let data = v.get("data").filter(|d| d.is_object())?;
    let portrait = clean_portrait(&string(&data["portrait"]));
    let user_name = clean_user_name(&string(&data["name"]));
    let show_nick = string(&data["show_nickname"]);
    let name_show = string(&data["name_show"]);
    let nick_name = [show_nick, name_show]
        .into_iter()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty() && s != "-" && !is_visually_blank_name(s))
        .unwrap_or_default();
    if portrait.is_empty() && user_name.is_empty() && nick_name.is_empty() {
        return None;
    }
    Some(UserPanelInfo {
        portrait,
        user_name,
        nick_name,
    })
}

/// 判定 JSON `/c/u/feed/userpost` 响应是否明确隐藏主页动态（`hide_post == 1 && post_list.is_empty()`）。
pub fn userpost_json_indicates_hidden(v: &Value) -> bool {
    let data = v.get("data").filter(|d| d.is_object()).unwrap_or(v);
    let hide_post = num(&data["hide_post"]).max(num(&v["hide_post"]));
    let list_empty = data
        .get("post_list")
        .or_else(|| v.get("post_list"))
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty);
    hide_post == 1 && list_empty
}

pub fn avatar(p: &str) -> String {
    let cleaned = clean_portrait(p);
    if cleaned.is_empty() {
        String::new()
    } else {
        format!("https://himg.bdimg.com/sys/portrait/item/{cleaned}")
    }
}

pub fn avatar_small(p: &str) -> String {
    let cleaned = clean_portrait(p);
    if cleaned.is_empty() {
        String::new()
    } else {
        format!("https://himg.bdimg.com/sys/portraitn/item/{cleaned}")
    }
}

pub(super) fn count(v: &Value) -> u32 {
    u32::try_from(num(v).max(0)).unwrap_or(u32::MAX)
}

/// 去除上游检索片段中的 HTML 高亮标签（如 `<em>`）并解码常见实体，保留纯文本。
/// 仅剥离形如 `<tag...>` / `</tag>` / `<!--...-->` 且存在配对 `>` 的合法标签，
/// 避免正文中的比较运算（如 `1 < 2` 或 `a < b > c`）被误吞。
pub fn strip_html_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let next = bytes.get(i + 1).copied();
            if next.is_some_and(|b| b.is_ascii_alphabetic() || b == b'/' || b == b'!') {
                // HTML 注释 `<!-- ... -->` 需匹配 `-->` 才视为合法闭合标签。
                if raw[i..].starts_with("<!--") {
                    if let Some(rel_end) = raw[i + 4..].find("-->") {
                        i += 4 + rel_end + 3;
                        continue;
                    }
                } else if let Some(rel_end) = raw[i + 1..].find('>') {
                    let inner = &raw[i + 1..i + 1 + rel_end];
                    // 标签内部不得包含未闭合的 `<`（避免 `<b>1 < 2` 类畸形文本被跨段误吞）。
                    if !inner.contains('<') {
                        i += 1 + rel_end + 1;
                        continue;
                    }
                }
            }
        }
        let Some(ch) = raw.get(i..).and_then(|s| s.chars().next()) else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// 按 ASCII 大小写不敏感方式检查字符串前缀，绝不因 UTF-8 多字节字符边界触发 panic。
pub(super) fn starts_with_ascii_ignore_case(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// 查找文本中下一个 ASCII 大小写不敏感的 `http://` 或 `https://` 起点与协议长度。
/// 返回的 `(pos, scheme_len)` 保证落在 `s` 的合法 UTF-8 字符边界上。
pub(super) fn find_http_scheme_prefix(s: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    let mut offset = 0usize;
    while bytes.len().saturating_sub(offset) >= 7 {
        let rel = bytes[offset..].windows(7).position(|w| {
            w.eq_ignore_ascii_case(b"http://") || w.eq_ignore_ascii_case(b"https:/")
        })?;
        let pos = offset + rel;
        let candidate = &bytes[pos..];
        if candidate
            .get(..8)
            .is_some_and(|head| head.eq_ignore_ascii_case(b"https://"))
        {
            return Some((pos, 8));
        }
        if candidate
            .get(..7)
            .is_some_and(|head| head.eq_ignore_ascii_case(b"http://"))
        {
            return Some((pos, 7));
        }
        // 匹配到 `https:/` 但第 8 字节不是 `/`（可能是多字节中文首字节或 EOF），跳过该 ASCII 前缀继续扫。
        offset = pos + 7;
    }
    None
}

/// 剥离贴吧客户端内部上传占位符（如 `(_ImageToUpload_)`、`(_VideoToUpload_)`、`(_VoiceToUpload_)`）。
pub fn strip_upload_placeholders(raw: &str) -> String {
    if !raw.contains("(_") {
        return raw.to_string();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    let mut last = 0usize;
    while i + 4 < bytes.len() {
        if bytes[i] == b'('
            && bytes[i + 1] == b'_'
            && let Some(rel_end) = raw[i + 2..].find("_)")
        {
            let inner = &raw[i + 2..i + 2 + rel_end];
            if !inner.is_empty()
                && inner.len() <= 48
                && inner
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && inner.to_ascii_lowercase().ends_with("toupload")
            {
                out.push_str(&raw[last..i]);
                i = i + 2 + rel_end + 2;
                last = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&raw[last..]);
    out
}

/// 归一化 GBK 有损解码乱码：将替换符与 GB18030 私用区字符统一为 `?`，并去掉尾部残缺 `?`。
pub(super) fn normalize_gbk_mojibake(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{FFFD}' | '\u{E000}'..='\u{F8FF}' => '?',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .trim_end_matches('?')
        .to_string()
}

/// 计算 UTF-8 昵称被贴吧上游按 GBK 有损解码后的确定性签名（例如 `炫狗汤浇地大神` -> `鐐?嫍姹ゆ祰鍦板ぇ绁`）。
pub fn gbk_lossy_signature(utf8_name: &str) -> String {
    let trimmed = utf8_name.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let (decoded, _, _) = encoding_rs::GBK.decode(trimmed.as_bytes());
    normalize_gbk_mojibake(&decoded)
}

/// 对无 `?` 丢失的纯 GBK 误解码 UTF-8 乱码（如 `娴嬭瘯` -> `测试`）做无损反解。
pub fn recover_lossless_gbk_mojibake(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.is_ascii()
        || trimmed.contains('?')
        || trimmed.contains('\u{FFFD}')
    {
        return None;
    }
    let (bytes, _, unmappable) = encoding_rs::GBK.encode(trimmed);
    if unmappable {
        return None;
    }
    let recovered = std::str::from_utf8(&bytes).ok()?.trim();
    if recovered.is_empty() || recovered == trimmed {
        return None;
    }
    let cjk_count = recovered
        .chars()
        .filter(|c| ('\u{4E00}'..='\u{9FFF}').contains(c))
        .count();
    let has_mojibake_signal = trimmed
        .chars()
        .any(|c| ('\u{3040}'..='\u{30FF}').contains(&c) || ('\u{E000}'..='\u{F8FF}').contains(&c))
        || recovered.chars().count() < trimmed.chars().count();
    if cjk_count >= 1 && has_mojibake_signal {
        Some(recovered.to_string())
    } else {
        None
    }
}

/// 判断申诉操作人名称是否带有可疑 UTF-8-as-GBK 乱码特征。
pub fn looks_like_gbk_mojibake(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.is_ascii() {
        return false;
    }
    if trimmed.contains('?')
        || trimmed.contains('\u{FFFD}')
        || trimmed
            .chars()
            .any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c))
    {
        return true;
    }
    recover_lossless_gbk_mojibake(trimmed).is_some()
}

/// 使用吧务名单签名比对与无损 GBK 反解，尝试将乱码操作人还原为真实昵称。
pub fn restore_operator_name(raw: &str, members: &[BawuMember]) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !looks_like_gbk_mojibake(trimmed) {
        return None;
    }
    if let Some(lossless) = recover_lossless_gbk_mojibake(trimmed) {
        return Some(lossless);
    }
    let target_sig = normalize_gbk_mojibake(trimmed);
    if target_sig.is_empty() {
        return None;
    }
    for member in members {
        let display = if !member.nick_name.trim().is_empty() {
            member.nick_name.trim()
        } else {
            member.user_name.trim()
        };
        if display.is_empty() {
            continue;
        }
        for candidate in [member.nick_name.trim(), member.user_name.trim()] {
            if candidate.is_empty() {
                continue;
            }
            let sig = gbk_lossy_signature(candidate);
            if !sig.is_empty() && sig == target_sig {
                return Some(display.to_string());
            }
        }
    }
    None
}

