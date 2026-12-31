//! Anthropic Messages 协议请求构造、响应解析与流式 SSE 增量解析

use serde_json::{Value, json};
use tieba_prime_domain::ModelProtocol;

use crate::EngineError;

use super::json_extract::{merge_thinking, split_thinking};
use super::sse_usage::{AnthropicPartialToolCall, AnthropicSseUsageState, parse_anthropic_usage};
use super::ssrf::normalized_base_or_trim;
use super::thinking::apply_anthropic_thinking;
use super::{
    LlmMessage, LlmResponse, LlmStreamChunk, LlmToolCall, LlmToolDef, LlmUsage, ResolvedProvider,
};

fn push_anthropic_user_blocks(api_messages: &mut Vec<Value>, new_blocks: Vec<Value>) {
    if new_blocks.is_empty() {
        return;
    }
    if let Some(last) = api_messages.last_mut()
        && last.get("role").and_then(Value::as_str) == Some("user")
    {
        match last.get_mut("content") {
            Some(Value::Array(arr)) => {
                arr.extend(new_blocks);
                return;
            }
            Some(Value::String(prev)) => {
                let mut merged = Vec::with_capacity(new_blocks.len() + 1);
                if !prev.is_empty() {
                    merged.push(json!({ "type": "text", "text": prev.clone() }));
                }
                merged.extend(new_blocks);
                last["content"] = Value::Array(merged);
                return;
            }
            _ => {}
        }
    }
    api_messages.push(json!({
        "role": "user",
        "content": new_blocks,
    }));
}

pub(super) fn push_gemini_user_parts(contents: &mut Vec<Value>, new_parts: Vec<Value>) {
    if new_parts.is_empty() {
        return;
    }
    if let Some(last) = contents.last_mut()
        && last.get("role").and_then(Value::as_str) == Some("user")
        && let Some(arr) = last.get_mut("parts").and_then(Value::as_array_mut)
    {
        arr.extend(new_parts);
        return;
    }
    contents.push(json!({
        "role": "user",
        "parts": new_parts,
    }));
}

/// 构造 Anthropic Messages API 请求
pub fn build_anthropic_request(
    provider: &ResolvedProvider,
    messages: &[LlmMessage],
    tools: &[LlmToolDef],
    stream: bool,
) -> (String, Vec<(String, String)>, Value) {
    let base = normalized_base_or_trim(ModelProtocol::Anthropic, &provider.provider.base_url);
    let url = if base.ends_with("/v1/messages") {
        base
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    };

    let mut headers = vec![("anthropic-version".to_string(), "2023-06-01".to_string())];
    if let Some(key) = provider.secret_key.as_deref().filter(|k| !k.is_empty()) {
        headers.push(("x-api-key".to_string(), key.to_string()));
    }
    headers.extend(provider.provider.extra_headers.clone());

    let mut system_parts = Vec::new();
    let mut api_messages = Vec::new();

    for m in messages {
        match m.role.as_str() {
            "system" => {
                if !m.content.trim().is_empty() {
                    system_parts.push(m.content.as_str());
                }
            }
            "tool" => {
                push_anthropic_user_blocks(
                    &mut api_messages,
                    vec![json!({
                        "type": "tool_result",
                        "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                        "content": m.content,
                    })],
                );
            }
            "assistant" if !m.tool_calls.is_empty() => {
                let mut blocks = Vec::new();
                if let Some(sig) = m.thinking_signature.as_deref().filter(|s| !s.is_empty()) {
                    blocks.push(json!({
                        "type": "thinking",
                        "thinking": m.reasoning_content.as_deref().unwrap_or(""),
                        "signature": sig,
                    }));
                }
                if !m.content.is_empty() {
                    blocks.push(json!({ "type": "text", "text": m.content }));
                }
                for tc in &m.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": tc.arguments,
                    }));
                }
                api_messages.push(json!({
                    "role": "assistant",
                    "content": blocks,
                }));
            }
            other => {
                let role = if other == "assistant" {
                    "assistant"
                } else {
                    "user"
                };
                if role == "user" {
                    if !m.images.is_empty() {
                        let mut blocks = Vec::with_capacity(m.images.len() + 1);
                        if !m.content.is_empty() {
                            blocks.push(json!({ "type": "text", "text": m.content }));
                        }
                        for img in &m.images {
                            blocks.push(json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": img.mime_type,
                                    "data": img.data_base64,
                                }
                            }));
                        }
                        push_anthropic_user_blocks(&mut api_messages, blocks);
                    } else if api_messages
                        .last()
                        .and_then(|msg| msg.get("role"))
                        .and_then(Value::as_str)
                        == Some("user")
                    {
                        if !m.content.is_empty() {
                            push_anthropic_user_blocks(
                                &mut api_messages,
                                vec![json!({ "type": "text", "text": m.content })],
                            );
                        }
                    } else {
                        api_messages.push(json!({
                            "role": "user",
                            "content": m.content,
                        }));
                    }
                } else if !m.images.is_empty() {
                    let mut blocks = Vec::with_capacity(m.images.len() + 1);
                    if !m.content.is_empty() {
                        blocks.push(json!({ "type": "text", "text": m.content }));
                    }
                    for img in &m.images {
                        blocks.push(json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": img.mime_type,
                                "data": img.data_base64,
                            }
                        }));
                    }
                    api_messages.push(json!({
                        "role": role,
                        "content": blocks,
                    }));
                } else {
                    api_messages.push(json!({
                        "role": role,
                        "content": m.content,
                    }));
                }
            }
        }
    }

    let mut body = json!({
        "model": provider.provider.model_name,
        "messages": api_messages,
        "max_tokens": provider.provider.max_tokens,
        "temperature": provider.provider.temperature,
        "stream": stream,
    });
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
        if !ov.stop.is_empty() {
            body["stop_sequences"] = json!(ov.stop);
        }
    }
    apply_anthropic_thinking(&mut body, provider);

    if !system_parts.is_empty() {
        // 仅对首段静态 system 块标记 ephemeral 缓存断点，避免后续动态吧规块击穿前缀缓存
        let sys_blocks: Vec<Value> = system_parts
            .into_iter()
            .enumerate()
            .map(|(idx, text)| {
                let mut block = json!({
                    "type": "text",
                    "text": text,
                });
                if idx == 0 {
                    block["cache_control"] = json!({ "type": "ephemeral" });
                }
                block
            })
            .collect();
        body["system"] = Value::Array(sys_blocks);
    }

    if !tools.is_empty() && provider.provider.supports_tools {
        let mut defs: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters,
                })
            })
            .collect();
        // 在最后一项工具定义上挂缓存断点，覆盖全部工具 Schema
        if let Some(last) = defs.last_mut() {
            last["cache_control"] = json!({ "type": "ephemeral" });
        }
        body["tools"] = Value::Array(defs);
    }

    (url, headers, body)
}

/// 解析 Anthropic Messages API 响应 JSON
pub fn parse_anthropic_response(body: &Value) -> Result<LlmResponse, EngineError> {
    let blocks = body
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| EngineError::Parse("Anthropic 响应中缺少 content 数组".to_string()))?;

    let mut text_parts = Vec::new();
    let mut thinking_parts = Vec::new();
    let mut thinking_signature: Option<String> = None;
    let mut tool_calls = Vec::new();

    for block in blocks {
        let btype = block.get("type").and_then(Value::as_str).unwrap_or_default();
        match btype {
            "text" => {
                if let Some(t) = block.get("text").and_then(Value::as_str) {
                    text_parts.push(t.to_string());
                }
            }
            "thinking" => {
                if let Some(t) = block.get("thinking").and_then(Value::as_str) {
                    thinking_parts.push(t.to_string());
                }
                if let Some(sig) = block.get("signature").and_then(Value::as_str)
                    && !sig.is_empty()
                {
                    thinking_signature = Some(sig.to_string());
                }
            }
            "tool_use" => {
                let id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                if !name.is_empty() {
                    tool_calls.push(LlmToolCall {
                        id,
                        name,
                        arguments: input,
                    });
                }
            }
            _ => {}
        }
    }

    let raw_text = text_parts.join("");
    let (content, tag_thinking) = split_thinking(&raw_text);
    let block_thinking = if thinking_parts.is_empty() {
        None
    } else {
        Some(thinking_parts.join("\n\n"))
    };
    let thinking = merge_thinking(block_thinking, tag_thinking);

    let usage = body
        .get("usage")
        .map(parse_anthropic_usage)
        .unwrap_or_default();

    let finish_reason = body
        .get("stop_reason")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Ok(LlmResponse {
        content,
        thinking,
        thinking_signature,
        tool_calls,
        usage,
        finish_reason,
    })
}

/// 解析 Anthropic SSE 事件负载（无状态快捷入口，支持独立解析 `message_start` 与 `message_delta`）
pub fn parse_anthropic_sse_data(data: &str) -> Result<Option<LlmStreamChunk>, EngineError> {
    let mut state = AnthropicSseUsageState::default();
    parse_anthropic_sse_data_with_state(data, &mut state)
}

/// 解析 Anthropic SSE 事件负载，并跨 `message_start` -> `message_delta` 保持输入与缓存 token 统计
pub fn parse_anthropic_sse_data_with_state(
    data: &str,
    usage_state: &mut AnthropicSseUsageState,
) -> Result<Option<LlmStreamChunk>, EngineError> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(trimmed)
        .map_err(|e| EngineError::Parse(format!("Anthropic SSE 解析失败：{e}")))?;

    let ev_type = v.get("type").and_then(Value::as_str).unwrap_or_default();
    match ev_type {
        "message_start" => {
            let usage = v
                .get("message")
                .and_then(|m| m.get("usage"))
                .map(parse_anthropic_usage);
            if let Some(ref u) = usage {
                usage_state.prompt_tokens = u.prompt_tokens;
                usage_state.cached_input_tokens = u.cached_input_tokens;
                usage_state.cache_creation_tokens = u.cache_creation_tokens;
                usage_state.completion_tokens = u.completion_tokens;
            }
            Ok(usage.map(|u| LlmStreamChunk {
                usage: Some(u),
                ..Default::default()
            }))
        }
        "content_block_start" => {
            let block = v.get("content_block").unwrap_or(&Value::Null);
            if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                let index = v
                    .get("index")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .unwrap_or_else(|| usage_state.next_tool_index());
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                let initial_input = block
                    .get("input")
                    .filter(|val| val.as_object().is_some_and(|o| !o.is_empty()))
                    .cloned();
                usage_state.pending_tool_calls.insert(
                    index,
                    AnthropicPartialToolCall {
                        id,
                        name,
                        input_json: String::new(),
                        initial_input,
                    },
                );
                usage_state.last_tool_index = Some(index);
            }
            Ok(None)
        }
        "content_block_delta" => {
            let delta = v.get("delta").unwrap_or(&Value::Null);
            let d_type = delta.get("type").and_then(Value::as_str).unwrap_or_default();
            if d_type == "text_delta" {
                let text = delta
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                Ok(Some(LlmStreamChunk {
                    delta_content: text,
                    ..Default::default()
                }))
            } else if d_type == "thinking_delta" {
                let thinking = delta
                    .get("thinking")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                Ok(Some(LlmStreamChunk {
                    delta_thinking: thinking,
                    ..Default::default()
                }))
            } else if d_type == "signature_delta" {
                let signature = delta
                    .get("signature")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                Ok(Some(LlmStreamChunk {
                    thinking_signature: signature,
                    ..Default::default()
                }))
            } else if d_type == "input_json_delta" {
                let target_index = v
                    .get("index")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .or(usage_state.last_tool_index);
                if let (Some(idx), Some(part)) = (
                    target_index,
                    delta.get("partial_json").and_then(Value::as_str),
                ) && let Some(entry) = usage_state.pending_tool_calls.get_mut(&idx)
                {
                    entry.input_json.push_str(part);
                }
                Ok(None)
            } else {
                Ok(None)
            }
        }
        "content_block_stop" => {
            let target_index = v
                .get("index")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .or(usage_state.last_tool_index);
            if let Some(idx) = target_index
                && let Some(call) = usage_state.take_tool_call_at(idx)?
            {
                Ok(Some(LlmStreamChunk {
                    tool_calls: vec![call],
                    ..Default::default()
                }))
            } else {
                Ok(None)
            }
        }
        "message_delta" => {
            let usage = v.get("usage").map(|u| {
                let delta_usage = parse_anthropic_usage(u);
                let prompt_tokens = if delta_usage.prompt_tokens > 0 {
                    usage_state.prompt_tokens = delta_usage.prompt_tokens;
                    delta_usage.prompt_tokens
                } else {
                    usage_state.prompt_tokens
                };
                let cached_input_tokens = if delta_usage.cached_input_tokens > 0 {
                    usage_state.cached_input_tokens = delta_usage.cached_input_tokens;
                    delta_usage.cached_input_tokens
                } else {
                    usage_state.cached_input_tokens
                };
                let cache_creation_tokens = if delta_usage.cache_creation_tokens > 0 {
                    usage_state.cache_creation_tokens = delta_usage.cache_creation_tokens;
                    delta_usage.cache_creation_tokens
                } else {
                    usage_state.cache_creation_tokens
                };
                let completion_tokens = if u.get("output_tokens").is_some() {
                    usage_state.completion_tokens = delta_usage.completion_tokens;
                    delta_usage.completion_tokens
                } else {
                    usage_state.completion_tokens
                };
                LlmUsage {
                    prompt_tokens,
                    completion_tokens,
                    total_tokens: prompt_tokens.saturating_add(completion_tokens),
                    cached_input_tokens,
                    cache_creation_tokens,
                }
            });
            Ok(Some(LlmStreamChunk {
                done: false,
                usage,
                ..Default::default()
            }))
        }
        "message_stop" => Ok(Some(LlmStreamChunk {
            tool_calls: usage_state.take_tool_calls()?,
            done: true,
            ..Default::default()
        })),
        _ => Ok(None),
    }
}
