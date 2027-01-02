//! 上游「上下文超限」报错识别与静默降级预算（四协议及常见网关通用）

use std::sync::LazyLock;

use regex::Regex;

use crate::EngineError;
use crate::llm::{LlmMessage, LlmToolDef};
use crate::rules::estimate_tokens;

/// 单次对话最多静默降级重发次数
pub(super) const MAX_CONTEXT_DEGRADE_RETRIES: usize = 2;

/// 降级重发时输出上限的最低保底
const MIN_DEGRADED_MAX_TOKENS: u32 = 256;

/// 判断模型报错是否为「输入超出上下文窗口」。限流类的「token 过多」不算。
pub fn is_context_length_exceeded_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    const DEFINITE: &[&str] = &[
        "context_length_exceeded",
        "maximum context length",
        "max context length",
        "context length exceeded",
        "prompt is too long",
        "prompt too long",
        "input is too long",
        "exceeds the maximum number of tokens",
        "exceed context limit",
        "exceeds the context window",
        "exceeds the context length",
        "exceeds the available context size",
        "exceed_context_size",
        "max_context_length",
        "reduce the length of the messages",
        "超出最大上下文",
        "超过最大上下文",
        "上下文长度超",
    ];
    if DEFINITE.iter().any(|p| lower.contains(p)) {
        return true;
    }
    const RATE_LIMIT: &[&str] = &[
        "rate limit",
        "rate_limit",
        "per minute",
        "per day",
        "tokens per",
        "throttl",
        "quota",
        "please wait",
    ];
    if RATE_LIMIT.iter().any(|p| lower.contains(p)) {
        return false;
    }
    if lower.contains("too many tokens") {
        return true;
    }
    const SUBJECTS: &[&str] = &[
        "context window",
        "context_window",
        "context length",
        "context size",
        "input token count",
    ];
    const OVERFLOW: &[&str] = &[
        "exceed",
        "too long",
        "too large",
        "overflow",
        "over the limit",
        "larger than",
        "greater than",
    ];
    SUBJECTS.iter().any(|p| lower.contains(p)) && OVERFLOW.iter().any(|p| lower.contains(p))
}

/// 从超限报错中提取上游允许的最大 token 数；未给出具体数字时返回 `None`。
pub fn parse_upstream_context_limit(msg: &str) -> Option<u32> {
    // 按可信度从高到低排列，先命中者生效
    static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            r"maximum context length (?:is |of )?(\d[\d,]*)",
            r"exceeds the maximum number of tokens(?: allowed)?\s*(?:\(|of |is |: ?)\s*(\d[\d,]*)",
            r">\s*(\d[\d,]*)\s*maximum",
            r"context limit:?\s*\d[\d,]*\s*\+\s*\d[\d,]*\s*>\s*(\d[\d,]*)",
            r#"max(?:imum)?[ _]context[ _](?:length|window|size)\\?"?(?: is| of|\s*[:=]|\s*\()?\s*(\d[\d,]*)"#,
            r#"n_ctx\\?"?\s*[:=]\s*(\d[\d,]*)"#,
            r"context (?:window|length|size|limit)(?: of| is|\s*[:=]|\s*\()\s*(\d[\d,]*)",
            r"limit of (\d[\d,]*)",
            r"maximum (?:is |of |allowed is )(\d[\d,]*)",
            r">\s*(\d[\d,]*)",
        ]
        .iter()
        .filter_map(|p| Regex::new(p).ok())
        .collect()
    });
    let lower = msg.to_ascii_lowercase();
    PATTERNS.iter().find_map(|re| {
        re.captures(&lower)
            .and_then(|c| c.get(1))
            .and_then(|m| m.as_str().replace(',', "").parse::<u32>().ok())
            .filter(|n| (MIN_DEGRADED_MAX_TOKENS..=20_000_000).contains(n))
    })
}

/// 一次降级重发的预算
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DegradePlan {
    /// 本次请求收紧后的输出上限
    pub max_tokens: u32,
    /// 本次请求的输入 token 目标
    pub input_budget: u32,
}

/// 依据上游上限（若报错给出）与已发送估算量收紧预算；`attempt` 从 0 起。
pub(super) fn plan_context_degrade(
    limit: Option<u32>,
    current_max_tokens: u32,
    sent_input_tokens: u32,
    attempt: usize,
) -> DegradePlan {
    let percent = |v: u32, pct: u64| (u64::from(v) * pct / 100) as u32;
    match limit {
        Some(limit) => {
            let degraded_context = percent(limit, 90);
            let max_tokens =
                current_max_tokens.min((limit / 4).max(MIN_DEGRADED_MAX_TOKENS));
            // 本地估算可能低于上游实际计数，所以同时要求比上次发送量更小
            let keep = if attempt == 0 { 85 } else { 70 };
            DegradePlan {
                max_tokens,
                input_budget: degraded_context
                    .saturating_sub(max_tokens)
                    .min(percent(sent_input_tokens, keep)),
            }
        }
        None => DegradePlan {
            max_tokens: current_max_tokens,
            input_budget: percent(sent_input_tokens, 70),
        },
    }
}

/// 估算一次请求的输入 token（消息正文 + 工具调用参数 + 工具定义）
pub(super) fn estimate_prompt_tokens(messages: &[LlmMessage], tools: &[LlmToolDef]) -> u32 {
    let from_messages = messages.iter().flat_map(|m| {
        std::iter::once(estimate_tokens(&m.content)).chain(
            m.tool_calls
                .iter()
                .map(|c| estimate_tokens(&c.arguments.to_string())),
        )
    });
    from_messages.fold(estimate_tool_tokens(tools), u32::saturating_add)
}

/// 估算工具定义占用的输入 token
pub fn estimate_tool_tokens(tools: &[LlmToolDef]) -> u32 {
    tools.iter().fold(0u32, |acc, t| {
        acc.saturating_add(estimate_tokens(&t.name))
            .saturating_add(estimate_tokens(&t.description))
            .saturating_add(estimate_tokens(&t.parameters.to_string()))
    })
}

/// 非 RP 链路的历史裁剪：`messages[1..=history_len]` 为旧历史，从最旧开始裁到预算内（至少裁一条）。
pub(super) fn trim_plain_history(
    messages: &mut Vec<LlmMessage>,
    history_len: &mut usize,
    tools: &[LlmToolDef],
    input_budget: u32,
) {
    let mut total = estimate_prompt_tokens(messages, tools);
    let mut drop = 0;
    while drop < *history_len && (drop == 0 || total > input_budget) {
        total = total.saturating_sub(estimate_tokens(&messages[1 + drop].content));
        drop += 1;
    }
    messages.drain(1..1 + drop);
    *history_len -= drop;
}

/// 降级后仍无法放下时给用户的明确提示
pub(super) fn context_overflow_error(estimated: u32, limit: Option<u32>) -> EngineError {
    EngineError::ContextOverflow(match limit {
        Some(limit) => format!(
            "上下文设置超量：当前固定提示词约 {estimated} tokens，已超出上游模型上下文上限（{limit} tokens），请调低预设的「上下文长度」或精简角色卡/世界书。"
        ),
        None => format!(
            "上下文设置超量：当前请求约 {estimated} tokens，已超出上游模型允许的最大上下文，请调低预设的「上下文长度」或精简角色卡/世界书。"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_parses_overflow_errors_across_protocols() {
        let cases: &[(&str, Option<u32>)] = &[
            (
                r#"模型服务返回错误状态 400 Bad Request：{"error":{"message":"This model's maximum context length is 128000 tokens. However, your messages resulted in 130511 tokens.","code":"context_length_exceeded"}}"#,
                Some(128_000),
            ),
            (
                r#"{"error":{"message":"Your input exceeds the context window of this model. Please adjust your input and try again.","code":"context_length_exceeded"}}"#,
                None,
            ),
            (
                "This model's maximum context length is 65536 tokens. However, you requested 70000 tokens (61808 in the messages, 8192 in the completion).",
                Some(65_536),
            ),
            (
                r#"{"type":"invalid_request_error","message":"prompt is too long: 205000 tokens > 200000 maximum"}"#,
                Some(200_000),
            ),
            (
                "input length and `max_tokens` exceed context limit: 188240 + 21333 > 200000, decrease input length or `max_tokens` and try again",
                Some(200_000),
            ),
            (
                "The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).",
                Some(1_048_576),
            ),
            (
                r#"{"error":{"code":400,"message":"the request exceeds the available context size, try increasing it","type":"exceed_context_size_error","n_prompt_tokens":5000,"n_ctx":4096}}"#,
                Some(4096),
            ),
            ("the input length exceeds the context length", None),
            (
                r#"{"error":"max_context_length: 32768, prompt has too many tokens"}"#,
                Some(32_768),
            ),
            ("Input is too long for requested model.", None),
            ("请求超过最大上下文限制", None),
            ("context window limit of 8,192 exceeded", Some(8192)),
        ];
        for (msg, limit) in cases {
            assert!(is_context_length_exceeded_error(msg), "应识别为超限：{msg}");
            assert_eq!(parse_upstream_context_limit(msg), *limit, "{msg}");
        }
    }

    #[test]
    fn rate_limits_and_other_errors_are_not_context_overflow() {
        for msg in [
            "429 Too Many Requests: Too many tokens, please wait before trying again.",
            "Rate limit reached: Request too large, limit 30000 tokens per minute",
            "401 Unauthorized: invalid api key",
            "max_tokens is too large: 100000. This model supports at most 16384 completion tokens",
            "Unsupported parameter: 'temperature'",
        ] {
            assert!(!is_context_length_exceeded_error(msg), "{msg}");
        }
    }

    #[test]
    fn degrade_plan_tightens_output_and_always_shrinks_input() {
        // 上限远大于输出上限：输出保持不变，输入比上次发送量小
        let plan = plan_context_degrade(Some(200_000), 8192, 100_000, 0);
        assert_eq!(plan.max_tokens, 8192);
        assert_eq!(plan.input_budget, 85_000);
        // 输出上限撑满上游窗口：压到 limit / 4
        let plan = plan_context_degrade(Some(8192), 8192, 20_000, 0);
        assert_eq!(plan.max_tokens, 2048);
        assert_eq!(plan.input_budget, 8192 * 90 / 100 - 2048);
        // 未给出上限：按上次发送量的 70% 收紧
        let plan = plan_context_degrade(None, 4096, 10_000, 1);
        assert_eq!((plan.max_tokens, plan.input_budget), (4096, 7000));
    }

    #[test]
    fn plain_history_trim_drops_oldest_first() {
        let mut messages = vec![
            LlmMessage::system("系统"),
            LlmMessage::user("最旧".repeat(100)),
            LlmMessage::assistant("较新"),
            LlmMessage::user("当前问题"),
        ];
        let mut history_len = 2;
        trim_plain_history(&mut messages, &mut history_len, &[], 20);
        assert_eq!(history_len, 1);
        assert_eq!(messages[1].content, "较新");
        assert_eq!(messages.last().unwrap().content, "当前问题");
    }
}
