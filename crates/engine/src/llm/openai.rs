//! OpenAI 兼容协议请求构造、响应解析与流式 SSE 增量解析

use serde_json::{Value, json};
use tieba_prime_domain::ModelProtocol;

use crate::EngineError;

use super::json_extract::{merge_thinking, split_thinking};
use super::sse_usage::{OpenAiSseState, parse_openai_usage};
use super::ssrf::normalized_base_or_trim;
use super::thinking::apply_openai_thinking_and_compat;
use super::{
    LlmMessage, LlmResponse, LlmStreamChunk, LlmToolCall, LlmToolDef, ResolvedProvider,
    parse_tool_call_arguments,
};

/// 构造 OpenAI 兼容协议请求（URL、请求头、JSON 请求体）
pub fn build_openai_request(
    provider: &ResolvedProvider,
    messages: &[LlmMessage],
    tools: &[LlmToolDef],
    stream: bool,
) -> (String, Vec<(String, String)>, Value) {
    build_openai_request_with_options(provider, messages, tools, stream, false)
}

/// 构造 OpenAI 兼容协议请求（支持可选 JSON 结构化输出模式）
pub fn build_openai_request_with_options(
    provider: &ResolvedProvider,
    messages: &[LlmMessage],
    tools: &[LlmToolDef],
    stream: bool,
    json_mode: bool,
) -> (String, Vec<(String, String)>, Value) {
    let base = normalized_base_or_trim(ModelProtocol::OpenAiCompat, &provider.provider.base_url);
    let url = if base.ends_with("/chat/completions") {
        base
    } else {
        format!("{base}/chat/completions")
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
            if m.role == "tool" {
                json!({
                    "role": "tool",
                    "tool_call_id": m.tool_call_id.clone().unwrap_or_default(),
                    "content": m.content,
                })
            } else if m.role == "assistant" && !m.tool_calls.is_empty() {
                let tcs: Vec<Value> = m
                    .tool_calls
                    .iter()
                    .map(|tc| {
                        json!({
                            "id": tc.id,
                            "type": "function",
                            "function": {
                                "name": tc.name,
                                "arguments": serde_json::to_string(&tc.arguments).unwrap_or_else(|_| "{}".to_string()),
                            }
                        })
                    })
                    .collect();
                let mut obj = json!({
                    "role": "assistant",
                    "content": if m.content.is_empty() { Value::Null } else { Value::String(m.content.clone()) },
                    "tool_calls": tcs,
                });
                if let Some(rc) = m.reasoning_content.as_deref().filter(|s| !s.is_empty()) {
                    obj["reasoning_content"] = Value::String(rc.to_string());
                }
                obj
            } else if !m.images.is_empty() {
                let mut parts = Vec::with_capacity(m.images.len() + 1);
                if !m.content.is_empty() {
                    parts.push(json!({ "type": "text", "text": m.content }));
                }
                for img in &m.images {
                    parts.push(json!({
                        "type": "image_url",
                        "image_url": {
                            "url": format!("data:{};base64,{}", img.mime_type, img.data_base64),
                            "detail": "low",
                        }
                    }));
                }
                json!({
                    "role": m.role,
                    "content": parts,
                })
            } else {
                json!({
                    "role": m.role,
                    "content": m.content,
                })
            }
        })
        .collect();

    let mut body = json!({
        "model": provider.provider.model_name,
        "messages": api_messages,
        "max_tokens": provider.provider.max_tokens,
        "temperature": provider.provider.temperature,
        "stream": stream,
    });

    if stream {
        body["stream_options"] = json!({ "include_usage": true });
    }

    if let Some(ov) = provider.sampling_overrides.as_ref() {
        if let Some(v) = ov.temperature {
            body["temperature"] = json!(v);
        }
        if let Some(v) = ov.max_tokens {
            body["max_tokens"] = json!(v);
        }
        if let Some(v) = ov.top_p {
            body["top_p"] = json!(v);
        }
        if let Some(v) = ov.top_k {
            body["top_k"] = json!(v);
        }
        if let Some(v) = ov.min_p {
            body["min_p"] = json!(v);
        }
        if let Some(v) = ov.presence_penalty {
            body["presence_penalty"] = json!(v);
        }
        if let Some(v) = ov.frequency_penalty {
            body["frequency_penalty"] = json!(v);
        }
        if let Some(v) = ov.repetition_penalty {
            body["repetition_penalty"] = json!(v);
        }
        if !ov.stop.is_empty() {
            body["stop"] = json!(ov.stop);
        }
    }

    if json_mode {
        body["response_format"] = json!({ "type": "json_object" });
    }

    apply_openai_thinking_and_compat(&mut body, provider);

    if !tools.is_empty() && provider.provider.supports_tools {
        let tool_defs: Vec<Value> = tools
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
        body["tools"] = Value::Array(tool_defs);
    }

    (url, headers, body)
}

/// 解析 OpenAI 兼容协议响应 JSON
pub fn parse_openai_response(body: &Value) -> Result<LlmResponse, EngineError> {
    let choice = body
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| EngineError::Parse("响应中缺少 choices 字段".to_string()))?;

    let message = choice
        .get("message")
        .ok_or_else(|| EngineError::Parse("响应中缺少 choices[0].message".to_string()))?;

    let raw_content = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let reasoning_field = message
        .get("reasoning_content")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let (content, tag_thinking) = split_thinking(raw_content);
    let thinking = merge_thinking(reasoning_field, tag_thinking);

    let mut tool_calls = Vec::new();
    if let Some(arr) = message.get("tool_calls").and_then(Value::as_array) {
        for (idx, tc) in arr.iter().enumerate() {
            let id = tc
                .get("id")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("call_{idx}"));
            let func = tc.get("function").unwrap_or(&Value::Null);
            let name = func
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let args_val = match func.get("arguments") {
                Some(Value::String(s)) => parse_tool_call_arguments(&name, s)?,
                Some(Value::Null) | None => json!({}),
                Some(other) if other.is_object() => other.clone(),
                Some(_) => {
                    return Err(EngineError::Parse(format!(
                        "工具调用「{name}」参数必须为 JSON 对象"
                    )));
                }
            };
            if !name.is_empty() {
                tool_calls.push(LlmToolCall {
                    id,
                    name,
                    arguments: args_val,
                });
            }
        }
    }

    let usage = body.get("usage").map(parse_openai_usage).unwrap_or_default();

    let finish_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Ok(LlmResponse {
        content,
        thinking,
        thinking_signature: None,
        tool_calls,
        usage,
        finish_reason,
    })
}

/// 解析 OpenAI 兼容协议单条 SSE `data:` 负载（无状态包装）
pub fn parse_openai_sse_data(data: &str) -> Result<Option<LlmStreamChunk>, EngineError> {
    let mut state = OpenAiSseState::default();
    parse_openai_sse_data_with_state(data, &mut state)
}

/// 解析 OpenAI 兼容协议单条 SSE `data:` 负载（带流式 `delta.tool_calls` 增量状态）
pub fn parse_openai_sse_data_with_state(
    data: &str,
    state: &mut OpenAiSseState,
) -> Result<Option<LlmStreamChunk>, EngineError> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed == "[DONE]" {
        let tool_calls = state.take_tool_calls()?;
        return Ok(Some(LlmStreamChunk {
            tool_calls,
            done: true,
            ..Default::default()
        }));
    }

    let v: Value = serde_json::from_str(trimmed)
        .map_err(|e| EngineError::Parse(format!("OpenAI SSE 解析失败：{e}")))?;

    let usage = v.get("usage").map(parse_openai_usage);

    let choice = v
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first());

    let Some(choice) = choice else {
        return Ok(usage.map(|u| LlmStreamChunk {
            usage: Some(u),
            ..Default::default()
        }));
    };

    let delta = choice.get("delta").unwrap_or(&Value::Null);
    let delta_content = delta
        .get("content")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let delta_thinking = delta
        .get("reasoning_content")
        .and_then(Value::as_str)
        .or_else(|| delta.get("reasoning").and_then(Value::as_str))
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    if let Some(arr) = delta.get("tool_calls").and_then(Value::as_array) {
        for tc in arr {
            let id_opt = tc
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let idx = tc
                .get("index")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or_else(|| {
                    if id_opt.is_some() {
                        state.pending_tool_calls.len()
                    } else {
                        state
                            .pending_tool_calls
                            .keys()
                            .next_back()
                            .copied()
                            .unwrap_or(0)
                    }
                });
            let entry = state.pending_tool_calls.entry(idx).or_default();
            if let Some(id) = id_opt {
                entry.id = id.to_string();
            }
            if let Some(func) = tc.get("function") {
                if let Some(name) = func
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    entry.name.push_str(name);
                }
                if let Some(args) = func.get("arguments") {
                    if let Some(s) = args.as_str() {
                        entry.arguments.push_str(s);
                    } else if !args.is_null() {
                        entry.arguments.push_str(&args.to_string());
                    }
                }
            }
        }
    }

    let done = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .is_some();
    let tool_calls = if done {
        state.take_tool_calls()?
    } else {
        Vec::new()
    };

    if delta_content.is_none()
        && delta_thinking.is_none()
        && tool_calls.is_empty()
        && !done
        && usage.is_none()
    {
        return Ok(None);
    }

    Ok(Some(LlmStreamChunk {
        delta_content,
        delta_thinking,
        thinking_signature: None,
        tool_calls,
        done,
        usage,
    }))
}

