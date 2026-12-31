//! Reqwest 错误脱敏、密钥擦除与 UniversalLlmClient 流式/非流式 `LlmClient` 实现

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use eventsource_stream::Eventsource;
use futures_util::{Stream, StreamExt};
use tieba_prime_domain::ModelProtocol;

use crate::EngineError;

use super::anthropic::parse_anthropic_sse_data_with_state;
use super::client::UniversalLlmClient;
use super::gemini::{GeminiSseState, parse_gemini_sse_data_with_state};
use super::ollama::{MAX_LLM_ERROR_BODY_BYTES, parse_ollama_ndjson_line, read_response_text_bounded};
use super::openai::parse_openai_sse_data_with_state;
use super::sse_usage::{AnthropicSseUsageState, OpenAiSseState};
use super::thinking::{is_incompatible_param_400, strip_incompatible_params};
use super::{
    LlmClient, LlmMessage, LlmResponse, LlmStreamChunk, LlmToolDef, ResolvedProvider,
    lock_unpoisoned,
};

pub(super) fn sanitize_llm_reqwest_error(context: &str, err: reqwest::Error) -> EngineError {
    let safe_err = err.without_url();
    let kind = if safe_err.is_timeout() {
        "请求超时"
    } else if safe_err.is_connect() {
        "无法连接目标服务"
    } else {
        "网络请求失败"
    };
    EngineError::Llm(format!("{context}：{kind}（{safe_err}）"))
}

pub(super) fn scrub_provider_secret(text: &str, provider: &ResolvedProvider) -> String {
    let mut cleaned = text.to_string();
    if let Some(key) = provider.secret_key.as_deref().filter(|k| !k.is_empty()) {
        cleaned = cleaned.replace(key, "[REDACTED]");
    }
    for (_, val) in &provider.provider.extra_headers {
        if val.len() >= 8 {
            cleaned = cleaned.replace(val, "[REDACTED]");
        }
    }
    truncate_chars(&cleaned, 400)
}

#[async_trait]
impl LlmClient for UniversalLlmClient {
    async fn complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        self.complete_inner(provider, messages, tools, false).await
    }

    async fn stream_complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>
    {
        let resp = self
            .send_with_retry(provider, messages, tools, true, false, "模型流式请求失败")
            .await?;

        let status = resp.status();
        let resp = if !status.is_success() {
            let text = read_response_text_bounded(
                resp,
                MAX_LLM_ERROR_BODY_BYTES,
                "读取模型错误响应失败",
            )
            .await
            .unwrap_or_default();
            // 兼容旧版代理/非推理模型拒绝 stream_options 或扩展思考参数：自动降级重试一次
            if status == reqwest::StatusCode::BAD_REQUEST
                && (text.to_ascii_lowercase().contains("stream_options")
                    || is_incompatible_param_400(&text))
            {
                let (url, headers, mut body) =
                    Self::build_request_parts(provider, messages, tools, true, false);
                let mut changed = false;
                if let Some(obj) = body.as_object_mut()
                    && text.to_ascii_lowercase().contains("stream_options")
                    && obj.remove("stream_options").is_some()
                {
                    changed = true;
                }
                if strip_incompatible_params(provider.provider.protocol, &mut body, &text) {
                    changed = true;
                }
                if !changed {
                    return Err(EngineError::Llm(format!(
                        "模型流式请求失败 {status}：{}",
                        scrub_provider_secret(&text, provider)
                    )));
                }
                tracing::warn!(
                    provider_id = %provider.provider.id,
                    "模型服务拒绝流式扩展参数，自动剥离后重试一次"
                );
                let (retry_client, retry_url) = self.client_for_url(&url).await?;
                let retry_resp = Self::post_json_request_with_client(
                    &retry_client,
                    retry_url.as_str(),
                    &headers,
                    &body,
                    provider.provider.timeout_secs,
                )
                .send()
                .await
                .map_err(|e| sanitize_llm_reqwest_error("模型流式请求失败", e))?;
                if !retry_resp.status().is_success() {
                    let retry_status = retry_resp.status();
                    let retry_text = read_response_text_bounded(
                        retry_resp,
                        MAX_LLM_ERROR_BODY_BYTES,
                        "读取模型错误响应失败",
                    )
                    .await
                    .unwrap_or_default();
                    return Err(EngineError::Llm(format!(
                        "模型流式请求失败 {retry_status}：{}",
                        scrub_provider_secret(&retry_text, provider)
                    )));
                }
                retry_resp
            } else {
                return Err(EngineError::Llm(format!(
                    "模型流式请求失败 {status}：{}",
                    scrub_provider_secret(&text, provider)
                )));
            }
        } else {
            resp
        };

        let protocol = provider.provider.protocol;
        if protocol == ModelProtocol::Ollama {
            let byte_stream = resp.bytes_stream();
            let stream = futures_util::stream::unfold(
                (
                    byte_stream,
                    Vec::<u8>::new(),
                    VecDeque::<LlmStreamChunk>::new(),
                ),
                |(mut bytes, mut buffer, mut pending)| async move {
                    loop {
                        if let Some(chunk) = pending.pop_front() {
                            return Some((Ok(chunk), (bytes, buffer, pending)));
                        }
                        match bytes.next().await {
                            Some(Ok(data)) => {
                                buffer.extend_from_slice(&data);
                                match drain_ollama_ndjson_lines(&mut buffer, false) {
                                    Ok(chunks) => pending.extend(chunks),
                                    Err(err) => {
                                        return Some((Err(err), (bytes, buffer, pending)));
                                    }
                                }
                            }
                            Some(Err(err)) => {
                                return Some((Err(EngineError::Http(err)), (bytes, buffer, pending)));
                            }
                            None => match drain_ollama_ndjson_lines(&mut buffer, true) {
                                Ok(chunks) => {
                                    pending.extend(chunks);
                                    if let Some(c) = pending.pop_front() {
                                        return Some((Ok(c), (bytes, buffer, pending)));
                                    }
                                    return None;
                                }
                                Err(err) => {
                                    return Some((Err(err), (bytes, buffer, pending)));
                                }
                            },
                        }
                    }
                },
            );
            return Ok(Box::pin(stream));
        }

        let openai_state = Arc::new(Mutex::new(OpenAiSseState::default()));
        let anthropic_usage = Arc::new(Mutex::new(AnthropicSseUsageState::default()));
        let gemini_state = Arc::new(Mutex::new(GeminiSseState::default()));
        let sse_stream = futures_util::stream::unfold(
            (
                Box::pin(resp.bytes_stream().eventsource()),
                openai_state,
                anthropic_usage,
                gemini_state,
                false,
            ),
            move |(mut events, openai_state, anthropic_usage, gemini_state, finished)| async move {
                if finished {
                    return None;
                }
                loop {
                    match events.next().await {
                        Some(Ok(event)) => {
                            let parsed = match protocol {
                                ModelProtocol::OpenAiCompat => {
                                    let mut state = lock_unpoisoned(&openai_state);
                                    parse_openai_sse_data_with_state(&event.data, &mut state)
                                }
                                ModelProtocol::Anthropic => {
                                    let mut usage_state = lock_unpoisoned(&anthropic_usage);
                                    parse_anthropic_sse_data_with_state(
                                        &event.data,
                                        &mut usage_state,
                                    )
                                }
                                ModelProtocol::Gemini => {
                                    let mut state = lock_unpoisoned(&gemini_state);
                                    parse_gemini_sse_data_with_state(&event.data, &mut state)
                                }
                                ModelProtocol::Ollama => unreachable!(),
                            };
                            match parsed {
                                Ok(Some(chunk)) => {
                                    return Some((
                                        Ok(chunk),
                                        (
                                            events,
                                            openai_state,
                                            anthropic_usage,
                                            gemini_state,
                                            false,
                                        ),
                                    ));
                                }
                                Ok(None) => continue,
                                Err(err) => {
                                    return Some((
                                        Err(err),
                                        (
                                            events,
                                            openai_state,
                                            anthropic_usage,
                                            gemini_state,
                                            false,
                                        ),
                                    ));
                                }
                            }
                        }
                        Some(Err(err)) => {
                            return Some((
                                Err(EngineError::Llm(format!("SSE 流读取失败：{err}"))),
                                (
                                    events,
                                    openai_state,
                                    anthropic_usage,
                                    gemini_state,
                                    false,
                                ),
                            ));
                        }
                        None => {
                            let trailing_tools_res = match protocol {
                                ModelProtocol::OpenAiCompat => {
                                    lock_unpoisoned(&openai_state).take_tool_calls()
                                }
                                ModelProtocol::Anthropic => {
                                    lock_unpoisoned(&anthropic_usage).take_tool_calls()
                                }
                                _ => Ok(Vec::new()),
                            };
                            match trailing_tools_res {
                                Ok(trailing_tools) if !trailing_tools.is_empty() => {
                                    return Some((
                                        Ok(LlmStreamChunk {
                                            tool_calls: trailing_tools,
                                            done: true,
                                            ..Default::default()
                                        }),
                                        (
                                            events,
                                            openai_state,
                                            anthropic_usage,
                                            gemini_state,
                                            true,
                                        ),
                                    ));
                                }
                                Ok(_) => return None,
                                Err(err) => {
                                    return Some((
                                        Err(err),
                                        (
                                            events,
                                            openai_state,
                                            anthropic_usage,
                                            gemini_state,
                                            true,
                                        ),
                                    ));
                                }
                            }
                        }
                    }
                }
            },
        );

        Ok(Box::pin(sse_stream))
    }
}

pub(super) fn drain_ollama_ndjson_lines(
    buffer: &mut Vec<u8>,
    flush: bool,
) -> Result<Vec<LlmStreamChunk>, EngineError> {
    let mut chunks = Vec::new();
    while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
        let line_bytes: Vec<u8> = buffer.drain(..=pos).collect();
        let line = std::str::from_utf8(&line_bytes)
            .map_err(|e| EngineError::Parse(format!("Ollama NDJSON UTF-8 解码失败：{e}")))?;
        if let Some(chunk) = parse_ollama_ndjson_line(line)? {
            chunks.push(chunk);
        }
    }
    if flush && !buffer.is_empty() {
        let tail_bytes = std::mem::take(buffer);
        let tail = std::str::from_utf8(&tail_bytes)
            .map_err(|e| EngineError::Parse(format!("Ollama NDJSON UTF-8 解码失败：{e}")))?;
        if !tail.trim().is_empty()
            && let Some(chunk) = parse_ollama_ndjson_line(tail)?
        {
            chunks.push(chunk);
        }
    }
    Ok(chunks)
}

pub(super) fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max_chars).collect();
        s.push_str("...");
        s
    }
}
