//! 模型输出 `<think>` 剥离、代码围栏清理与判定 JSON 提取

use serde_json::Value;
use tieba_prime_domain::AiVerdict;

use crate::EngineError;
use crate::rules::ModerationAction;

/// 分离 `<think>...</think>` 思考过程与最终可见回答
pub fn split_thinking(raw: &str) -> (String, Option<String>) {
    let mut visible = String::with_capacity(raw.len());
    let mut thoughts: Vec<String> = Vec::new();
    let lower = raw.to_ascii_lowercase();
    let mut cursor = 0usize;

    while let Some(rel_start) = lower[cursor..].find("<think>") {
        let abs_start = cursor + rel_start;
        visible.push_str(&raw[cursor..abs_start]);
        let content_start = abs_start + "<think>".len();

        if let Some(rel_end) = lower[content_start..].find("</think>") {
            let abs_end = content_start + rel_end;
            let block = raw[content_start..abs_end].trim();
            if !block.is_empty() {
                thoughts.push(block.to_string());
            }
            cursor = abs_end + "</think>".len();
        } else {
            // 未闭合的思考标签：将其余内容归入 thinking，避免泄露给用户
            let block = raw[content_start..].trim();
            if !block.is_empty() {
                thoughts.push(block.to_string());
            }
            cursor = raw.len();
            break;
        }
    }

    if cursor < raw.len() {
        visible.push_str(&raw[cursor..]);
    }

    let cleaned_visible = visible.trim().to_string();
    let thinking = if thoughts.is_empty() {
        None
    } else {
        Some(thoughts.join("\n\n"))
    };
    (cleaned_visible, thinking)
}

pub(super) fn merge_thinking(existing: Option<String>, extracted: Option<String>) -> Option<String> {
    match (existing, extracted) {
        (Some(a), Some(b)) if !a.trim().is_empty() && !b.trim().is_empty() => {
            Some(format!("{}\n\n{}", a.trim(), b.trim()))
        }
        (Some(a), _) if !a.trim().is_empty() => Some(a.trim().to_string()),
        (_, Some(b)) if !b.trim().is_empty() => Some(b.trim().to_string()),
        _ => None,
    }
}

/// 从模型输出中剥离 `<think>` 与 Markdown 代码围栏，定位并解析判定 JSON 为 `AiVerdict`
pub fn parse_verdict_json(raw: &str) -> Result<AiVerdict, EngineError> {
    let (visible, thinking) = split_thinking(raw);
    let unfenced = strip_code_fences(&visible);
    let looks_like_verdict = |slice: &str| {
        serde_json::from_str::<Value>(slice).is_ok_and(|v| {
            v.as_object()
                .is_some_and(|m| m.contains_key("violated") || m.contains_key("suggested_action"))
        })
    };
    let json_slice = find_json_object_matching(&unfenced, looks_like_verdict)
        .or_else(|| find_json_object_matching(&visible, looks_like_verdict))
        .or_else(|| extract_first_json_object(&unfenced))
        .or_else(|| extract_first_json_object(&visible))
        .ok_or_else(|| EngineError::Parse("模型输出中未找到合法的 JSON 判定对象".to_string()))?;

    let mut verdict: AiVerdict = serde_json::from_str(json_slice)
        .map_err(|e| EngineError::Parse(format!("判定 JSON 解析失败：{e}")))?;

    if !verdict.confidence.is_finite() {
        verdict.confidence = 0.0;
    } else {
        verdict.confidence = verdict.confidence.clamp(0.0, 1.0);
    }
    match ModerationAction::parse(&verdict.suggested_action) {
        Some(action) => {
            verdict.suggested_action = action.as_str().to_string();
        }
        None => {
            tracing::warn!(
                raw_action = %verdict.suggested_action,
                "模型返回的 suggested_action 不在封闭动作枚举内，已降级为 review"
            );
            verdict.suggested_action = ModerationAction::Review.as_str().to_string();
        }
    }
    if verdict.thinking.is_none() {
        verdict.thinking = thinking;
    }
    Ok(verdict)
}

/// 非贪婪剥离 Markdown 代码围栏，支持前置/后置说明文本、多代码块与单行围栏。
/// 多代码块场景优先返回标记为 `json` 或内容形如 JSON 对象的代码块正文，否则返回首个代码块正文。
pub(super) fn strip_code_fences(text: &str) -> String {
    let trimmed = text.trim();
    let mut blocks: Vec<(String, String)> = Vec::new();
    let mut lines = trimmed.lines().peekable();

    while let Some(line) = lines.next() {
        let lead = line.trim_start_matches([' ', '\t']);
        let fence_len = lead.bytes().take_while(|&b| b == b'`').count();
        if fence_len < 3 {
            continue;
        }
        let rest = &lead[fence_len..];
        let fence_marker = "`".repeat(fence_len);
        // 支持单行围栏：```json {"a":1} ``` 或 ```{"a":1}```
        if let Some(close_pos) = rest.find(&fence_marker) {
            let inside = rest[..close_pos].trim();
            let (lang, body) = if let Some((first_tok, tail)) = inside.split_once(char::is_whitespace)
            {
                if first_tok
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    (first_tok.to_ascii_lowercase(), tail.trim().to_string())
                } else {
                    (String::new(), inside.to_string())
                }
            } else {
                (String::new(), inside.to_string())
            };
            blocks.push((lang, body));
            continue;
        }

        let lang = rest.trim().to_ascii_lowercase();
        let mut body_lines = Vec::new();
        for inner in lines.by_ref() {
            let inner_lead = inner.trim_start_matches([' ', '\t']);
            let close_len = inner_lead.bytes().take_while(|&b| b == b'`').count();
            if close_len >= fence_len && inner_lead[close_len..].trim().is_empty() {
                break;
            }
            body_lines.push(inner);
        }
        blocks.push((lang, body_lines.join("\n").trim().to_string()));
    }

    if blocks.is_empty() {
        return trimmed.to_string();
    }
    if let Some((_, body)) = blocks
        .iter()
        .find(|(lang, body)| lang == "json" && extract_first_json_object(body).is_some())
    {
        return body.clone();
    }
    if let Some((_, body)) = blocks.iter().find(|(_, body)| {
        extract_first_json_object(body)
            .is_some_and(|slice| serde_json::from_str::<Value>(slice).is_ok())
    }) {
        return body.clone();
    }
    if let Some((_, body)) = blocks
        .iter()
        .find(|(_, body)| body.trim_start().starts_with('{'))
    {
        return body.clone();
    }
    blocks.into_iter().next().map(|(_, b)| b).unwrap_or_default()
}

/// 按字符串感知的括号配平规则扫描文本，返回首个满足 `predicate` 的 JSON 对象切片。
fn find_json_object_matching(
    text: &str,
    predicate: impl Fn(&str) -> bool,
) -> Option<&str> {
    let mut search_from = 0usize;

    while let Some(rel_start) = text[search_from..].find('{') {
        let start = search_from + rel_start;
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut end_idx: Option<usize> = None;

        for (rel_idx, ch) in text[start..].char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end_idx = Some(start + rel_idx + ch.len_utf8());
                        break;
                    }
                }
                _ => {}
            }
        }

        if let Some(end) = end_idx {
            let candidate = &text[start..end];
            if predicate(candidate) {
                return Some(candidate);
            }
        }
        search_from = start + 1;
    }

    None
}

/// 字符串感知的括号配平 JSON 对象提取器：
/// 忽略字符串字面量与转义引号中的 `{`/`}`，并跳过前置非 JSON 花括号（如说明性 `{占位符}`）。
/// 优先返回首个合法 JSON 对象切片；若均非合法 JSON，则退回首个配平 `{...}` 切片以保留解析报错上下文。
pub(super) fn extract_first_json_object(text: &str) -> Option<&str> {
    if let Some(valid) =
        find_json_object_matching(text, |candidate| serde_json::from_str::<Value>(candidate).is_ok())
    {
        return Some(valid);
    }
    find_json_object_matching(text, |_| true)
}

