//! 统一四协议（OpenAI 兼容 / Anthropic / Gemini / Ollama）LLM 客户端、提示缓存监控、流式传输、健康降级与 Token 预算控制

mod anthropic;
mod budget;
mod client;
mod discovery;
mod gemini;
mod images;
mod json_extract;
mod ollama;
mod openai;
mod redact;
mod routing;
mod sse_usage;
mod ssrf;
mod streaming;
mod thinking;
mod transcribe;

use std::pin::Pin;
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tieba_prime_domain::{ModelProvider, RpSamplingParams};
pub use tieba_prime_domain::DiscoveredModel;

use crate::EngineError;

pub use anthropic::{build_anthropic_request, parse_anthropic_response, parse_anthropic_sse_data, parse_anthropic_sse_data_with_state};
pub use budget::{BudgetReservation, TokenBudgetTracker};
pub use client::{UniversalLlmClient};
pub use transcribe::{DEFAULT_OPENAI_STT_MODEL, MAX_TRANSCRIBE_AUDIO_BYTES, transcribe_audio};
pub use discovery::{curated_anthropic_models, parse_anthropic_models_response, parse_anthropic_models_response_with_base, parse_gemini_models_response, parse_gemini_models_response_with_base, parse_ollama_tags_response, parse_ollama_tags_response_with_base, parse_openai_models_response, parse_openai_models_response_with_base, parse_retry_after};
pub use gemini::{GeminiSseState, build_gemini_request, build_gemini_request_with_options, parse_gemini_response, parse_gemini_sse_data, parse_gemini_sse_data_with_state};
pub use images::{ASSISTANT_IMAGE_MAX_BYTES, ASSISTANT_IMAGE_MAX_EDGE, ASSISTANT_IMAGE_PASSTHROUGH_BYTES, ASSISTANT_MAX_IMAGES, fetch_tieba_images_as_parts, fetch_tieba_images_compressed, is_allowed_tieba_image_url, parse_data_url_image, prepare_image_part_from_bytes};
pub use json_extract::{parse_verdict_json, split_thinking};
pub use ollama::{build_ollama_request, build_ollama_request_with_options, parse_ollama_ndjson_line, parse_ollama_response};
pub use openai::{build_openai_request, build_openai_request_with_options, parse_openai_response, parse_openai_sse_data, parse_openai_sse_data_with_state};
pub use redact::{redact_outbound_messages, redact_outbound_secrets};
pub use routing::{MockLlmClient, ProviderHealthRegistry, RoutedLlmClient};
pub use sse_usage::{AnthropicSseUsageState, LlmResponse, LlmStreamChunk, OpenAiSseState};
pub use ssrf::{candidate_base_urls, normalize_provider_base_url, resolve_and_validate_provider_url};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

/// 携带运行时已解密密钥的模型服务配置（`Debug` 输出自动隐藏密钥）
#[derive(Clone)]
pub struct ResolvedProvider {
    pub provider: ModelProvider,
    pub secret_key: Option<String>,
    pub sampling_overrides: Option<RpSamplingParams>,
}

impl std::fmt::Debug for ResolvedProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedProvider")
            .field("provider", &self.provider)
            .field(
                "secret_key",
                &self.secret_key.as_deref().map(|_| "[REDACTED]"),
            )
            .field("sampling_overrides", &self.sampling_overrides)
            .finish()
    }
}

impl ResolvedProvider {
    pub fn new(provider: ModelProvider, secret_key: Option<String>) -> Self {
        Self {
            provider,
            secret_key,
            sampling_overrides: None,
        }
    }

    pub fn with_sampling_overrides(mut self, sampling: Option<RpSamplingParams>) -> Self {
        self.sampling_overrides = sampling;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmToolDef {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// 多模态图片输入片段（base64 编码）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmImagePart {
    pub mime_type: String,
    pub data_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmMessage {
    pub role: String, // "system" | "user" | "assistant" | "tool"
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_signature: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<LlmImagePart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<LlmToolCall>,
}

impl LlmMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: content.into(),
            reasoning_content: None,
            thinking_signature: None,
            images: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
            reasoning_content: None,
            thinking_signature: None,
            images: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
            reasoning_content: None,
            thinking_signature: None,
            images: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
        }
    }

    pub fn assistant_with_tools(content: impl Into<String>, tool_calls: Vec<LlmToolCall>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
            reasoning_content: None,
            thinking_signature: None,
            images: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            tool_calls,
        }
    }

    pub fn tool_result(
        call_id: impl Into<String>,
        tool_name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: "tool".to_string(),
            content: content.into(),
            reasoning_content: None,
            thinking_signature: None,
            images: Vec::new(),
            tool_call_id: Some(call_id.into()),
            tool_name: Some(tool_name.into()),
            tool_calls: Vec::new(),
        }
    }

    pub fn with_images(mut self, images: Vec<LlmImagePart>) -> Self {
        self.images = images;
        self
    }

    pub fn with_reasoning(mut self, reasoning: Option<String>) -> Self {
        self.reasoning_content = reasoning.filter(|s| !s.trim().is_empty());
        self
    }

    pub fn with_thinking_signature(mut self, signature: Option<String>) -> Self {
        self.thinking_signature = signature.filter(|s| !s.is_empty());
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    #[serde(default)]
    pub cached_input_tokens: u64,
    #[serde(default)]
    pub cache_creation_tokens: u64,
}

/// 累计提示词缓存命中统计快照
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CacheMetricsSnapshot {
    pub prompt_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_creation_tokens: u64,
    pub completion_tokens: u64,
    pub prompt_cache_hit_rate: f64,
}

fn parse_tool_call_arguments(name: &str, raw_json: &str) -> Result<Value, EngineError> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return Ok(json!({}));
    }
    let parsed: Value = serde_json::from_str(trimmed).map_err(|e| {
        EngineError::Parse(format!(
            "工具调用「{name}」参数 JSON 解析失败（可能因输出截断）：{e}"
        ))
    })?;
    if !parsed.is_object() {
        return Err(EngineError::Parse(format!(
            "工具调用「{name}」参数必须为 JSON 对象"
        )));
    }
    Ok(parsed)
}

#[async_trait]
pub trait LlmClient: Send + Sync {
    async fn complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError>;

    async fn stream_complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>;
}

#[cfg(test)]
mod tests_protocols;
#[cfg(test)]
mod tests_routing;
#[cfg(test)]
mod tests_streaming;
