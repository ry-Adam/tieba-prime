//! 模型列表自动探测、连接测速、Retry-After 解析与 4 协议模型列表解析

use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::Value;
use tieba_prime_domain::{
    DiscoveredModel, ModelListResponse, ModelProtocol, ModelTestResult, ThinkingEffort,
};

use crate::EngineError;

use super::anthropic::parse_anthropic_response;
use super::client::UniversalLlmClient;
use super::gemini::parse_gemini_response;
use super::ollama::{MAX_LLM_RESPONSE_BYTES, parse_ollama_response, read_response_text_bounded};
use super::openai::parse_openai_response;
use super::ssrf::{candidate_base_urls, infer_discovered_model, trim_base};
use super::streaming::{sanitize_llm_reqwest_error, scrub_provider_secret, truncate_chars};
use super::thinking::{is_incompatible_param_400, strip_incompatible_params};
use super::{LlmMessage, ResolvedProvider};

impl UniversalLlmClient {
    /// 跨四协议自动模型发现 + 向上/向下候选地址自动校正 + 智能早停排障
    pub async fn probe_models_and_url(
        &self,
        protocol: ModelProtocol,
        base_url: &str,
        token: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> Result<ModelListResponse, EngineError> {
        let start = Instant::now();
        let raw_trimmed = trim_base(base_url).to_string();
        let candidates = candidate_base_urls(protocol, base_url)?;
        let token_opt = token.map(str::trim).filter(|s| !s.is_empty());
        let timeout = Duration::from_secs(15);

        let apply_extra = |mut req: reqwest::RequestBuilder| -> reqwest::RequestBuilder {
            req = req.timeout(timeout);
            for (k, v) in extra_headers {
                req = req.header(k, v);
            }
            req
        };

        let scrub_text = |text: &str| -> String {
            let mut cleaned = text.to_string();
            if let Some(t) = token_opt {
                cleaned = cleaned.replace(t, "[REDACTED]");
            }
            for (_, v) in extra_headers {
                let val = v.trim();
                if val.len() >= 8 {
                    cleaned = cleaned.replace(val, "[REDACTED]");
                }
            }
            truncate_chars(&cleaned, 240)
        };

        let looks_like_html = |content_type: &str, body_text: &str| -> bool {
            let ct = content_type.to_ascii_lowercase();
            let bt = body_text.trim_start().to_ascii_lowercase();
            ct.contains("text/html") || bt.starts_with("<!doctype html") || bt.starts_with("<html")
        };

        let mut tried_urls: Vec<String> = Vec::new();
        let mut last_error: Option<String> = None;

        for candidate in &candidates {
            let probe_url = match protocol {
                ModelProtocol::OpenAiCompat => {
                    if candidate.ends_with("/models") {
                        candidate.clone()
                    } else {
                        format!("{candidate}/models")
                    }
                }
                ModelProtocol::Ollama => {
                    if candidate.ends_with("/v1") {
                        format!("{candidate}/models")
                    } else {
                        format!("{candidate}/api/tags")
                    }
                }
                ModelProtocol::Gemini => {
                    if candidate.ends_with("/v1beta") || candidate.ends_with("/v1") {
                        format!("{candidate}/models")
                    } else {
                        format!("{candidate}/v1beta/models")
                    }
                }
                ModelProtocol::Anthropic => {
                    if candidate.ends_with("/v1") {
                        format!("{candidate}/models")
                    } else {
                        format!("{candidate}/v1/models")
                    }
                }
            };

            tried_urls.push(probe_url.clone());

            let (client, parsed_probe_url) = match self.client_for_url(&probe_url).await {
                Ok(pair) => pair,
                Err(e) => {
                    last_error = Some(e.to_string());
                    continue;
                }
            };

            let mut req = match protocol {
                ModelProtocol::OpenAiCompat | ModelProtocol::Ollama => {
                    let mut r = client.get(parsed_probe_url);
                    if let Some(t) = token_opt {
                        r = r.bearer_auth(t);
                    }
                    r
                }
                ModelProtocol::Gemini => {
                    let mut r = client.get(parsed_probe_url);
                    if let Some(t) = token_opt {
                        r = r.header("x-goog-api-key", t);
                    }
                    r
                }
                ModelProtocol::Anthropic => {
                    let mut r = client
                        .get(parsed_probe_url)
                        .header("anthropic-version", "2023-06-01");
                    if let Some(t) = token_opt {
                        r = r.header("x-api-key", t);
                    }
                    r
                }
            };
            req = apply_extra(req);

            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last_error = Some(sanitize_llm_reqwest_error("连接模型服务失败", e).to_string());
                    continue;
                }
            };

            let status = resp.status();
            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();

            // 401 / 403 / 429 立即早停，给出人话排障提示
            if matches!(status.as_u16(), 401 | 403) {
                return Err(EngineError::Llm(format!(
                    "接口地址已连通（{candidate}），但 API 密钥无效或没有权限（HTTP {}）",
                    status.as_u16()
                )));
            }
            if status.as_u16() == 429 {
                return Err(EngineError::Llm(format!(
                    "接口已连通（{candidate}），但当前触发了限流或额度不足（HTTP 429）"
                )));
            }

            let text =
                match read_response_text_bounded(resp, MAX_LLM_RESPONSE_BYTES, "读取模型列表失败")
                    .await
                {
                    Ok(t) => t,
                    Err(e) => {
                        last_error = Some(e.to_string());
                        continue;
                    }
                };

            // 404 / 405 / HTML 页面继续尝试下一候选
            if matches!(status.as_u16(), 404 | 405) || looks_like_html(&content_type, &text) {
                last_error = Some(format!(
                    "候选地址 {probe_url} 未返回模型列表 JSON（HTTP {}）",
                    status.as_u16()
                ));
                continue;
            }

            if !status.is_success() {
                last_error = Some(format!(
                    "模型服务返回 HTTP {}：{}",
                    status.as_u16(),
                    scrub_text(&text)
                ));
                continue;
            }

            let Ok(body) = serde_json::from_str::<Value>(&text) else {
                last_error = Some(format!("候选地址 {probe_url} 返回的不是有效 JSON"));
                continue;
            };

            let parsed = match protocol {
                ModelProtocol::OpenAiCompat => {
                    parse_openai_models_response_with_base(&body, candidate)
                }
                ModelProtocol::Ollama => {
                    if candidate.ends_with("/v1") {
                        parse_openai_models_response_with_base(&body, candidate)
                            .or_else(|_| parse_ollama_tags_response_with_base(&body, candidate))
                    } else {
                        parse_ollama_tags_response_with_base(&body, candidate)
                    }
                }
                ModelProtocol::Gemini => parse_gemini_models_response_with_base(&body, candidate),
                ModelProtocol::Anthropic => {
                    parse_anthropic_models_response_with_base(&body, candidate)
                }
            };

            match parsed {
                Ok(models) => {
                    let url_corrected = candidate.trim_end_matches('/') != raw_trimmed;
                    let hint = url_corrected
                        .then(|| format!("已自动将接口地址校正为 {candidate}"));
                    return Ok(ModelListResponse {
                        models,
                        resolved_base_url: candidate.clone(),
                        url_corrected,
                        latency_ms: start.elapsed().as_millis() as u64,
                        tried_urls,
                        hint,
                    });
                }
                Err(e) => {
                    last_error = Some(e.to_string());
                    continue;
                }
            }
        }

        // Anthropic 若全部候选均为 404/405/非模型接口，回退内置常用模型清单（不掩盖 401/403/429）
        if protocol == ModelProtocol::Anthropic {
            let resolved = candidates
                .first()
                .cloned()
                .unwrap_or_else(|| raw_trimmed.clone());
            let url_corrected = resolved.trim_end_matches('/') != raw_trimmed;
            return Ok(ModelListResponse {
                models: curated_anthropic_models(),
                resolved_base_url: resolved.clone(),
                url_corrected,
                latency_ms: start.elapsed().as_millis() as u64,
                tried_urls,
                hint: Some(format!(
                    "未探测到远端 /v1/models 列表（{resolved}），已加载内置常用 Claude 模型清单"
                )),
            });
        }

        Err(EngineError::Llm(last_error.unwrap_or_else(|| {
            format!(
                "未能从以下候选地址拉取模型列表：{}",
                tried_urls.join("，")
            )
        })))
    }

    /// 端到端测试模型连通性（含地址候选链自动校正、401/403/429 早停、延迟与回复预览）
    pub async fn test_provider_connection(&self, provider: &ResolvedProvider) -> ModelTestResult {
        let start = Instant::now();
        let raw_trimmed = trim_base(&provider.provider.base_url).to_string();
        let candidates = match candidate_base_urls(
            provider.provider.protocol,
            &provider.provider.base_url,
        ) {
            Ok(c) => c,
            Err(e) => {
                return ModelTestResult {
                    ok: false,
                    latency_ms: start.elapsed().as_millis() as u64,
                    resolved_base_url: raw_trimmed,
                    url_corrected: false,
                    model: Some(provider.provider.model_name.clone()),
                    reply: None,
                    reply_preview: None,
                    error: Some(e.to_string()),
                    tried_urls: Vec::new(),
                };
            }
        };

        let messages = vec![LlmMessage::user("请回复 OK 以确认连通性。")];
        let mut tried_urls: Vec<String> = Vec::new();
        let mut last_error: Option<String> = None;

        for candidate in &candidates {
            let mut probe_provider = provider.clone();
            probe_provider.provider.base_url = candidate.clone();
            if probe_provider.provider.max_tokens > 128
                && probe_provider.provider.thinking_effort == ThinkingEffort::Auto
            {
                probe_provider.provider.max_tokens = 128;
            }
            let (url, headers, mut req_body) =
                Self::build_request_parts(&probe_provider, &messages, &[], false, false);
            tried_urls.push(url.clone());

            let (client, parsed_url) = match self.client_for_url(&url).await {
                Ok(pair) => pair,
                Err(e) => {
                    last_error = Some(e.to_string());
                    continue;
                }
            };

            let resp = match Self::post_json_request_with_client(
                &client,
                parsed_url.as_str(),
                &headers,
                &req_body,
                probe_provider.provider.timeout_secs.clamp(5, 30),
            )
            .send()
            .await
            {
                Ok(r) => r,
                Err(e) => {
                    last_error = Some(sanitize_llm_reqwest_error("连接模型服务失败", e).to_string());
                    continue;
                }
            };

            let status = resp.status();
            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();

            if matches!(status.as_u16(), 401 | 403) {
                return ModelTestResult {
                    ok: false,
                    latency_ms: start.elapsed().as_millis() as u64,
                    resolved_base_url: candidate.clone(),
                    url_corrected: false,
                    model: Some(provider.provider.model_name.clone()),
                    reply: None,
                    reply_preview: None,
                    error: Some(format!(
                        "接口地址已连通（{candidate}），但 API 密钥无效或没有权限（HTTP {}）",
                        status.as_u16()
                    )),
                    tried_urls,
                };
            }
            if status.as_u16() == 429 {
                return ModelTestResult {
                    ok: false,
                    latency_ms: start.elapsed().as_millis() as u64,
                    resolved_base_url: candidate.clone(),
                    url_corrected: false,
                    model: Some(provider.provider.model_name.clone()),
                    reply: None,
                    reply_preview: None,
                    error: Some(format!(
                        "接口已连通（{candidate}），但当前触发了限流或额度不足（HTTP 429）"
                    )),
                    tried_urls,
                };
            }

            let text =
                match read_response_text_bounded(resp, MAX_LLM_RESPONSE_BYTES, "读取模型响应失败")
                    .await
                {
                    Ok(t) => t,
                    Err(e) => {
                        last_error = Some(e.to_string());
                        continue;
                    }
                };

            let (final_status, final_text) = if status == reqwest::StatusCode::BAD_REQUEST
                && is_incompatible_param_400(&text)
                && strip_incompatible_params(probe_provider.provider.protocol, &mut req_body, &text)
            {
                match Self::post_json_request_with_client(
                    &client,
                    parsed_url.as_str(),
                    &headers,
                    &req_body,
                    probe_provider.provider.timeout_secs.clamp(5, 30),
                )
                .send()
                .await
                {
                    Ok(r2) => {
                        let s2 = r2.status();
                        let t2 = read_response_text_bounded(
                            r2,
                            MAX_LLM_RESPONSE_BYTES,
                            "读取模型重试响应失败",
                        )
                        .await
                        .unwrap_or_default();
                        (s2, t2)
                    }
                    Err(e) => {
                        last_error = Some(sanitize_llm_reqwest_error("参数降级重试失败", e).to_string());
                        continue;
                    }
                }
            } else {
                (status, text)
            };

            let ct_lower = content_type.to_ascii_lowercase();
            let bt_lower = final_text.trim_start().to_ascii_lowercase();
            let is_html = ct_lower.contains("text/html")
                || bt_lower.starts_with("<!doctype html")
                || bt_lower.starts_with("<html");

            if matches!(final_status.as_u16(), 404 | 405) || is_html {
                last_error = Some(format!(
                    "候选地址 {url} 未提供对话接口（HTTP {}）",
                    final_status.as_u16()
                ));
                continue;
            }

            if !final_status.is_success() {
                return ModelTestResult {
                    ok: false,
                    latency_ms: start.elapsed().as_millis() as u64,
                    resolved_base_url: candidate.clone(),
                    url_corrected: false,
                    model: Some(provider.provider.model_name.clone()),
                    reply: None,
                    reply_preview: None,
                    error: Some(format!(
                        "模型服务返回错误状态 {final_status}：{}",
                        scrub_provider_secret(&final_text, provider)
                    )),
                    tried_urls,
                };
            }

            let body: Value = match serde_json::from_str(&final_text) {
                Ok(v) => v,
                Err(e) => {
                    last_error = Some(format!("候选地址 {url} 响应 JSON 无效：{e}"));
                    continue;
                }
            };

            let parsed = match probe_provider.provider.protocol {
                ModelProtocol::OpenAiCompat => parse_openai_response(&body),
                ModelProtocol::Anthropic => parse_anthropic_response(&body),
                ModelProtocol::Gemini => parse_gemini_response(&body),
                ModelProtocol::Ollama => parse_ollama_response(&body),
            };

            match parsed {
                Ok(llm_resp) => {
                    let preview = truncate_chars(llm_resp.content.trim(), 120);
                    let url_corrected = candidate.trim_end_matches('/') != raw_trimmed;
                    return ModelTestResult {
                        ok: true,
                        latency_ms: start.elapsed().as_millis() as u64,
                        resolved_base_url: candidate.clone(),
                        url_corrected,
                        model: Some(provider.provider.model_name.clone()),
                        reply: Some(llm_resp.content),
                        reply_preview: Some(preview),
                        error: None,
                        tried_urls,
                    };
                }
                Err(e) => {
                    last_error = Some(e.to_string());
                    continue;
                }
            }
        }

        ModelTestResult {
            ok: false,
            latency_ms: start.elapsed().as_millis() as u64,
            resolved_base_url: candidates.first().cloned().unwrap_or(raw_trimmed),
            url_corrected: false,
            model: Some(provider.provider.model_name.clone()),
            reply: None,
            reply_preview: None,
            error: Some(last_error.unwrap_or_else(|| "所有候选接口地址均连接失败".to_string())),
            tried_urls,
        }
    }
}

pub(super) const MAX_RETRY_ATTEMPTS: u32 = 3;
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

pub(super) fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 429 | 500 | 502 | 503 | 504 | 529)
}

pub(super) fn is_retryable_reqwest_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_request()
}

/// 解析 `Retry-After` 响应头（支持秒数或 HTTP-date），上限 30 秒
pub fn parse_retry_after(value: &str, now: DateTime<Utc>) -> Option<Duration> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs).min(MAX_RETRY_DELAY));
    }
    if let Ok(secs_f) = trimmed.parse::<f64>()
        && secs_f.is_finite()
        && secs_f >= 0.0
    {
        return Some(Duration::from_secs_f64(secs_f).min(MAX_RETRY_DELAY));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        let delta = dt.with_timezone(&Utc).signed_duration_since(now);
        let ms = delta.num_milliseconds().max(0) as u64;
        return Some(Duration::from_millis(ms).min(MAX_RETRY_DELAY));
    }
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%a, %d %b %Y %H:%M:%S GMT") {
        let delta = dt.and_utc().signed_duration_since(now);
        let ms = delta.num_milliseconds().max(0) as u64;
        return Some(Duration::from_millis(ms).min(MAX_RETRY_DELAY));
    }
    None
}

pub(super) fn retry_delay(attempt: u32, retry_after: Option<Duration>) -> Duration {
    if let Some(ra) = retry_after {
        return ra.min(MAX_RETRY_DELAY);
    }
    let base_ms = 350u64.saturating_mul(1u64 << attempt.min(4));
    let jitter_ms = rand::random::<u64>() % base_ms.max(1);
    Duration::from_millis(jitter_ms.clamp(1, 10_000))
}

fn dedup_models(models: Vec<DiscoveredModel>) -> Vec<DiscoveredModel> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(models.len());
    for m in models {
        if !m.id.is_empty() && seen.insert(m.id.clone()) {
            out.push(m);
        }
    }
    out
}

/// 解析 OpenAI 兼容 `/models` 响应
pub fn parse_openai_models_response(body: &Value) -> Result<Vec<DiscoveredModel>, EngineError> {
    parse_openai_models_response_with_base(body, "")
}

/// 解析 OpenAI 兼容 `/models` 响应（结合 Base URL 与目录规则推断分组与能力）
pub fn parse_openai_models_response_with_base(
    body: &Value,
    base_url: &str,
) -> Result<Vec<DiscoveredModel>, EngineError> {
    let arr = body
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| body.get("models").and_then(Value::as_array))
        .ok_or_else(|| EngineError::Parse("模型列表响应缺少 data 数组".to_string()))?;
    let models: Vec<DiscoveredModel> = arr
        .iter()
        .filter_map(|item| {
            let id = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)?
                .trim()
                .to_string();
            if id.is_empty() {
                return None;
            }
            let display_name = item
                .get("display_name")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != id)
                .map(ToString::to_string);
            let mut m = infer_discovered_model(
                ModelProtocol::OpenAiCompat,
                base_url,
                id,
                display_name,
            );
            if let Some(mods) = item
                .pointer("/architecture/input_modalities")
                .and_then(Value::as_array)
                && mods
                    .iter()
                    .any(|x| x.as_str().is_some_and(|s| s.eq_ignore_ascii_case("image")))
            {
                m.supports_vision = true;
            }
            Some(m)
        })
        .collect();
    Ok(dedup_models(models))
}

/// 解析 Ollama `/api/tags` 响应
pub fn parse_ollama_tags_response(body: &Value) -> Result<Vec<DiscoveredModel>, EngineError> {
    parse_ollama_tags_response_with_base(body, "")
}

/// 解析 Ollama `/api/tags` 响应（结合 Base URL 与目录规则推断分组与能力）
pub fn parse_ollama_tags_response_with_base(
    body: &Value,
    base_url: &str,
) -> Result<Vec<DiscoveredModel>, EngineError> {
    let arr = body
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| EngineError::Parse("Ollama 标签响应缺少 models 数组".to_string()))?;
    let models: Vec<DiscoveredModel> = arr
        .iter()
        .filter_map(|item| {
            let id = item
                .get("name")
                .or_else(|| item.get("model"))
                .and_then(Value::as_str)?
                .trim()
                .to_string();
            if id.is_empty() {
                return None;
            }
            let display_name = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != id)
                .map(ToString::to_string);
            Some(infer_discovered_model(
                ModelProtocol::Ollama,
                base_url,
                id,
                display_name,
            ))
        })
        .collect();
    Ok(dedup_models(models))
}

/// 解析 Gemini `/v1beta/models` 响应（自动剥离 `models/` 前缀）
pub fn parse_gemini_models_response(body: &Value) -> Result<Vec<DiscoveredModel>, EngineError> {
    parse_gemini_models_response_with_base(body, "")
}

/// 解析 Gemini `/v1beta/models` 响应（结合 Base URL 与目录规则推断分组与能力）
pub fn parse_gemini_models_response_with_base(
    body: &Value,
    base_url: &str,
) -> Result<Vec<DiscoveredModel>, EngineError> {
    let arr = body
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| EngineError::Parse("Gemini 模型列表响应缺少 models 数组".to_string()))?;
    let models: Vec<DiscoveredModel> = arr
        .iter()
        .filter_map(|item| {
            let raw_name = item.get("name").and_then(Value::as_str)?.trim();
            let id = raw_name
                .strip_prefix("models/")
                .unwrap_or(raw_name)
                .to_string();
            if id.is_empty() {
                return None;
            }
            let display_name = item
                .get("displayName")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            Some(infer_discovered_model(
                ModelProtocol::Gemini,
                base_url,
                id,
                display_name,
            ))
        })
        .collect();
    Ok(dedup_models(models))
}

/// 解析 Anthropic `/v1/models` 响应
pub fn parse_anthropic_models_response(body: &Value) -> Result<Vec<DiscoveredModel>, EngineError> {
    parse_anthropic_models_response_with_base(body, "")
}

/// 解析 Anthropic `/v1/models` 响应（结合 Base URL 与目录规则推断分组与能力）
pub fn parse_anthropic_models_response_with_base(
    body: &Value,
    base_url: &str,
) -> Result<Vec<DiscoveredModel>, EngineError> {
    let arr = body
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| body.get("models").and_then(Value::as_array))
        .ok_or_else(|| EngineError::Parse("模型列表响应缺少 data 数组".to_string()))?;
    let models: Vec<DiscoveredModel> = arr
        .iter()
        .filter_map(|item| {
            let id = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)?
                .trim()
                .to_string();
            if id.is_empty() {
                return None;
            }
            let display_name = item
                .get("display_name")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != id)
                .map(ToString::to_string);
            Some(infer_discovered_model(
                ModelProtocol::Anthropic,
                base_url,
                id,
                display_name,
            ))
        })
        .collect();
    Ok(dedup_models(models))
}

/// Anthropic 常用模型列表兜底
pub fn curated_anthropic_models() -> Vec<DiscoveredModel> {
    [
        ("claude-sonnet-4-20250514", "Claude Sonnet 4"),
        ("claude-opus-4-20250514", "Claude Opus 4"),
        ("claude-3-7-sonnet-20250219", "Claude 3.7 Sonnet"),
        ("claude-3-5-sonnet-20241022", "Claude 3.5 Sonnet"),
        ("claude-3-5-haiku-20241022", "Claude 3.5 Haiku"),
    ]
    .into_iter()
    .map(|(id, name)| {
        infer_discovered_model(
            ModelProtocol::Anthropic,
            "https://api.anthropic.com",
            id.to_string(),
            Some(name.to_string()),
        )
    })
    .collect()
}
