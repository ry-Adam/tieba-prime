//! 流式 SSE 用量统计与多工具调用分片拼接状态

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::EngineError;

use super::{LlmToolCall, LlmUsage, parse_tool_call_arguments};

#[derive(Debug, Clone, Default)]
pub(super) struct AnthropicPartialToolCall {
    pub(super) id: Option<String>,
    pub(super) name: String,
    pub(super) input_json: String,
    pub(super) initial_input: Option<Value>,
}

/// Anthropic 流式事件跨帧用量与多 `tool_use` 并发拼接状态（按 content_block `index` 隔离）
#[derive(Debug, Clone, Default)]
pub struct AnthropicSseUsageState {
    pub(super) prompt_tokens: u64,
    pub(super) cached_input_tokens: u64,
    pub(super) cache_creation_tokens: u64,
    pub(super) completion_tokens: u64,
    pub(super) pending_tool_calls: BTreeMap<usize, AnthropicPartialToolCall>,
    pub(super) last_tool_index: Option<usize>,
    pub(super) next_fallback_index: usize,
}

impl AnthropicSseUsageState {
    pub(super) fn next_tool_index(&mut self) -> usize {
        while self
            .pending_tool_calls
            .contains_key(&self.next_fallback_index)
        {
            self.next_fallback_index = self.next_fallback_index.saturating_add(1);
        }
        let idx = self.next_fallback_index;
        self.next_fallback_index = self.next_fallback_index.saturating_add(1);
        idx
    }

    pub(super) fn finalize_partial(partial: AnthropicPartialToolCall) -> Result<LlmToolCall, EngineError> {
        let name = partial.name.trim().to_string();
        let id = partial
            .id
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "toolu_stream".to_string());
        let arguments = if !partial.input_json.trim().is_empty() {
            parse_tool_call_arguments(&name, &partial.input_json)?
        } else {
            match partial.initial_input {
                Some(val) if val.is_object() => val,
                Some(_) => {
                    return Err(EngineError::Parse(format!(
                        "工具调用「{name}」参数必须为 JSON 对象"
                    )));
                }
                None => json!({}),
            }
        };
        Ok(LlmToolCall {
            id,
            name,
            arguments,
        })
    }

    pub fn take_tool_call_at(&mut self, index: usize) -> Result<Option<LlmToolCall>, EngineError> {
        let Some(partial) = self.pending_tool_calls.remove(&index) else {
            return Ok(None);
        };
        if self.last_tool_index == Some(index) {
            self.last_tool_index = self.pending_tool_calls.keys().next_back().copied();
        }
        if partial.name.trim().is_empty() {
            return Ok(None);
        }
        Self::finalize_partial(partial).map(Some)
    }

    pub fn take_tool_call(&mut self) -> Result<Option<LlmToolCall>, EngineError> {
        while let Some((index, partial)) = self.pending_tool_calls.pop_first() {
            if self.last_tool_index == Some(index) {
                self.last_tool_index = self.pending_tool_calls.keys().next_back().copied();
            }
            if partial.name.trim().is_empty() {
                continue;
            }
            return Self::finalize_partial(partial).map(Some);
        }
        Ok(None)
    }

    pub fn take_tool_calls(&mut self) -> Result<Vec<LlmToolCall>, EngineError> {
        let pending = std::mem::take(&mut self.pending_tool_calls);
        self.last_tool_index = None;
        let mut out = Vec::with_capacity(pending.len());
        for (_, partial) in pending {
            if partial.name.trim().is_empty() {
                continue;
            }
            out.push(Self::finalize_partial(partial)?);
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct OpenAiPartialToolCall {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) arguments: String,
}

/// OpenAI 兼容 SSE 流式事件中的 `delta.tool_calls` 增量拼接状态
#[derive(Debug, Clone, Default)]
pub struct OpenAiSseState {
    pub(super) pending_tool_calls: BTreeMap<usize, OpenAiPartialToolCall>,
}

impl OpenAiSseState {
    pub fn take_tool_calls(&mut self) -> Result<Vec<LlmToolCall>, EngineError> {
        let pending = std::mem::take(&mut self.pending_tool_calls);
        let mut out = Vec::with_capacity(pending.len());
        for (idx, tc) in pending {
            let name = tc.name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let id = if tc.id.trim().is_empty() {
                format!("call_{idx}")
            } else {
                tc.id
            };
            let arguments = parse_tool_call_arguments(&name, &tc.arguments)?;
            out.push(LlmToolCall {
                id,
                name,
                arguments,
            });
        }
        Ok(out)
    }
}

pub(super) fn parse_openai_usage(u: &Value) -> LlmUsage {
    let prompt_tokens = u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
    let completion_tokens = u
        .get("completion_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached_input_tokens = u
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
        .or_else(|| u.get("prompt_cache_hit_tokens").and_then(Value::as_u64))
        .unwrap_or(0);
    let total_tokens = u
        .get("total_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(prompt_tokens.saturating_add(completion_tokens));
    LlmUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens,
        cached_input_tokens,
        cache_creation_tokens: 0,
    }
}

pub(super) fn parse_anthropic_usage(u: &Value) -> LlmUsage {
    let uncached_input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cached_input_tokens = u
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_creation_tokens = u
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let prompt_tokens = uncached_input
        .saturating_add(cached_input_tokens)
        .saturating_add(cache_creation_tokens);
    let completion_tokens = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    LlmUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens: prompt_tokens.saturating_add(completion_tokens),
        cached_input_tokens,
        cache_creation_tokens,
    }
}

pub(super) fn parse_gemini_usage(u: &Value) -> LlmUsage {
    let prompt_tokens = u
        .get("promptTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let completion_tokens = u
        .get("candidatesTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached_input_tokens = u
        .get("cachedContentTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total_tokens = u
        .get("totalTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(prompt_tokens.saturating_add(completion_tokens));
    LlmUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens,
        cached_input_tokens,
        cache_creation_tokens: 0,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LlmResponse {
    pub content: String,
    pub thinking: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_signature: Option<String>,
    pub tool_calls: Vec<LlmToolCall>,
    pub usage: LlmUsage,
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LlmStreamChunk {
    pub delta_content: Option<String>,
    pub delta_thinking: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_signature: Option<String>,
    pub tool_calls: Vec<LlmToolCall>,
    pub done: bool,
    pub usage: Option<LlmUsage>,
}
