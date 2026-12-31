//! 有界 HTTP 响应体读取与 Ollama `/api/chat` 协议实现

use serde_json::{Value, json};
use tieba_prime_domain::ModelProtocol;

use crate::EngineError;

use super::json_extract::{merge_thinking, split_thinking};
use super::ssrf::normalized_base_or_trim;
use super::streaming::sanitize_llm_reqwest_error;
use super::thinking::apply_ollama_thinking;
use super::{
    LlmMessage, LlmResponse, LlmStreamChunk, LlmToolCall, LlmToolDef, LlmUsage, ResolvedProvider,
};

/// 非流式 LLM HTTP 响应体最大允许字节数（16 MiB），防止异常上游响应耗尽内存
pub(super) const MAX_LLM_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
/// 错误响应体读取上限（256 KiB）
pub(super) const MAX_LLM_ERROR_BODY_BYTES: usize = 256 * 1024;

/// 以分块流式方式有界读取 HTTP 响应文本，超过 `max_bytes` 立即中止并返回错误
pub(super) async fn read_response_text_bounded(
    mut resp: reqwest::Response,
    max_bytes: usize,
    context: &str,
) -> Result<String, EngineError> {
    if let Some(content_len) = resp.content_length()
        && content_len > max_bytes as u64
    {
        return Err(EngineError::Llm(format!(
            "{context}：上游响应体过大（{content_len} 字节，上限 {max_bytes} 字节）"
        )));
    }
    let initial = resp
        .content_length()
        .and_then(|n| usize::try_from(n).ok())
        .map(|n| n.min(max_bytes))
        .unwrap_or(0);
    let mut buf = Vec::with_capacity(initial);
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| sanitize_llm_reqwest_error(context, e))?
    {
        if chunk.len() > max_bytes.saturating_sub(buf.len()) {
            return Err(EngineError::Llm(format!(
                "{context}：上游响应体超过安全上限（{max_bytes} 字节）"
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf)
        .map_err(|e| EngineError::Llm(format!("{context}：上游响应不是有效 UTF-8：{e}")))
}

/// 构造 Ollama `/api/chat` 请求
pub fn build_ollama_request(
    provider: &ResolvedProvider,
    messages: &[LlmMessage],
    tools: &[LlmToolDef],
    stream: bool,
) -> (String, Vec<(String, String)>, Value) {
    build_ollama_request_with_options(provider, messages, tools, stream, false)
}

/// 构造 Ollama `/api/chat` 请求（支持可选 JSON 输出模式）
pub fn build_ollama_request_with_options(
    provider: &ResolvedProvider,
    messages: &[LlmMessage],
    tools: &[LlmToolDef],
    stream: bool,
    json_mode: bool,
) -> (String, Vec<(String, String)>, Value) {
    let raw_base = normalized_base_or_trim(ModelProtocol::Ollama, &provider.provider.base_url);
    let base = raw_base.strip_suffix("/v1").unwrap_or(&raw_base);
    let url = if base.ends_with("/api/chat") {
        base.to_string()
    } else {
        format!("{base}/api/chat")
    };

    let mut headers = Vec::new();
    if let Some(key) = provider.secret_key.as_deref().filter(|k| !k.is_empty()) {
        headers.push(("Authorization".to_string(), format!("Bearer {key}")));
    }
    if url.contains("opencode.ai")
        && url.contains("/go")
        && !provider
            .provider
            .extra_headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("x-opencode-session"))
    {
        headers.push((
            "x-opencode-session".to_string(),
            "ses_tieba_prime".to_string(),
        ));
    }
    headers.extend(provider.provider.extra_headers.clone());

    let api_messages: Vec<Value> = messages
        .iter()
        .map(|m| {
            let mut obj = json!({
                "role": m.role,
                "content": m.content,
            });
            if !m.images.is_empty() {
                obj["images"] = Value::Array(
                    m.images
                        .iter()
                        .map(|img| Value::String(img.data_base64.clone()))
                        .collect(),
                );
            }
            if m.role == "assistant" && !m.tool_calls.is_empty() {
                let tcs: Vec<Value> = m
                    .tool_calls
                    .iter()
                    .map(|tc| {
                        json!({
                            "function": {
                                "name": tc.name,
                                "arguments": tc.arguments,
                            }
                        })
                    })
                    .collect();
                obj["tool_calls"] = Value::Array(tcs);
            }
            obj
        })
        .collect();

    let mut options = json!({
        "num_predict": provider.provider.max_tokens,
        "temperature": provider.provider.temperature,
    });
    if let Some(ov) = provider.sampling_overrides.as_ref() {
        if let Some(v) = ov.temperature {
            options["temperature"] = json!(v);
        }
        if let Some(v) = ov.max_tokens {
            options["num_predict"] = json!(v);
        }
        if let Some(v) = ov.top_p {
            options["top_p"] = json!(v);
        }
        if let Some(v) = ov.top_k {
            options["top_k"] = json!(v);
        }
        if let Some(v) = ov.min_p {
            options["min_p"] = json!(v);
        }
        if let Some(v) = ov.presence_penalty {
            options["presence_penalty"] = json!(v);
        }
        if let Some(v) = ov.frequency_penalty {
            options["frequency_penalty"] = json!(v);
        }
        if let Some(v) = ov.repetition_penalty {
            options["repeat_penalty"] = json!(v);
        }
        if !ov.stop.is_empty() {
            options["stop"] = json!(ov.stop);
        }
    }

    let mut body = json!({
        "model": provider.provider.model_name,
        "messages": api_messages,
        "stream": stream,
        "options": options
    });

    if json_mode {
        body["format"] = Value::String("json".to_string());
    }
    apply_ollama_thinking(&mut body, provider);

    if !tools.is_empty() && provider.provider.supports_tools {
        let defs: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    }
                })
            })
            .collect();
        body["tools"] = Value::Array(defs);
    }

    (url, headers, body)
}

/// 解析 Ollama `/api/chat` 响应 JSON
pub fn parse_ollama_response(body: &Value) -> Result<LlmResponse, EngineError> {
    let message = body
        .get("message")
        .ok_or_else(|| EngineError::Parse("Ollama 响应中缺少 message".to_string()))?;

    let raw_content = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let thinking_field = message
        .get("thinking")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let (content, tag_thinking) = split_thinking(raw_content);
    let thinking = merge_thinking(thinking_field, tag_thinking);

    let mut tool_calls = Vec::new();
    if let Some(arr) = message.get("tool_calls").and_then(Value::as_array) {
        for (idx, tc) in arr.iter().enumerate() {
            let func = tc.get("function").unwrap_or(&Value::Null);
            let name = func
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let args = func.get("arguments").cloned().unwrap_or_else(|| json!({}));
            if !name.is_empty() {
                tool_calls.push(LlmToolCall {
                    id: format!("ollama_call_{idx}"),
                    name,
                    arguments: args,
                });
            }
        }
    }

    let prompt_tokens = body
        .get("prompt_eval_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let completion_tokens = body.get("eval_count").and_then(Value::as_u64).unwrap_or(0);

    Ok(LlmResponse {
        content,
        thinking,
        thinking_signature: None,
        tool_calls,
        usage: LlmUsage {
            prompt_tokens,
            completion_tokens,
            total_tokens: prompt_tokens + completion_tokens,
            cached_input_tokens: 0,
            cache_creation_tokens: 0,
        },
        finish_reason: body
            .get("done_reason")
            .and_then(Value::as_str)
            .map(ToString::to_string),
    })
}

/// 解析 Ollama NDJSON 流单行
pub fn parse_ollama_ndjson_line(line: &str) -> Result<Option<LlmStreamChunk>, EngineError> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let cleaned = trimmed.strip_prefix("data:").map(str::trim).unwrap_or(trimmed);
    if cleaned == "[DONE]" {
        return Ok(Some(LlmStreamChunk {
            done: true,
            ..Default::default()
        }));
    }
    let v: Value = serde_json::from_str(cleaned)
        .map_err(|e| EngineError::Parse(format!("Ollama 流解析失败：{e}")))?;

    let msg = v.get("message").unwrap_or(&Value::Null);
    let delta_content = msg
        .get("content")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let delta_thinking = msg
        .get("thinking")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let mut tool_calls = Vec::new();
    if let Some(arr) = msg.get("tool_calls").and_then(Value::as_array) {
        for (idx, tc) in arr.iter().enumerate() {
            if let Some(func) = tc.get("function") {
                let name = func
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if !name.is_empty() {
                    let arguments = func.get("arguments").cloned().unwrap_or_else(|| json!({}));
                    tool_calls.push(LlmToolCall {
                        id: tc
                            .get("id")
                            .and_then(Value::as_str)
                            .map(ToString::to_string)
                            .unwrap_or_else(|| format!("ollama_call_{idx}")),
                        name,
                        arguments,
                    });
                }
            }
        }
    }
    let done = v.get("done").and_then(Value::as_bool).unwrap_or(false);
    let usage = if done {
        let p = v
            .get("prompt_eval_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let c = v.get("eval_count").and_then(Value::as_u64).unwrap_or(0);
        if p + c > 0 {
            Some(LlmUsage {
                prompt_tokens: p,
                completion_tokens: c,
                total_tokens: p + c,
                cached_input_tokens: 0,
                cache_creation_tokens: 0,
            })
        } else {
            None
        }
    } else {
        None
    };

    Ok(Some(LlmStreamChunk {
        delta_content,
        delta_thinking,
        thinking_signature: None,
        tool_calls,
        done,
        usage,
    }))
}
