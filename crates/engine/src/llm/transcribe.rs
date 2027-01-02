//! 跨协议云端音频转写（Gemini inlineData / OpenAI 兼容 multipart `/audio/transcriptions`）

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};
use tieba_prime_domain::{ModelProtocol, TranscribeAudioRequest, TranscribeAudioResponse};

use crate::EngineError;

use super::ResolvedProvider;
use super::client::UniversalLlmClient;
use super::gemini::parse_gemini_response;
use super::ollama::{MAX_LLM_ERROR_BODY_BYTES, MAX_LLM_RESPONSE_BYTES, read_response_text_bounded};
use super::ssrf::normalized_base_or_trim;
use super::streaming::{sanitize_llm_reqwest_error, scrub_provider_secret};

/// 允许上传转写的音频解码后最大体积（15 MiB）
pub const MAX_TRANSCRIBE_AUDIO_BYTES: usize = 15 * 1024 * 1024;
/// 原始 `audio_base64` 字符串上限（容忍换行与 data URL 前缀，避免超长空白攻击）
const MAX_TRANSCRIBE_RAW_B64_CHARS: usize = 24 * 1024 * 1024;
/// OpenAI 兼容转写接口默认模型名
pub const DEFAULT_OPENAI_STT_MODEL: &str = "whisper-1";
/// 默认转写超时（当服务商 timeout_secs 为 0 时使用）
const DEFAULT_TRANSCRIBE_TIMEOUT_SECS: u64 = 60;

const GEMINI_TRANSCRIBE_PROMPT: &str = "请将这段语音准确转写为原语言纯文本，保留自然标点，不要添加任何解释、前缀、时间戳或额外评论；若没有人声或完全听不清，请只输出空字符串。";

const UNSUPPORTED_STT_PROTOCOL_MSG: &str = "当前模型协议不支持云端语音转写，请改用 Gemini 或 OpenAI 兼容（如 Whisper / SenseVoice）服务商，或在设置中切换为系统原生语音模式";

struct ValidatedAudio {
    bytes: Vec<u8>,
    canonical_b64: String,
    mime_type: &'static str,
    filename: String,
}

fn normalize_audio_mime(raw: &str) -> Result<(&'static str, &'static str), EngineError> {
    let base = raw
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "audio/webm" => Ok(("audio/webm", "webm")),
        "audio/mp4" => Ok(("audio/mp4", "m4a")),
        "audio/m4a" => Ok(("audio/m4a", "m4a")),
        "audio/x-m4a" => Ok(("audio/mp4", "m4a")),
        "audio/mpeg" => Ok(("audio/mpeg", "mp3")),
        "audio/mp3" => Ok(("audio/mp3", "mp3")),
        "audio/wav" => Ok(("audio/wav", "wav")),
        "audio/x-wav" => Ok(("audio/wav", "wav")),
        "audio/ogg" => Ok(("audio/ogg", "ogg")),
        "audio/flac" => Ok(("audio/flac", "flac")),
        "audio/aac" => Ok(("audio/aac", "aac")),
        _ => Err(EngineError::InvalidInput(format!(
            "不支持的音频格式「{base}」，仅支持 webm/mp4/m4a/mp3/wav/ogg/flac/aac"
        ))),
    }
}

fn sanitize_audio_filename(raw: Option<&str>, fallback_ext: &str) -> String {
    let fallback = format!("voice.{fallback_ext}");
    let Some(name) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback;
    };
    let leaf = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim();
    let cleaned: String = leaf
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '\'' | ';' | '\r' | '\n'))
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') || !c.is_ascii() {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ');
    if cleaned.is_empty() {
        fallback
    } else if cleaned.contains('.') {
        cleaned.to_string()
    } else {
        format!("{cleaned}.{fallback_ext}")
    }
}

fn strip_optional_data_url_prefix(raw: &str) -> Result<&str, EngineError> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("data:") {
        let Some((meta, payload)) = rest.split_once(',') else {
            return Err(EngineError::InvalidInput(
                "音频 data URL 格式无效，缺少 Base64 分隔符".to_string(),
            ));
        };
        if !meta.to_ascii_lowercase().ends_with(";base64") {
            return Err(EngineError::InvalidInput(
                "音频 data URL 必须使用 base64 编码".to_string(),
            ));
        }
        Ok(payload)
    } else {
        Ok(trimmed)
    }
}

fn decode_and_validate_audio(req: &TranscribeAudioRequest) -> Result<ValidatedAudio, EngineError> {
    let (mime_type, extension) = normalize_audio_mime(&req.mime_type)?;
    if req.audio_base64.len() > MAX_TRANSCRIBE_RAW_B64_CHARS {
        return Err(EngineError::InvalidInput(
            "录音文件超过 15MB 上限，请缩短录音时长后重试".to_string(),
        ));
    }
    let payload = strip_optional_data_url_prefix(&req.audio_base64)?;
    let has_ws = payload.bytes().any(|b| b.is_ascii_whitespace());
    let cleaned_owned;
    let clean_b64 = if has_ws {
        cleaned_owned = payload
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect::<String>();
        cleaned_owned.as_str()
    } else {
        payload
    };
    if clean_b64.is_empty() {
        return Err(EngineError::InvalidInput(
            "录音内容为空，请重新录制".to_string(),
        ));
    }
    let max_b64_len = MAX_TRANSCRIBE_AUDIO_BYTES.div_ceil(3) * 4;
    if clean_b64.len() > max_b64_len {
        return Err(EngineError::InvalidInput(
            "录音文件超过 15MB 上限，请缩短录音时长后重试".to_string(),
        ));
    }
    let bytes = BASE64
        .decode(clean_b64)
        .map_err(|_| EngineError::InvalidInput("音频 Base64 解码失败".to_string()))?;
    if bytes.is_empty() {
        return Err(EngineError::InvalidInput(
            "录音内容为空，请重新录制".to_string(),
        ));
    }
    if bytes.len() > MAX_TRANSCRIBE_AUDIO_BYTES {
        return Err(EngineError::InvalidInput(
            "录音文件超过 15MB 上限，请缩短录音时长后重试".to_string(),
        ));
    }
    let filename = sanitize_audio_filename(req.filename.as_deref(), extension);
    let canonical_b64 = BASE64.encode(&bytes);
    Ok(ValidatedAudio {
        bytes,
        canonical_b64,
        mime_type,
        filename,
    })
}

fn sanitize_language_hint(raw: Option<&str>) -> Option<String> {
    let lang = raw.map(str::trim).filter(|s| !s.is_empty())?;
    if lang.len() > 32
        || !lang
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    Some(lang.to_string())
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|s| !s.is_empty())
}

fn normalize_gemini_model_name(raw: &str) -> Result<String, EngineError> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("models/")
        .unwrap_or(trimmed)
        .trim();
    if stripped.is_empty()
        || stripped.contains(['/', '\\', '?', '#'])
        || stripped.chars().any(char::is_whitespace)
    {
        return Err(EngineError::InvalidInput(
            "Gemini 转写模型名称无效".to_string(),
        ));
    }
    Ok(stripped.to_string())
}

fn build_openai_transcription_url(base_url: &str) -> String {
    let mut base = normalized_base_or_trim(ModelProtocol::OpenAiCompat, base_url);
    loop {
        let lower = base.to_ascii_lowercase();
        if lower.ends_with("/audio/transcriptions") {
            return base;
        }
        if let Some(suffix) = ["/chat/completions", "/responses"]
            .into_iter()
            .find(|s| lower.ends_with(s))
        {
            base.truncate(base.len() - suffix.len());
            base = base.trim_end_matches('/').to_string();
            continue;
        }
        break;
    }
    format!("{base}/audio/transcriptions")
}

fn build_gemini_transcription_url(base_url: &str, model: &str) -> String {
    let base = normalized_base_or_trim(ModelProtocol::Gemini, base_url);
    let prefix = if base.ends_with("/v1beta") || base.ends_with("/v1") {
        base
    } else {
        format!("{base}/v1beta")
    };
    format!("{prefix}/models/{model}:generateContent")
}

fn parse_openai_transcription_body(body_text: &str) -> Result<String, EngineError> {
    let trimmed = body_text.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        if let Some(text) = val.get("text").and_then(Value::as_str) {
            return Ok(text.trim().to_string());
        }
        if let Some(err_msg) = val
            .get("error")
            .and_then(|e| e.get("message").or(Some(e)))
            .and_then(|v| v.as_str().map(str::to_string).or_else(|| Some(v.to_string())))
        {
            return Err(EngineError::Llm(format!("语音转写服务报错：{err_msg}")));
        }
        return Err(EngineError::Parse(
            "OpenAI 兼容转写响应 JSON 缺少 text 字段".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

fn request_timeout(provider: &ResolvedProvider) -> Duration {
    let secs = if provider.provider.timeout_secs > 0 {
        provider.provider.timeout_secs
    } else {
        DEFAULT_TRANSCRIBE_TIMEOUT_SECS
    };
    Duration::from_secs(secs)
}

async fn transcribe_via_gemini(
    client: &UniversalLlmClient,
    provider: &ResolvedProvider,
    audio: ValidatedAudio,
    model_override: Option<&str>,
    language: Option<&str>,
) -> Result<TranscribeAudioResponse, EngineError> {
    let raw_model = model_override.unwrap_or(&provider.provider.model_name);
    let model = normalize_gemini_model_name(raw_model)?;
    let url = build_gemini_transcription_url(&provider.provider.base_url, &model);
    let (http, parsed_url) = client.client_for_url(&url).await?;

    let mut prompt = GEMINI_TRANSCRIBE_PROMPT.to_string();
    if let Some(lang) = sanitize_language_hint(language) {
        prompt.push_str(&format!("\n（音频主要语言参考：{lang}）"));
    }

    let body = json!({
        "contents": [{
            "role": "user",
            "parts": [
                { "text": prompt },
                {
                    "inlineData": {
                        "mimeType": audio.mime_type,
                        "data": audio.canonical_b64,
                    }
                }
            ]
        }],
        "generationConfig": {
            "temperature": 0.0
        }
    });

    let mut headers = Vec::new();
    if let Some(key) = provider.secret_key.as_deref().filter(|k| !k.is_empty()) {
        headers.push(("x-goog-api-key".to_string(), key.to_string()));
    }
    headers.extend(provider.provider.extra_headers.clone());

    let mut req = http
        .post(parsed_url.as_str())
        .timeout(request_timeout(provider))
        .json(&body);
    for (k, v) in &headers {
        req = req.header(k, v);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| sanitize_llm_reqwest_error("Gemini 语音转写请求失败", e))?;
    let status = resp.status();
    if !status.is_success() {
        let err_text = read_response_text_bounded(
            resp,
            MAX_LLM_ERROR_BODY_BYTES,
            "读取 Gemini 语音转写错误响应",
        )
        .await
        .unwrap_or_default();
        return Err(EngineError::Llm(format!(
            "Gemini 语音转写失败（HTTP {status}）：{}",
            scrub_provider_secret(&err_text, provider)
        )));
    }

    let resp_text = read_response_text_bounded(
        resp,
        MAX_LLM_RESPONSE_BYTES,
        "读取 Gemini 语音转写响应",
    )
    .await?;
    let json_body: Value = serde_json::from_str(&resp_text)
        .map_err(|e| EngineError::Parse(format!("Gemini 语音转写响应 JSON 无效：{e}")))?;
    let parsed = parse_gemini_response(&json_body)?;

    Ok(TranscribeAudioResponse {
        text: parsed.content.trim().to_string(),
        provider_id: provider.provider.id.clone(),
        model,
    })
}

async fn transcribe_via_openai_compat(
    client: &UniversalLlmClient,
    provider: &ResolvedProvider,
    audio: ValidatedAudio,
    model_override: Option<&str>,
    language: Option<&str>,
) -> Result<TranscribeAudioResponse, EngineError> {
    let model = model_override
        .unwrap_or(DEFAULT_OPENAI_STT_MODEL)
        .to_string();
    let url = build_openai_transcription_url(&provider.provider.base_url);
    let (http, parsed_url) = client.client_for_url(&url).await?;

    let file_part = Part::bytes(audio.bytes)
        .file_name(audio.filename)
        .mime_str(audio.mime_type)
        .map_err(|e| EngineError::InvalidInput(format!("音频 MIME 类型无效：{e}")))?;
    let mut form = Form::new()
        .part("file", file_part)
        .text("model", model.clone())
        .text("response_format", "json");
    if let Some(lang) = non_empty_trimmed(language) {
        form = form.text("language", lang.to_string());
    }

    let mut req = http
        .post(parsed_url.as_str())
        .timeout(request_timeout(provider))
        .multipart(form);
    if let Some(key) = provider.secret_key.as_deref().filter(|k| !k.is_empty()) {
        req = req.header("Authorization", format!("Bearer {key}"));
    }
    if url.contains("opencode.ai")
        && url.contains("/go")
        && !provider
            .provider
            .extra_headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("x-opencode-session"))
    {
        req = req.header("x-opencode-session", "ses_tieba_prime");
    }
    for (k, v) in &provider.provider.extra_headers {
        // multipart 请求的 Content-Type 必须由 reqwest 携带 boundary 自动生成
        if k.eq_ignore_ascii_case("content-type") {
            continue;
        }
        req = req.header(k, v);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| sanitize_llm_reqwest_error("OpenAI 兼容语音转写请求失败", e))?;
    let status = resp.status();
    if !status.is_success() {
        let err_text = read_response_text_bounded(
            resp,
            MAX_LLM_ERROR_BODY_BYTES,
            "读取语音转写错误响应",
        )
        .await
        .unwrap_or_default();
        return Err(EngineError::Llm(format!(
            "语音转写失败（HTTP {status}）：{}",
            scrub_provider_secret(&err_text, provider)
        )));
    }

    let resp_text =
        read_response_text_bounded(resp, MAX_LLM_RESPONSE_BYTES, "读取语音转写响应").await?;
    let text = parse_openai_transcription_body(&resp_text).map_err(|e| match e {
        EngineError::Parse(msg) => EngineError::Parse(scrub_provider_secret(&msg, provider)),
        other => EngineError::Llm(scrub_provider_secret(&other.to_string(), provider)),
    })?;

    Ok(TranscribeAudioResponse {
        text,
        provider_id: provider.provider.id.clone(),
        model,
    })
}

/// 使用指定服务商执行跨协议云端语音转写（复用 DNS 固定、SSRF 防护与密钥脱敏）
pub async fn transcribe_audio(
    client: &UniversalLlmClient,
    provider: &ResolvedProvider,
    req: &TranscribeAudioRequest,
) -> Result<TranscribeAudioResponse, EngineError> {
    if matches!(
        provider.provider.protocol,
        ModelProtocol::Anthropic | ModelProtocol::Ollama
    ) {
        return Err(EngineError::InvalidInput(
            UNSUPPORTED_STT_PROTOCOL_MSG.to_string(),
        ));
    }
    let audio = decode_and_validate_audio(req)?;
    let model_override = non_empty_trimmed(req.model.as_deref());
    match provider.provider.protocol {
        ModelProtocol::Gemini => {
            transcribe_via_gemini(client, provider, audio, model_override, req.language.as_deref())
                .await
        }
        ModelProtocol::OpenAiCompat => {
            transcribe_via_openai_compat(
                client,
                provider,
                audio,
                model_override,
                req.language.as_deref(),
            )
            .await
        }
        ModelProtocol::Anthropic | ModelProtocol::Ollama => Err(EngineError::InvalidInput(
            UNSUPPORTED_STT_PROTOCOL_MSG.to_string(),
        )),
    }
}

impl UniversalLlmClient {
    /// 调用云端音频转写接口（兼容 Gemini `generateContent` 与 OpenAI `/audio/transcriptions`）
    pub async fn transcribe_audio(
        &self,
        provider: &ResolvedProvider,
        req: &TranscribeAudioRequest,
    ) -> Result<TranscribeAudioResponse, EngineError> {
        transcribe_audio(self, provider, req).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use std::sync::{Arc, Mutex};
    use tieba_prime_domain::{ModelProvider, ThinkingEffort};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn make_provider(
        id: &str,
        protocol: ModelProtocol,
        base_url: &str,
        model_name: &str,
        secret: Option<&str>,
    ) -> ResolvedProvider {
        ResolvedProvider {
            provider: ModelProvider {
                id: id.to_string(),
                name: format!("test-{id}"),
                protocol,
                base_url: base_url.to_string(),
                model_name: model_name.to_string(),
                has_api_key: secret.is_some(),
                extra_headers: Vec::new(),
                supports_vision: false,
                supports_tools: false,
                thinking_effort: ThinkingEffort::default(),
                max_tokens: 1024,
                temperature: 0.0,
                timeout_secs: 15,
                enabled: true,
                updated_at: Utc::now(),
            },
            secret_key: secret.map(str::to_string),
            sampling_overrides: None,
        }
    }

    async fn spawn_capture_server(
        status_line: &'static str,
        content_type: &'static str,
        response_body: String,
    ) -> (
        String,
        Arc<Mutex<Option<(String, String, Vec<u8>)>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(None));
        let captured_cl = Arc::clone(&captured);
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let mut header_end = None;
            let mut expected_len = 0usize;
            loop {
                let n = socket.read(&mut chunk).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if header_end.is_none()
                    && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    header_end = Some(pos + 4);
                    let headers_str = String::from_utf8_lossy(&buf[..pos]);
                    for line in headers_str.lines() {
                        if let Some((k, v)) = line.split_once(':')
                            && k.trim().eq_ignore_ascii_case("content-length")
                        {
                            expected_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
                if let Some(end) = header_end
                    && buf.len() >= end + expected_len
                {
                    break;
                }
            }
            let end = header_end.unwrap_or(buf.len());
            let head = String::from_utf8_lossy(&buf[..end]).to_string();
            let request_line = head.lines().next().unwrap_or_default().to_string();
            let body = buf[end..].to_vec();
            *captured_cl.lock().unwrap() = Some((request_line, head, body));

            let resp = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
                response_body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
        });
        (format!("http://{addr}"), captured, handle)
    }

    #[tokio::test]
    async fn openai_compat_transcribes_multipart_and_normalizes_url() {
        let (base, captured, handle) = spawn_capture_server(
            "200 OK",
            "application/json",
            r#"{"text":"  你好贴吧，测试语音。  "}"#.to_string(),
        )
        .await;

        let provider = make_provider(
            "p-openai",
            ModelProtocol::OpenAiCompat,
            &format!("{base}/v1/chat/completions"),
            "gpt-4o-mini",
            Some("sk-secret-openai-999"),
        );
        let raw_audio = b"fake-m4a-binary-audio-bytes";
        let req = TranscribeAudioRequest {
            audio_base64: BASE64.encode(raw_audio),
            mime_type: "audio/x-m4a; codecs=mp4a.40.2".to_string(),
            filename: None,
            language: Some("zh".to_string()),
            provider_id: None,
            model: None,
        };

        let client = UniversalLlmClient::new();
        let res = transcribe_audio(&client, &provider, &req).await.unwrap();
        handle.await.unwrap();

        assert_eq!(res.text, "你好贴吧，测试语音。");
        assert_eq!(res.provider_id, "p-openai");
        assert_eq!(res.model, DEFAULT_OPENAI_STT_MODEL);

        let (req_line, headers, body) = captured.lock().unwrap().take().unwrap();
        assert!(req_line.starts_with("POST /v1/audio/transcriptions "));
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-secret-openai-999")
        );
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("content-type: multipart/form-data; boundary=")
        );
        let body_lossy = String::from_utf8_lossy(&body);
        assert!(body_lossy.contains("name=\"file\"; filename=\"voice.m4a\""));
        assert!(body_lossy.contains("Content-Type: audio/mp4"));
        assert!(body_lossy.contains("fake-m4a-binary-audio-bytes"));
        assert!(body_lossy.contains("name=\"model\""));
        assert!(body_lossy.contains("whisper-1"));
        assert!(body_lossy.contains("name=\"response_format\""));
        assert!(body_lossy.contains("json"));
        assert!(body_lossy.contains("name=\"language\""));
        assert!(body_lossy.contains("zh"));
    }

    #[tokio::test]
    async fn openai_compat_strips_responses_suffix_and_supports_plain_text() {
        let (base, captured, handle) = spawn_capture_server(
            "200 OK",
            "text/plain",
            "  纯文本转写结果  ".to_string(),
        )
        .await;
        let provider = make_provider(
            "p-resp",
            ModelProtocol::OpenAiCompat,
            &format!("{base}/v1/responses"),
            "gpt-4.1",
            None,
        );
        let req = TranscribeAudioRequest {
            audio_base64: BASE64.encode(b"wav-bytes"),
            mime_type: "audio/x-wav".to_string(),
            filename: Some("../clip.wav".to_string()),
            language: None,
            provider_id: None,
            model: Some("SenseVoiceSmall".to_string()),
        };

        let res = transcribe_audio(&UniversalLlmClient::new(), &provider, &req)
            .await
            .unwrap();
        handle.await.unwrap();

        assert_eq!(res.text, "纯文本转写结果");
        assert_eq!(res.model, "SenseVoiceSmall");
        let (req_line, _, body) = captured.lock().unwrap().take().unwrap();
        assert!(req_line.starts_with("POST /v1/audio/transcriptions "));
        let body_lossy = String::from_utf8_lossy(&body);
        assert!(body_lossy.contains("filename=\"clip.wav\""));
        assert!(body_lossy.contains("SenseVoiceSmall"));
    }

    #[tokio::test]
    async fn openai_compat_scrubs_secret_on_error_and_rejects_error_json() {
        let secret = "sk-very-secret-stt-key";
        let (base, _, handle) = spawn_capture_server(
            "401 Unauthorized",
            "application/json",
            format!(r#"{{"error":{{"message":"invalid api key {secret}"}}}}"#),
        )
        .await;
        let provider = make_provider(
            "p-err",
            ModelProtocol::OpenAiCompat,
            &format!("{base}/v1"),
            "whisper-1",
            Some(secret),
        );
        let req = TranscribeAudioRequest {
            audio_base64: BASE64.encode(b"abc"),
            mime_type: "audio/wav".to_string(),
            filename: None,
            language: None,
            provider_id: None,
            model: None,
        };
        let err = transcribe_audio(&UniversalLlmClient::new(), &provider, &req)
            .await
            .unwrap_err();
        handle.await.unwrap();
        assert!(!err.to_string().contains(secret));
        assert!(err.to_string().contains("[REDACTED]"));

        assert!(parse_openai_transcription_body(r#"{"error":{"message":"bad audio"}}"#).is_err());
        assert!(parse_openai_transcription_body(r#"{"foo":"bar"}"#).is_err());
    }

    #[tokio::test]
    async fn gemini_transcribes_inline_data_and_strips_data_url_prefix() {
        let (base, captured, handle) = spawn_capture_server(
            "200 OK",
            "application/json",
            r#"{"candidates":[{"content":{"parts":[{"text":"  今天贴吧真热闹  "}]}}]}"#.to_string(),
        )
        .await;
        let provider = make_provider(
            "p-gemini",
            ModelProtocol::Gemini,
            &base,
            "gemini-2.5-flash",
            Some("AIzaSecretGeminiKey"),
        );
        let raw_b64 = BASE64.encode(b"webm-opus-audio");
        let req = TranscribeAudioRequest {
            audio_base64: format!("data:audio/webm;codecs=opus;base64,{raw_b64}"),
            mime_type: "audio/webm;codecs=opus".to_string(),
            filename: None,
            language: Some("zh-CN".to_string()),
            provider_id: None,
            model: Some("models/gemini-2.5-pro".to_string()),
        };

        let res = transcribe_audio(&UniversalLlmClient::new(), &provider, &req)
            .await
            .unwrap();
        handle.await.unwrap();

        assert_eq!(res.text, "今天贴吧真热闹");
        assert_eq!(res.provider_id, "p-gemini");
        assert_eq!(res.model, "gemini-2.5-pro");

        let (req_line, headers, body) = captured.lock().unwrap().take().unwrap();
        assert!(req_line.starts_with("POST /v1beta/models/gemini-2.5-pro:generateContent "));
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("x-goog-api-key: aizasecretgeminikey")
        );
        let json_body: Value = serde_json::from_slice(&body).unwrap();
        let parts = json_body["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(parts[1]["inlineData"]["mimeType"], "audio/webm");
        assert_eq!(parts[1]["inlineData"]["data"], raw_b64);
    }

    #[tokio::test]
    async fn transcribe_rejects_invalid_inputs_and_unsupported_protocols() {
        let client = UniversalLlmClient::new();
        let openai = make_provider(
            "p-o",
            ModelProtocol::OpenAiCompat,
            "http://127.0.0.1:9/v1",
            "gpt-4o",
            None,
        );

        // 空音频
        let empty = TranscribeAudioRequest {
            audio_base64: "   ".to_string(),
            mime_type: "audio/webm".to_string(),
            filename: None,
            language: None,
            provider_id: None,
            model: None,
        };
        assert!(matches!(
            transcribe_audio(&client, &openai, &empty).await,
            Err(EngineError::InvalidInput(_))
        ));

        // 非法 MIME
        let bad_mime = TranscribeAudioRequest {
            audio_base64: BASE64.encode(b"hello"),
            mime_type: "text/plain".to_string(),
            filename: None,
            language: None,
            provider_id: None,
            model: None,
        };
        assert!(matches!(
            transcribe_audio(&client, &openai, &bad_mime).await,
            Err(EngineError::InvalidInput(_))
        ));

        // 超限音频 (> 15 MiB)
        let oversized_bytes = vec![0u8; MAX_TRANSCRIBE_AUDIO_BYTES + 1];
        let oversized = TranscribeAudioRequest {
            audio_base64: BASE64.encode(&oversized_bytes),
            mime_type: "audio/mp4".to_string(),
            filename: None,
            language: None,
            provider_id: None,
            model: None,
        };
        assert!(matches!(
            transcribe_audio(&client, &openai, &oversized).await,
            Err(EngineError::InvalidInput(_))
        ));

        // 非 base64 data URL
        let bad_url = TranscribeAudioRequest {
            audio_base64: "data:audio/webm,rawbytes".to_string(),
            mime_type: "audio/webm".to_string(),
            filename: None,
            language: None,
            provider_id: None,
            model: None,
        };
        assert!(matches!(
            transcribe_audio(&client, &openai, &bad_url).await,
            Err(EngineError::InvalidInput(_))
        ));

        // 不支持的协议：Anthropic / Ollama
        for proto in [ModelProtocol::Anthropic, ModelProtocol::Ollama] {
            let p = make_provider("p-bad", proto, "http://127.0.0.1:9", "m", None);
            let ok_req = TranscribeAudioRequest {
                audio_base64: BASE64.encode(b"audio"),
                mime_type: "audio/mp4".to_string(),
                filename: None,
                language: None,
                provider_id: None,
                model: None,
            };
            let err = transcribe_audio(&client, &p, &ok_req).await.unwrap_err();
            assert!(matches!(err, EngineError::InvalidInput(_)));
            assert!(err.to_string().contains("不支持云端语音转写"));
        }

        // Gemini 模型名非法
        let gemini = make_provider(
            "p-g",
            ModelProtocol::Gemini,
            "http://127.0.0.1:9",
            "bad/model",
            None,
        );
        let ok_req = TranscribeAudioRequest {
            audio_base64: BASE64.encode(b"audio"),
            mime_type: "audio/mp4".to_string(),
            filename: None,
            language: None,
            provider_id: None,
            model: None,
        };
        assert!(matches!(
            transcribe_audio(&client, &gemini, &ok_req).await,
            Err(EngineError::InvalidInput(_))
        ));
    }
}
