//! 单轮模型流式调用、思考块过滤与视觉能力降级处理

use futures_util::StreamExt;
use tokio::sync::mpsc;

use crate::EngineError;
use crate::llm::{LlmClient, LlmMessage, LlmResponse, LlmToolDef, ResolvedProvider};

use super::AssistantStreamEvent;
use super::dsml_filter::StreamingToolMarkupFilter;
use super::think_filter::StreamingThinkFilter;

pub(super) async fn call_llm_round(
    llm: &dyn LlmClient,
    provider: &ResolvedProvider,
    messages: &[LlmMessage],
    tools: &[LlmToolDef],
    stream_tx: Option<&mpsc::Sender<AssistantStreamEvent>>,
    // 一旦向用户推送过思考或正文即置位（调用失败时同样保留）
    emitted: &mut bool,
) -> Result<LlmResponse, EngineError> {
    if let Some(tx) = stream_tx {
        let mut stream = llm.stream_complete(provider, messages, tools).await?;
        let mut round_content = String::new();
        let mut round_thinking = String::new();
        let mut round_signature: Option<String> = None;
        let mut round_tool_calls = Vec::new();
        let mut round_usage = Default::default();
        let mut think_filter = StreamingThinkFilter::default();
        let mut dsml_filter = StreamingToolMarkupFilter::default();
        let mut emitted_visible = false;
        while let Some(item) = stream.next().await {
            let chunk = item?;
            if let Some(dt) = chunk.delta_thinking.filter(|s| !s.is_empty()) {
                round_thinking.push_str(&dt);
                *emitted = true;
                let _ = tx
                    .send(AssistantStreamEvent::ThinkingDelta { delta: dt })
                    .await;
            }
            if let Some(dc) = chunk.delta_content.filter(|s| !s.is_empty()) {
                let (vis, thk) = think_filter.push(&dc);
                if !thk.is_empty() {
                    round_thinking.push_str(&thk);
                    *emitted = true;
                    let _ = tx
                        .send(AssistantStreamEvent::ThinkingDelta { delta: thk })
                        .await;
                }
                if !vis.is_empty() {
                    round_content.push_str(&vis);
                    let safe_vis = dsml_filter.push(&vis);
                    let safe_vis = if !emitted_visible {
                        safe_vis.trim_start().to_string()
                    } else {
                        safe_vis
                    };
                    if !safe_vis.is_empty() {
                        emitted_visible = true;
                        *emitted = true;
                        let _ = tx
                            .send(AssistantStreamEvent::ContentDelta { delta: safe_vis })
                            .await;
                    }
                }
            }
            if let Some(sig) = chunk.thinking_signature.filter(|s| !s.is_empty()) {
                match round_signature.as_mut() {
                    Some(existing) => existing.push_str(&sig),
                    None => round_signature = Some(sig),
                }
            }
            if !chunk.tool_calls.is_empty() {
                round_tool_calls.extend(chunk.tool_calls);
            }
            if let Some(u) = chunk.usage {
                round_usage = u;
            }
        }
        let (tail_vis, tail_thk) = think_filter.finish();
        if !tail_thk.is_empty() {
            round_thinking.push_str(&tail_thk);
            *emitted = true;
            let _ = tx
                .send(AssistantStreamEvent::ThinkingDelta { delta: tail_thk })
                .await;
        }
        if !tail_vis.is_empty() {
            round_content.push_str(&tail_vis);
            let safe_tail = dsml_filter.push(&tail_vis);
            let safe_tail = if !emitted_visible {
                safe_tail.trim_start().to_string()
            } else {
                safe_tail
            };
            if !safe_tail.is_empty() {
                emitted_visible = true;
                *emitted = true;
                let _ = tx
                    .send(AssistantStreamEvent::ContentDelta { delta: safe_tail })
                    .await;
            }
        }
        let flushed = dsml_filter.finish();
        let flushed = if !emitted_visible {
            flushed.trim_start().to_string()
        } else {
            flushed
        };
        if !flushed.is_empty() {
            *emitted = true;
            let _ = tx
                .send(AssistantStreamEvent::ContentDelta { delta: flushed })
                .await;
        }
        Ok(LlmResponse {
            content: round_content.trim_start().to_string(),
            thinking: if round_thinking.is_empty() {
                None
            } else {
                Some(round_thinking)
            },
            thinking_signature: round_signature,
            tool_calls: round_tool_calls,
            usage: round_usage,
            finish_reason: None,
        })
    } else {
        llm.complete(provider, messages, tools).await
    }
}

pub(super) fn has_message_images(messages: &[LlmMessage]) -> bool {
    messages.iter().any(|m| !m.images.is_empty())
}

pub(super) fn looks_like_vision_unsupported_error(err: &EngineError) -> bool {
    let lower = err.to_string().to_ascii_lowercase();
    lower.contains("image_url")
        || lower.contains("vision")
        || lower.contains("multimodal")
        || lower.contains("does not support image")
        || lower.contains("image is not supported")
        || lower.contains("invalid content type")
        || lower.contains("inline_data")
        || lower.contains("inlinedata")
}

pub(super) fn strip_images_with_notice(messages: &mut [LlmMessage]) {
    for msg in messages.iter_mut() {
        if !msg.images.is_empty() {
            let count = msg.images.len();
            msg.images.clear();
            msg.content.push_str(&format!(
                "\n\n（系统提示：当前所选对话模型不支持直接识别图片像素，已跳过 {count} 张图片。请直接向用户说明当前模型不支持看图，并建议在模型设置中开启视觉能力或配置支持看图的模型。）"
            ));
        }
    }

}

