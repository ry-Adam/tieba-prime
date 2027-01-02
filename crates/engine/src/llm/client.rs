//! UniversalLlmClient 核心构造、DNS 固定客户端构建、退避重试与 JSON 补全入口

use std::time::Duration;

use chrono::Utc;
use serde_json::Value;
use tieba_prime_domain::{DiscoveredModel, ModelProtocol};
use url::Url;

use crate::EngineError;

use super::anthropic::{build_anthropic_request, parse_anthropic_response};
use super::discovery::{
    MAX_RETRY_ATTEMPTS, is_retryable_reqwest_error, is_retryable_status, parse_retry_after,
    retry_delay,
};
use super::gemini::{build_gemini_request_with_options, parse_gemini_response};
use super::ollama::{
    MAX_LLM_RESPONSE_BYTES, build_ollama_request_with_options, parse_ollama_response,
    read_response_text_bounded,
};
use super::openai::{build_openai_request_with_options, parse_openai_response};
use super::ssrf::resolve_and_validate_provider_url;
use super::streaming::{sanitize_llm_reqwest_error, scrub_provider_secret};
use super::thinking::{is_incompatible_param_400, strip_incompatible_params};
use super::{LlmMessage, LlmResponse, LlmToolDef, ResolvedProvider};

pub struct UniversalLlmClient {
    http: Result<reqwest::Client, String>,
}

impl Default for UniversalLlmClient {
    fn default() -> Self {
        Self::new()
    }
}

impl UniversalLlmClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .use_rustls_tls()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("初始化模型 HTTP 客户端失败：{e}"));
        Self { http }
    }

    pub fn with_http_client(http: reqwest::Client) -> Self {
        Self { http: Ok(http) }
    }

    pub(super)fn build_request_parts(
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
        stream: bool,
        json_mode: bool,
    ) -> (String, Vec<(String, String)>, Value) {
        // D5-02: 所有出站模型请求统一在此脱敏，避免 Cookie/Token/API Key 泄漏给外部模型
        let sanitized_messages = super::redact_outbound_messages(messages);
        let messages = sanitized_messages.as_slice();
        let (url, mut headers, body) = match provider.provider.protocol {
            ModelProtocol::OpenAiCompat => {
                build_openai_request_with_options(provider, messages, tools, stream, json_mode)
            }
            ModelProtocol::Anthropic => build_anthropic_request(provider, messages, tools, stream),
            ModelProtocol::Gemini => {
                build_gemini_request_with_options(provider, messages, tools, stream, json_mode)
            }
            ModelProtocol::Ollama => {
                build_ollama_request_with_options(provider, messages, tools, stream, json_mode)
            }
        };
        if stream {
            // 禁止 reqwest 向上游流式接口协商 gzip/brotli 压缩，避免代理或网关按压缩块缓冲整段 SSE 导致“非流式”
            if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("accept")) {
                headers.push(("Accept".to_string(), "text/event-stream".to_string()));
            }
            if !headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("accept-encoding"))
            {
                headers.push(("Accept-Encoding".to_string(), "identity".to_string()));
            }
            if !headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("cache-control"))
            {
                headers.push(("Cache-Control".to_string(), "no-cache".to_string()));
            }
        }
        (url, headers, body)
    }

    pub(super)fn post_json_request_with_client(
        client: &reqwest::Client,
        url: &str,
        headers: &[(String, String)],
        body: &Value,
        timeout_secs: u64,
    ) -> reqwest::RequestBuilder {
        let mut req = client.post(url).json(body);
        if timeout_secs > 0 {
            req = req.timeout(Duration::from_secs(timeout_secs));
        }
        for (k, v) in headers {
            req = req.header(k, v);
        }
        req
    }

    pub(super)async fn client_for_url(
        &self,
        raw_url: &str,
    ) -> Result<(reqwest::Client, Url), EngineError> {
        let (parsed, pinned) = resolve_and_validate_provider_url(raw_url).await?;
        let Some((host, addrs)) = pinned else {
            let client = self
                .http
                .as_ref()
                .cloned()
                .map_err(|e| EngineError::Llm(e.clone()))?;
            return Ok((client, parsed));
        };
        let pinned_client = reqwest::Client::builder()
            .use_rustls_tls()
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(&host, &addrs)
            .build()
            .map_err(|e| EngineError::Llm(format!("初始化安全模型 HTTP 客户端失败：{e}")))?;
        Ok((pinned_client, parsed))
    }

    pub(super)async fn send_with_retry(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
        stream: bool,
        json_mode: bool,
        context: &str,
    ) -> Result<reqwest::Response, EngineError> {
        let (url, headers, body) =
            Self::build_request_parts(provider, messages, tools, stream, json_mode);
        let (client, parsed_url) = self.client_for_url(&url).await?;
        let mut last_err: Option<EngineError> = None;
        for attempt in 0..MAX_RETRY_ATTEMPTS {
            let send_res = Self::post_json_request_with_client(
                &client,
                parsed_url.as_str(),
                &headers,
                &body,
                provider.provider.timeout_secs,
            )
            .send()
            .await;
            match send_res {
                Ok(resp) => {
                    let status = resp.status();
                    if is_retryable_status(status) && attempt + 1 < MAX_RETRY_ATTEMPTS {
                        let retry_after = resp
                            .headers()
                            .get(reqwest::header::RETRY_AFTER)
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| parse_retry_after(s, Utc::now()));
                        let delay = retry_delay(attempt, retry_after);
                        drop(resp);
                        tracing::warn!(
                            provider_id = %provider.provider.id,
                            status = status.as_u16(),
                            attempt = attempt + 1,
                            delay_ms = delay.as_millis() as u64,
                            "模型服务返回瞬态错误，准备退避重试"
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Ok(resp);
                }
                Err(err) => {
                    let retryable = is_retryable_reqwest_error(&err);
                    let sanitized = sanitize_llm_reqwest_error(context, err);
                    if retryable && attempt + 1 < MAX_RETRY_ATTEMPTS {
                        let delay = retry_delay(attempt, None);
                        tracing::warn!(
                            provider_id = %provider.provider.id,
                            attempt = attempt + 1,
                            delay_ms = delay.as_millis() as u64,
                            error = %sanitized,
                            "模型请求网络抖动，准备退避重试"
                        );
                        last_err = Some(sanitized);
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(sanitized);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| EngineError::Llm(format!("{context}：重试次数已耗尽"))))
    }

    pub(super)async fn complete_inner(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
        json_mode: bool,
    ) -> Result<LlmResponse, EngineError> {
        let (url, headers, mut req_body) =
            Self::build_request_parts(provider, messages, tools, false, json_mode);
        let resp = self
            .send_with_retry(provider, messages, tools, false, json_mode, "模型请求失败")
            .await?;

        let status = resp.status();
        let text =
            read_response_text_bounded(resp, MAX_LLM_RESPONSE_BYTES, "读取模型响应失败").await?;

        let (final_status, final_text) = if status == reqwest::StatusCode::BAD_REQUEST
            && is_incompatible_param_400(&text)
            && strip_incompatible_params(provider.provider.protocol, &mut req_body, &text)
        {
            tracing::warn!(
                provider_id = %provider.provider.id,
                model = %provider.provider.model_name,
                "模型接口返回 400 不兼容参数，自动剥离扩展思考/兼容参数并重试一次"
            );
            let (retry_client, retry_url) = self.client_for_url(&url).await?;
            let retry_resp = Self::post_json_request_with_client(
                &retry_client,
                retry_url.as_str(),
                &headers,
                &req_body,
                provider.provider.timeout_secs,
            )
            .send()
            .await
            .map_err(|e| sanitize_llm_reqwest_error("模型参数降级重试失败", e))?;
            let retry_status = retry_resp.status();
            let retry_text = read_response_text_bounded(
                retry_resp,
                MAX_LLM_RESPONSE_BYTES,
                "读取模型重试响应失败",
            )
            .await?;
            (retry_status, retry_text)
        } else {
            (status, text)
        };

        if !final_status.is_success() {
            return Err(EngineError::Llm(format!(
                "模型服务返回错误状态 {final_status}：{}",
                scrub_provider_secret(&final_text, provider)
            )));
        }

        let body: Value = serde_json::from_str(&final_text)
            .map_err(|e| EngineError::Parse(format!("响应 JSON 无效：{e}")))?;

        match provider.provider.protocol {
            ModelProtocol::OpenAiCompat => parse_openai_response(&body),
            ModelProtocol::Anthropic => parse_anthropic_response(&body),
            ModelProtocol::Gemini => parse_gemini_response(&body),
            ModelProtocol::Ollama => parse_ollama_response(&body),
        }
    }

    /// 结构化 JSON 模式调用（按协议自动下发约束；若服务商返回 400 不支持则自动回退常规模式）
    pub async fn complete_json(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        if provider.provider.protocol == ModelProtocol::Anthropic {
            return self.complete_inner(provider, messages, tools, false).await;
        }
        match self.complete_inner(provider, messages, tools, true).await {
            Ok(resp) => Ok(resp),
            Err(err) => {
                let msg = err.to_string();
                if msg.contains("400") {
                    tracing::warn!(
                        provider_id = %provider.provider.id,
                        protocol = ?provider.provider.protocol,
                        "模型服务拒绝 JSON 输出约束参数，自动回退常规请求"
                    );
                    self.complete_inner(provider, messages, tools, false).await
                } else {
                    Err(err)
                }
            }
        }
    }

    /// 跨四协议自动模型发现（兼容简化调用）
    pub async fn list_models(
        &self,
        protocol: ModelProtocol,
        base_url: &str,
        token: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> Result<Vec<DiscoveredModel>, EngineError> {
        self.probe_models_and_url(protocol, base_url, token, extra_headers)
            .await
            .map(|r| r.models)
    }
}
