//! 上下文预算、回复篇幅与上游超限静默降级的编排层测试

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::Utc;
use futures_util::Stream;
use serde_json::Value;
use tieba_prime_domain::{
    AssistantChatRequest, AssistantConfig, AssistantPermissions, AssistantReplyLength,
    AssistantSessionRpState, ModelProtocol, ModelProvider, RpPreset, ThinkingEffort,
};
use tokio::sync::mpsc;

use crate::EngineError;
use crate::llm::{
    LlmClient, LlmMessage, LlmResponse, LlmStreamChunk, LlmToolDef, ResolvedProvider,
};

use super::{
    AssistantOrchestrator, AssistantStreamEvent, AssistantToolExecutor, RpChatBundle,
    ToolExecutionResult, builtin_rp_presets,
};

type Call = (ResolvedProvider, Vec<LlmMessage>);

/// 按脚本依次返回结果，并记录每次实际发送的模型配置与消息
struct ScriptedLlm {
    script: Mutex<VecDeque<Result<String, String>>>,
    calls: Mutex<Vec<Call>>,
    /// 流式模式下在脚本错误之前先推送一段正文
    partial_before_error: bool,
}

impl ScriptedLlm {
    fn new(script: Vec<Result<&str, &str>>) -> Self {
        Self {
            script: Mutex::new(
                script
                    .into_iter()
                    .map(|r| r.map(str::to_string).map_err(str::to_string))
                    .collect(),
            ),
            calls: Mutex::new(Vec::new()),
            partial_before_error: false,
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    fn next(&self, provider: &ResolvedProvider, messages: &[LlmMessage]) -> Result<String, String> {
        self.calls
            .lock()
            .unwrap()
            .push((provider.clone(), messages.to_vec()));
        self.script
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err("脚本已用完".to_string()))
    }
}

#[async_trait]
impl LlmClient for ScriptedLlm {
    async fn complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        _tools: &[LlmToolDef],
    ) -> Result<LlmResponse, EngineError> {
        self.next(provider, messages)
            .map(|content| LlmResponse {
                content,
                ..Default::default()
            })
            .map_err(EngineError::Llm)
    }

    async fn stream_complete(
        &self,
        provider: &ResolvedProvider,
        messages: &[LlmMessage],
        _tools: &[LlmToolDef],
    ) -> Result<Pin<Box<dyn Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>>, EngineError>
    {
        let chunk = |content: String| {
            Ok(LlmStreamChunk {
                delta_content: Some(content),
                delta_thinking: None,
                thinking_signature: None,
                tool_calls: Vec::new(),
                done: true,
                usage: None,
            })
        };
        let items = match self.next(provider, messages) {
            Ok(content) => vec![chunk(content)],
            Err(msg) if self.partial_before_error => {
                vec![chunk("半截回复".to_string()), Err(EngineError::Llm(msg))]
            }
            Err(msg) => return Err(EngineError::Llm(msg)),
        };
        Ok(Box::pin(futures_util::stream::iter(items)))
    }
}

struct NoTools;

#[async_trait]
impl AssistantToolExecutor for NoTools {
    async fn execute(&self, _: &str, _: Value) -> Result<ToolExecutionResult, EngineError> {
        Ok(ToolExecutionResult::default())
    }
}

fn provider(max_tokens: u32) -> ResolvedProvider {
    ResolvedProvider::new(
        ModelProvider {
            id: "p1".into(),
            name: "test".into(),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: "https://example.com/v1".into(),
            model_name: "test-model".into(),
            has_api_key: true,
            extra_headers: vec![],
            supports_vision: false,
            supports_tools: true,
            thinking_effort: ThinkingEffort::Off,
            max_tokens,
            temperature: 0.7,
            timeout_secs: 60,
            enabled: true,
            updated_at: Utc::now(),
        },
        Some("sk-test".into()),
    )
}

/// 不带任何工具组的最小预设，避免工具定义干扰预算
fn bare_preset() -> RpPreset {
    let mut preset = builtin_rp_presets()
        .into_iter()
        .find(|p| p.id == "builtin-immersive-rp")
        .unwrap();
    preset.steps.retain(|s| {
        !matches!(
            s.marker.as_deref(),
            Some("tiebaTools" | "tiebaContext" | "webSearch" | "rpBuilder")
        )
    });
    preset
}

fn bundle(preset: RpPreset) -> RpChatBundle {
    RpChatBundle {
        preset,
        character: None,
        persona: None,
        lore_entries: Vec::new(),
        lore_pack_metas: Vec::new(),
        cleaners: Vec::new(),
        session_rp: AssistantSessionRpState::default(),
    }
}

fn long_history(turns: usize) -> Vec<LlmMessage> {
    (0..turns)
        .flat_map(|i| {
            [
                LlmMessage::user(format!("旧问题{i}：{}", "内容".repeat(300))),
                LlmMessage::assistant(format!("旧回答{i}：{}", "回复".repeat(300))),
            ]
        })
        .collect()
}

fn request(message: &str) -> AssistantChatRequest {
    AssistantChatRequest {
        session_id: Some("s".into()),
        message: message.into(),
        context: None,
        images: Vec::new(),
    }
}

async fn run_rp(
    llm: &ScriptedLlm,
    preset: RpPreset,
    history: &[LlmMessage],
    provider: &ResolvedProvider,
    tx: Option<mpsc::Sender<AssistantStreamEvent>>,
) -> Result<String, EngineError> {
    let orchestrator = AssistantOrchestrator::with_default_store();
    let config = AssistantConfig::default();
    let rp = bundle(preset);
    let req = request("现在的问题");
    let perms = AssistantPermissions::default;
    let outcome = match tx {
        Some(tx) => {
            orchestrator
                .chat_stream_with_rp(
                    &req, &config, &[], None, &rp, history, llm, provider, &NoTools, perms, tx,
                )
                .await
        }
        None => {
            orchestrator
                .chat_with_rp(
                    &req, &config, &[], None, &rp, history, llm, provider, &NoTools, perms,
                )
                .await
        }
    };
    outcome.map(|o| o.message.content)
}

fn history_count(messages: &[LlmMessage]) -> usize {
    messages
        .iter()
        .filter(|m| m.content.starts_with("旧问题") || m.content.starts_with("旧回答"))
        .count()
}

fn last_user(messages: &[LlmMessage]) -> &str {
    &messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .unwrap()
        .content
}

fn has_current_input(messages: &[LlmMessage]) -> bool {
    messages
        .iter()
        .any(|m| m.role == "user" && m.content.starts_with("现在的问题"))
}

const OVERFLOW_8K: &str =
    "400：This model's maximum context length is 8000 tokens. Please reduce the length.";

#[tokio::test]
async fn reply_length_never_changes_explicit_max_tokens_and_lands_on_last_user() {
    for (length, marker) in [
        (AssistantReplyLength::Short, "短聊模式"),
        (AssistantReplyLength::Balanced, "适中模式"),
        (AssistantReplyLength::Detailed, "详聊模式"),
    ] {
        let mut preset = bare_preset();
        preset.sampling.max_tokens = Some(700);
        preset.reply_length = Some(length);
        let llm = ScriptedLlm::new(vec![Ok("好")]);
        run_rp(&llm, preset, &[], &provider(2048), None)
            .await
            .unwrap();
        let (sent_provider, messages) = llm.calls().remove(0);
        assert_eq!(
            sent_provider.sampling_overrides.unwrap().max_tokens,
            Some(700)
        );
        assert_eq!(sent_provider.provider.max_tokens, 700);
        assert!(has_current_input(&messages));
        assert!(last_user(&messages).contains(marker));
    }
}

#[tokio::test]
async fn overflow_is_silently_degraded_and_resent() {
    for stream in [false, true] {
        let llm = ScriptedLlm::new(vec![Err(OVERFLOW_8K), Ok("降级后成功")]);
        let (tx, mut rx) = mpsc::channel(64);
        let content = run_rp(
            &llm,
            bare_preset(),
            &long_history(20),
            &provider(8192),
            stream.then_some(tx),
        )
        .await
        .unwrap();
        assert_eq!(content, "降级后成功");
        let calls = llm.calls();
        assert_eq!(calls.len(), 2);
        assert!(history_count(&calls[1].1) < history_count(&calls[0].1));
        // 输出上限撑满上游窗口时同步收紧
        assert_eq!(calls[1].0.provider.max_tokens, 2000);
        assert!(has_current_input(&calls[1].1));
        assert!(last_user(&calls[1].1).contains("系统篇幅指令"));
        let mut visible = String::new();
        while let Ok(event) = rx.try_recv() {
            match event {
                AssistantStreamEvent::ContentDelta { delta } => visible.push_str(&delta),
                AssistantStreamEvent::Done { .. } => {}
                other => panic!("降级过程不应向用户发事件：{other:?}"),
            }
        }
        assert_eq!(visible, if stream { "降级后成功" } else { "" });
    }
}

#[tokio::test]
async fn overflow_without_history_reports_context_setting_too_large() {
    let llm = ScriptedLlm::new(vec![Err("prompt is too long")]);
    let err = run_rp(&llm, bare_preset(), &[], &provider(2048), None)
        .await
        .unwrap_err();
    assert!(matches!(err, EngineError::ContextOverflow(_)), "{err:?}");
    assert!(err.to_string().starts_with("上下文设置超量：当前请求约"));
    assert_eq!(llm.calls().len(), 1);
}

#[tokio::test]
async fn overflow_stops_after_two_retries_with_parsed_limit() {
    let llm = ScriptedLlm::new(vec![Err(OVERFLOW_8K); 4]);
    let err = run_rp(&llm, bare_preset(), &long_history(40), &provider(1024), None)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("上下文设置超量"), "{err}");
    assert!(err.to_string().contains("8000 tokens"), "{err}");
    let calls = llm.calls();
    assert_eq!(calls.len(), 3);
    assert!(history_count(&calls[2].1) < history_count(&calls[1].1));
}

#[tokio::test]
async fn no_silent_retry_after_output_reached_the_user() {
    let mut llm = ScriptedLlm::new(vec![Err(OVERFLOW_8K), Ok("不该用到")]);
    llm.partial_before_error = true;
    let (tx, _rx) = mpsc::channel(64);
    let err = run_rp(
        &llm,
        bare_preset(),
        &long_history(10),
        &provider(2048),
        Some(tx),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, EngineError::Llm(_)), "{err:?}");
    assert_eq!(llm.calls().len(), 1);
}

#[tokio::test]
async fn plain_mode_degrades_by_dropping_oldest_history() {
    let llm = ScriptedLlm::new(vec![Err("context_length_exceeded"), Ok("好了")]);
    let config = AssistantConfig {
        reply_length: AssistantReplyLength::Detailed,
        ..Default::default()
    };
    let message = AssistantOrchestrator::with_default_store()
        .chat(
            &request("现在的问题"),
            &config,
            &[],
            &long_history(20),
            &llm,
            &provider(4096),
            &NoTools,
        )
        .await
        .unwrap();
    assert_eq!(message.content, "好了");
    let calls = llm.calls();
    assert!(history_count(&calls[1].1) < history_count(&calls[0].1));
    assert!(!calls[1].1.iter().any(|m| m.content.starts_with("旧问题0：")));
    assert!(calls[1].1[0].content.contains("详聊"));
    assert!(last_user(&calls[1].1).contains("详聊模式"));
}
