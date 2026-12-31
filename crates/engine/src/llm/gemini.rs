//! Google Gemini GenerateContent 协议请求构造、响应解析与流式 SSE 解析

use serde_json::{Value, json};
use tieba_prime_domain::ModelProtocol;

use crate::EngineError;

use super::anthropic::push_gemini_user_parts;
use super::json_extract::{merge_thinking, split_thinking};
use super::sse_usage::parse_gemini_usage;
use super::ssrf::normalized_base_or_trim;
use super::thinking::apply_gemini_thinking;
use super::{
    LlmMessage, LlmResponse, LlmStreamChunk, LlmToolCall, LlmToolDef, ResolvedProvider,
};

/// 构造 Gemini generateContent / streamGenerateContent 请求
pub fn build_gemini_request(
    provider: &ResolvedProvider,
    messages: &[LlmMessage],
    tools: &[LlmToolDef],
    stream: bool,
) -> (String, Vec<(String, String)>, Value) {
    build_gemini_request_with_options(provider, messages, tools, stream, false)
}

/// 构造 Gemini generateContent / streamGenerateContent 请求（支持可选 JSON 输出模式）
pub fn build_gemini_request_with_options(
    provider: &ResolvedProvider,
    messages: &[LlmMessage],
    tools: &[LlmToolDef],
    stream: bool,
    json_mode: bool,
) -> (String, Vec<(String, String)>, Value) {
    let base = normalized_base_or_trim(ModelProtocol::Gemini, &provider.provider.base_url);
    let prefix = if base.ends_with("/v1beta") || base.ends_with("/v1") {
        base
    } else {
        format!("{base}/v1beta")
    };
    let action = if stream {
        "streamGenerateContent?alt=sse"
    } else {
        "generateContent"
    };
    let url = format!("{prefix}/models/{}:{action}", provider.provider.model_name);

    let mut headers = Vec::new();
    if let Some(key) = provider.secret_key.as_deref().filter(|k| !k.is_empty()) {
        headers.push(("x-goog-api-key".to_string(), key.to_string()));
    }
    headers.extend(provider.provider.extra_headers.clone());

    let mut system_parts = Vec::new();
    let mut contents = Vec::new();

    for m in messages {
        match m.role.as_str() {
            "system" => {
                if !m.content.trim().is_empty() {
                    system_parts.push(json!({ "text": m.content }));
                }
            }
            "tool" => {
                let parsed_resp: Value =
                    serde_json::from_str(&m.content).unwrap_or_else(|_| json!({ "result": m.content }));
                push_gemini_user_parts(
                    &mut contents,
                    vec![json!({
                        "functionResponse": {
                            "name": m.tool_name.clone().unwrap_or_else(|| "tool".to_string()),
                            "response": parsed_resp,
                        }
                    })],
                );
            }
            "assistant" => {
                let mut parts = Vec::new();
                if !m.content.is_empty() {
                    parts.push(json!({ "text": m.content }));
                }
                for (tc_idx, tc) in m.tool_calls.iter().enumerate() {
                    let mut part = json!({
                        "functionCall": {
                            "name": tc.name,
                            "args": tc.arguments,
                        }
                    });
                    if tc_idx == 0
                        && let Some(sig) = m.thinking_signature.as_deref().filter(|s| !s.is_empty())
                    {
                        part["thoughtSignature"] = Value::String(sig.to_string());
                    }
                    parts.push(part);
                }
                contents.push(json!({
                    "role": "model",
                    "parts": parts,
                }));
            }
            _ => {
                let mut parts = Vec::with_capacity(m.images.len() + 1);
                if !m.content.is_empty() || m.images.is_empty() {
                    parts.push(json!({ "text": m.content }));
                }
                for img in &m.images {
                    parts.push(json!({
                        "inlineData": {
                            "mimeType": img.mime_type,
                            "data": img.data_base64,
                        }
                    }));
                }
                push_gemini_user_parts(&mut contents, parts);
            }
        }
    }

    let mut generation_config = json!({
        "maxOutputTokens": provider.provider.max_tokens,
        "temperature": provider.provider.temperature,
    });
    if let Some(ov) = provider.sampling_overrides.as_ref() {
        if let Some(v) = ov.temperature {
            generation_config["temperature"] = json!(v);
        }
        if let Some(v) = ov.max_tokens {
            generation_config["maxOutputTokens"] = json!(v);
        }
        if let Some(v) = ov.top_p {
            generation_config["topP"] = json!(v);
        }
        if let Some(v) = ov.top_k {
            generation_config["topK"] = json!(v);
        }
        if let Some(v) = ov.presence_penalty {
            generation_config["presencePenalty"] = json!(v);
        }
        if let Some(v) = ov.frequency_penalty {
            generation_config["frequencyPenalty"] = json!(v);
        }
        if !ov.stop.is_empty() {
            generation_config["stopSequences"] = json!(ov.stop);
        }
    }
    if json_mode {
        generation_config["responseMimeType"] = Value::String("application/json".to_string());
    }
    apply_gemini_thinking(&mut generation_config, provider);

    let mut body = json!({
        "contents": contents,
        "generationConfig": generation_config,
        // 社区巡检需评估违规/辱骂/引流文本，放宽安全阈值避免被静默过滤返回空 candidates
        "safetySettings": [
            { "category": "HARM_CATEGORY_HARASSMENT", "threshold": "BLOCK_NONE" },
            { "category": "HARM_CATEGORY_HATE_SPEECH", "threshold": "BLOCK_NONE" },
            { "category": "HARM_CATEGORY_SEXUALLY_EXPLICIT", "threshold": "BLOCK_NONE" },
            { "category": "HARM_CATEGORY_DANGEROUS_CONTENT", "threshold": "BLOCK_NONE" }
        ]
    });

    if !system_parts.is_empty() {
        body["systemInstruction"] = json!({ "parts": system_parts });
    }

    if !tools.is_empty() && provider.provider.supports_tools {
        let decls: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters,
                })
            })
            .collect();
        body["tools"] = json!([{ "functionDeclarations": decls }]);
    }

    (url, headers, body)
}

/// Gemini 流式事件跨帧工具调用编号状态（保证并行或跨帧 `functionCall` ID 全局唯一）
#[derive(Debug, Clone, Default)]
pub struct GeminiSseState {
    next_tool_call_index: usize,
}

fn parse_gemini_response_with_counter(
    body: &Value,
    next_tool_call_index: &mut usize,
) -> Result<LlmResponse, EngineError> {
    let candidate = body
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| EngineError::Parse("Gemini 响应中缺少 candidates".to_string()))?;

    let parts = candidate
        .get("content")
        .and_then(|c| c.get("parts"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut text_parts = Vec::new();
    let mut thought_parts = Vec::new();
    let mut thinking_signature: Option<String> = None;
    let mut tool_calls = Vec::new();

    for part in parts.iter() {
        if let Some(sig) = part.get("thoughtSignature").and_then(Value::as_str)
            && !sig.is_empty()
        {
            thinking_signature = Some(sig.to_string());
        }
        if let Some(t) = part.get("text").and_then(Value::as_str) {
            if part.get("thought").and_then(Value::as_bool).unwrap_or(false) {
                thought_parts.push(t.to_string());
            } else {
                text_parts.push(t.to_string());
            }
        }
        if let Some(fc) = part.get("functionCall") {
            let name = fc
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
            if !name.is_empty() {
                let call_idx = *next_tool_call_index;
                *next_tool_call_index += 1;
                tool_calls.push(LlmToolCall {
                    id: format!("gemini_call_{call_idx}"),
                    name,
                    arguments: args,
                });
            }
        }
    }

    let raw_text = text_parts.join("");
    let (content, tag_thinking) = split_thinking(&raw_text);
    let block_thinking = if thought_parts.is_empty() {
        None
    } else {
        Some(thought_parts.join("\n\n"))
    };
    let thinking = merge_thinking(block_thinking, tag_thinking);

    let usage = body
        .get("usageMetadata")
        .map(parse_gemini_usage)
        .unwrap_or_default();

    let finish_reason = candidate
        .get("finishReason")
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

/// 解析 Gemini generateContent 响应 JSON
pub fn parse_gemini_response(body: &Value) -> Result<LlmResponse, EngineError> {
    let mut next_tool_call_index = 0usize;
    parse_gemini_response_with_counter(body, &mut next_tool_call_index)
}

/// 解析 Gemini SSE 流单条事件负载（无跨帧状态快捷入口）
pub fn parse_gemini_sse_data(data: &str) -> Result<Option<LlmStreamChunk>, EngineError> {
    let mut state = GeminiSseState::default();
    parse_gemini_sse_data_with_state(data, &mut state)
}

/// 解析 Gemini SSE 流单条事件负载：
/// - 容忍无 `candidates` 的元信息帧（如仅含 `usageMetadata` 或 `promptFeedback`）；
/// - 通过 `GeminiSseState` 跨帧递增生成唯一 `gemini_call_{n}` 工具调用 ID。
pub fn parse_gemini_sse_data_with_state(
    data: &str,
    state: &mut GeminiSseState,
) -> Result<Option<LlmStreamChunk>, EngineError> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(trimmed)
        .map_err(|e| EngineError::Parse(format!("Gemini SSE 解析失败：{e}")))?;
    let has_candidate = v
        .get("candidates")
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty());
    if !has_candidate {
        if let Some(reason) = v
            .get("promptFeedback")
            .and_then(|pf| pf.get("blockReason"))
            .and_then(Value::as_str)
        {
            tracing::warn!(block_reason = %reason, "Gemini SSE 收到不含 candidates 的 promptFeedback 帧");
        }
        let usage = v
            .get("usageMetadata")
            .map(parse_gemini_usage)
            .filter(|u| {
                u.total_tokens > 0
                    || u.prompt_tokens > 0
                    || u.completion_tokens > 0
                    || u.cached_input_tokens > 0
            });
        return if let Some(u) = usage {
            Ok(Some(LlmStreamChunk {
                usage: Some(u),
                ..Default::default()
            }))
        } else {
            Ok(None)
        };
    }
    let resp = parse_gemini_response_with_counter(&v, &mut state.next_tool_call_index)?;
    let done = resp.finish_reason.is_some();
    let usage = if resp.usage.total_tokens > 0
        || resp.usage.prompt_tokens > 0
        || resp.usage.completion_tokens > 0
        || resp.usage.cached_input_tokens > 0
    {
        Some(resp.usage)
    } else {
        None
    };
    Ok(Some(LlmStreamChunk {
        delta_content: if resp.content.is_empty() {
            None
        } else {
            Some(resp.content)
        },
        delta_thinking: resp.thinking,
        thinking_signature: resp.thinking_signature,
        tool_calls: resp.tool_calls,
        done,
        usage,
    }))
}

