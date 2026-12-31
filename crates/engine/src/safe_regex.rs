//! 用户自定义正则的统一安全入口
//!
//! 清洗规则、快速条件与吧规词库里的正则来自手填或导入，而被匹配的文本由发帖人控制。
//! 这里统一限制长度、编译体积、回溯次数、执行时间与输出体积；任何异常都返回 `Err`，绝不 panic。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use fancy_regex::{Regex, RegexBuilder};

/// 单条正则的最大字符数
pub const MAX_REGEX_PATTERN_CHARS: usize = 512;
/// RP / SillyTavern 正则脚本的最大字节数
pub const MAX_RP_REGEX_PATTERN_BYTES: usize = 8192;
/// 正则编译体积与匹配缓存上限（字节）
pub const REGEX_SIZE_LIMIT_BYTES: usize = 256 * 1024;
/// 单条文本进入规则管线的最大字符数，超出部分不参与匹配
pub const MAX_RULE_INPUT_CHARS: usize = 32 * 1024;

const BACKTRACK_LIMIT: usize = 500_000;
/// 仅作兜底：主要由回溯上限与输入长度约束。取值过小会让正常规则在机器繁忙时被跳过
const REPLACE_TIME_BUDGET: Duration = Duration::from_secs(2);
const MAX_REPLACED_BYTES: usize = 512 * 1024;
const COMPILED_CACHE_CAPACITY: usize = 256;

type CompileResult = Result<Arc<Regex>, String>;

fn compile_uncached_with_limit(pattern: &str, max_chars: usize, max_bytes: Option<usize>) -> CompileResult {
    if let Some(byte_limit) = max_bytes
        && pattern.len() > byte_limit
    {
        return Err(format!(
            "规则过长（{} 字节），最多 {byte_limit} 字节",
            pattern.len()
        ));
    }
    let chars = pattern.chars().count();
    if chars > max_chars {
        return Err(format!("规则过长（{chars} 字），最多 {max_chars} 字"));
    }
    RegexBuilder::new(pattern)
        .delegate_size_limit(REGEX_SIZE_LIMIT_BYTES)
        .delegate_dfa_size_limit(REGEX_SIZE_LIMIT_BYTES)
        .backtrack_limit(BACKTRACK_LIMIT)
        .build()
        .map(Arc::new)
        .map_err(|err| format!("规则写法无效或过于复杂：{err}"))
}

fn compile_cached(pattern: &str, max_chars: usize, max_bytes: Option<usize>) -> CompileResult {
    static CACHE: OnceLock<Mutex<HashMap<String, CompileResult>>> = OnceLock::new();
    let max_cache_len = max_bytes.unwrap_or(MAX_REGEX_PATTERN_CHARS * 4);
    if pattern.len() > max_cache_len {
        return compile_uncached_with_limit(pattern, max_chars, max_bytes);
    }
    let cache_key = if let Some(b) = max_bytes {
        format!("b{b}:{pattern}")
    } else {
        format!("c{max_chars}:{pattern}")
    };
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&cache_key)
    {
        return hit.clone();
    }
    let compiled = compile_uncached_with_limit(pattern, max_chars, max_bytes);
    let mut guard = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.len() >= COMPILED_CACHE_CAPACITY {
        guard.clear();
    }
    guard.insert(cache_key, compiled.clone());
    compiled
}

/// 按统一上限编译正则；结果（含失败）会被缓存，避免每条帖子重复编译。
pub fn compile_user_regex(pattern: &str) -> CompileResult {
    compile_cached(pattern, MAX_REGEX_PATTERN_CHARS, None)
}

/// 按字节上限编译用户/导入正则（用于 RP 脚本，上限 `MAX_RP_REGEX_PATTERN_BYTES`）
pub fn compile_user_regex_with_byte_limit(pattern: &str, max_bytes: usize) -> CompileResult {
    compile_cached(pattern, max_bytes, Some(max_bytes))
}

/// 保存或导入规则前的校验；返回可直接展示给用户的中文原因
pub fn validate_user_regex(pattern: &str) -> Result<(), String> {
    compile_user_regex(pattern).map(|_| ())
}

/// 判断是否匹配；编译失败、回溯超限都返回 `Err`
pub fn user_regex_is_match(pattern: &str, text: &str) -> Result<bool, String> {
    compile_user_regex(pattern)?
        .is_match(clamp_rule_input(text))
        .map_err(|err| format!("匹配超出安全上限：{err}"))
}

fn push_bounded(out: &mut String, s: &str, max_bytes: usize) -> Result<(), String> {
    if s.len() > max_bytes.saturating_sub(out.len()) {
        return Err("替换后的文本过长".to_string());
    }
    out.push_str(s);
    Ok(())
}

fn push_trimmed_bounded(
    out: &mut String,
    s: &str,
    trim_strings: &[String],
    max_bytes: usize,
) -> Result<(), String> {
    if trim_strings.is_empty() {
        return push_bounded(out, s, max_bytes);
    }
    let mut cleaned = s.to_string();
    for needle in trim_strings {
        if !needle.is_empty() && cleaned.contains(needle.as_str()) {
            cleaned = cleaned.replace(needle.as_str(), "");
        }
    }
    push_bounded(out, &cleaned, max_bytes)
}

/// 按 `regex::Captures::expand` 同源语法增量展开替换模板，并在每次写入前严格校验输出字节上限，
/// 避免反向引用放大或超长模板在上限检查前触发无界内存分配。
fn expand_replacement_bounded(
    caps: &fancy_regex::Captures<'_>,
    replacement: &str,
    trim_strings: &[String],
    out: &mut String,
    max_bytes: usize,
) -> Result<(), String> {
    let bytes = replacement.as_bytes();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        let Some(rel_dollar) = replacement[cursor..].find('$') else {
            return push_bounded(out, &replacement[cursor..], max_bytes);
        };
        let dollar = cursor + rel_dollar;
        if dollar > cursor {
            push_bounded(out, &replacement[cursor..dollar], max_bytes)?;
        }
        let after = dollar + 1;
        if after >= bytes.len() {
            return push_bounded(out, "$", max_bytes);
        }
        match bytes[after] {
            b'$' => {
                push_bounded(out, "$", max_bytes)?;
                cursor = after + 1;
            }
            b'{' => {
                if let Some(rel_close) = replacement[after + 1..].find('}') {
                    let close = after + 1 + rel_close;
                    let name = &replacement[after + 1..close];
                    let matched = if !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
                        name.parse::<usize>().ok().and_then(|idx| caps.get(idx))
                    } else {
                        caps.name(name)
                    };
                    if let Some(m) = matched {
                        push_trimmed_bounded(out, m.as_str(), trim_strings, max_bytes)?;
                    }
                    cursor = close + 1;
                } else {
                    push_bounded(out, "$", max_bytes)?;
                    cursor = after;
                }
            }
            b if b.is_ascii_alphanumeric() || b == b'_' => {
                let mut end = after + 1;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                let name = &replacement[after..end];
                let matched = if name.bytes().all(|b| b.is_ascii_digit()) {
                    name.parse::<usize>().ok().and_then(|idx| caps.get(idx))
                } else {
                    caps.name(name)
                };
                if let Some(m) = matched {
                    push_trimmed_bounded(out, m.as_str(), trim_strings, max_bytes)?;
                }
                cursor = end;
            }
            _ => {
                push_bounded(out, "$", max_bytes)?;
                cursor = after;
            }
        }
    }
    Ok(())
}

/// 替换全部匹配（支持 `$1` 等分组引用）；带输入长度、编译缓存、回溯、耗时与增量输出体积上限。
/// 超出任一上限时返回 `Err`，由调用方保留原文。
pub fn user_regex_replace_all(
    pattern: &str,
    text: &str,
    replacement: &str,
) -> Result<String, String> {
    let re = compile_user_regex(pattern)?;
    replace_all_with_compiled(&re, text, replacement, &[])
}

/// 支持自定义字节上限与 SillyTavern `trim_strings` 的安全正则替换（用于 RP 正则脚本，全部匹配）。
pub fn user_regex_replace_all_rp(
    pattern: &str,
    text: &str,
    replacement: &str,
    trim_strings: &[String],
) -> Result<String, String> {
    user_regex_replace_rp(pattern, text, replacement, trim_strings, true)
}

/// 支持自定义字节上限、`trim_strings` 与 `/g` 开关的安全正则替换（`global = false` 仅替换首个匹配）。
pub fn user_regex_replace_rp(
    pattern: &str,
    text: &str,
    replacement: &str,
    trim_strings: &[String],
    global: bool,
) -> Result<String, String> {
    let re = compile_user_regex_with_byte_limit(pattern, MAX_RP_REGEX_PATTERN_BYTES)?;
    replace_with_compiled(&re, text, replacement, trim_strings, global)
}

fn replace_all_with_compiled(
    re: &Regex,
    text: &str,
    replacement: &str,
    trim_strings: &[String],
) -> Result<String, String> {
    replace_with_compiled(re, text, replacement, trim_strings, true)
}

fn replace_with_compiled(
    re: &Regex,
    text: &str,
    replacement: &str,
    trim_strings: &[String],
    global: bool,
) -> Result<String, String> {
    if text.len() > MAX_RULE_INPUT_CHARS * 4 || text.chars().count() > MAX_RULE_INPUT_CHARS {
        return Err(format!("待替换文本过长，最多 {MAX_RULE_INPUT_CHARS} 字"));
    }
    if replacement.len() > MAX_REPLACED_BYTES {
        return Err("替换模板过长".to_string());
    }
    let started = Instant::now();
    let mut out = String::with_capacity(text.len().min(MAX_REPLACED_BYTES));
    let mut last_end = 0usize;
    for found in re.captures_iter(text) {
        let caps = found.map_err(|err| format!("匹配超出安全上限：{err}"))?;
        let Some(whole) = caps.get(0) else {
            continue;
        };
        push_bounded(&mut out, &text[last_end..whole.start()], MAX_REPLACED_BYTES)?;
        expand_replacement_bounded(&caps, replacement, trim_strings, &mut out, MAX_REPLACED_BYTES)?;
        last_end = whole.end();
        if started.elapsed() > REPLACE_TIME_BUDGET {
            return Err("替换耗时过长".to_string());
        }
        if !global {
            break;
        }
    }
    push_bounded(&mut out, &text[last_end..], MAX_REPLACED_BYTES)?;
    Ok(out)
}

/// 按字符边界截取进入规则管线的文本
pub fn clamp_rule_input(text: &str) -> &str {
    if text.len() <= MAX_RULE_INPUT_CHARS {
        return text;
    }
    match text.char_indices().nth(MAX_RULE_INPUT_CHARS) {
        Some((idx, _)) => &text[..idx],
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pathological_patterns_return_errors_instead_of_panicking() {
        let started = Instant::now();
        // 审查报告中的实测样例：回溯超限曾直接 panic
        let bomb = r"(?:(\w)\1*)+!";
        let text = "a".repeat(30);
        assert!(user_regex_is_match(bomb, &text).is_err());
        assert!(user_regex_replace_all(bomb, &text, "x").is_err());
        let lookaround_bomb = r"(?=(a+)+$)(a|aa)+\1!";
        let _ = user_regex_replace_all(lookaround_bomb, &"a".repeat(60), "x");
        // 编译体积超限
        assert!(compile_user_regex(r"(?:\w{100}){100}").is_err());
        // 规则过长、语法错误
        assert!(compile_user_regex(&"a".repeat(MAX_REGEX_PATTERN_CHARS + 1)).is_err());
        assert!(compile_user_regex("[unclosed").is_err());
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "异常规则必须很快被截断：{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn replacement_supports_groups_and_caps_output_growth() {
        assert_eq!(
            user_regex_replace_all(r"(\d)-(?=\d)", "1-2-3", "$1").unwrap(),
            "123"
        );
        assert_eq!(user_regex_replace_all("z", "没有匹配", "x").unwrap(), "没有匹配");
        assert!(user_regex_replace_all("", &"字".repeat(2_000), &"膨胀".repeat(200)).is_err());
    }

    #[test]
    fn clamp_keeps_character_boundaries() {
        let long = "贴".repeat(MAX_RULE_INPUT_CHARS + 5);
        assert_eq!(clamp_rule_input(&long).chars().count(), MAX_RULE_INPUT_CHARS);
        assert_eq!(clamp_rule_input("短文本"), "短文本");
    }

    #[test]
    fn user_regex_replace_all_enforces_input_cap_and_incremental_output_cap() {
        // 输入超限直接拒绝，避免无界内存占用
        let huge_input = "a".repeat(MAX_RULE_INPUT_CHARS + 1);
        assert!(user_regex_replace_all("a", &huge_input, "b").is_err());

        // 替换模板超限直接拒绝
        let huge_tpl = "x".repeat(MAX_REPLACED_BYTES + 1);
        assert!(user_regex_replace_all("a", "a", &huge_tpl).is_err());

        // 反向引用放大超过 MAX_REPLACED_BYTES 必须在展开过程中被增量拦截
        let chunk = "k".repeat(16 * 1024);
        let amp_tpl = "$1".repeat(64);
        assert!(user_regex_replace_all("(.+)", &chunk, &amp_tpl).is_err());

        // 尾段未匹配文本拼入后超限同样被拦截
        let big_tail = format!("hit{}", "z".repeat(MAX_RULE_INPUT_CHARS - 3));
        assert!(
            user_regex_replace_all("hit", &big_tail, &"y".repeat(MAX_REPLACED_BYTES - 100)).is_err()
        );

        // 常规分组与转义语义保持一致
        assert_eq!(
            user_regex_replace_all(r"(?<num>\d+)", "a12b", "$$-${num}-${1}-$num").unwrap(),
            "a$-12-12-12b"
        );
    }
}
