//! 各协议思考强度映射与 400 不兼容参数自动降级

use serde_json::{Value, json};
use tieba_prime_domain::{ModelProtocol, ThinkingEffort};

use crate::catalog::{active_catalog, resolve_model_profile};

use super::ResolvedProvider;

pub(super) fn apply_openai_thinking_and_compat(body: &mut Value, provider: &ResolvedProvider) {
    let profile = resolve_model_profile(
        &active_catalog(),
        provider.provider.protocol,
        &provider.provider.base_url,
        &provider.provider.model_name,
    );
    let effort = provider.provider.thinking_effort;

    if effort != ThinkingEffort::Auto {
        match profile.thinking_adapter.as_str() {
            "openrouter" => {
                body["reasoning"] = match effort {
                    ThinkingEffort::Off => json!({ "enabled": false }),
                    ThinkingEffort::Low => json!({ "effort": "low" }),
                    ThinkingEffort::Medium => json!({ "effort": "medium" }),
                    ThinkingEffort::High => json!({ "effort": "high" }),
                    ThinkingEffort::Auto => unreachable!(),
                };
            }
            "enable_thinking" => match effort {
                ThinkingEffort::Off => {
                    body["enable_thinking"] = Value::Bool(false);
                }
                ThinkingEffort::Low => {
                    body["enable_thinking"] = Value::Bool(true);
                    body["thinking_budget"] = json!(2048);
                }
                ThinkingEffort::Medium => {
                    body["enable_thinking"] = Value::Bool(true);
                    body["thinking_budget"] = json!(8192);
                }
                ThinkingEffort::High => {
                    body["enable_thinking"] = Value::Bool(true);
                    body["thinking_budget"] = json!(16384);
                }
                ThinkingEffort::Auto => unreachable!(),
            },
            "thinking_toggle" => {
                body["thinking"] = match effort {
                    ThinkingEffort::Off => json!({ "type": "disabled" }),
                    ThinkingEffort::Low | ThinkingEffort::Medium | ThinkingEffort::High => {
                        json!({ "type": "enabled" })
                    }
                    ThinkingEffort::Auto => unreachable!(),
                };
            }
            "openai_effort_none" => {
                body["reasoning_effort"] = Value::String(
                    match effort {
                        ThinkingEffort::Off => "none",
                        ThinkingEffort::Low => "low",
                        ThinkingEffort::Medium => "medium",
                        ThinkingEffort::High => "high",
                        ThinkingEffort::Auto => unreachable!(),
                    }
                    .to_string(),
                );
            }
            _ => match effort {
                ThinkingEffort::Off => {}
                ThinkingEffort::Low => {
                    body["reasoning_effort"] = Value::String("low".to_string());
                }
                ThinkingEffort::Medium => {
                    body["reasoning_effort"] = Value::String("medium".to_string());
                }
                ThinkingEffort::High => {
                    body["reasoning_effort"] = Value::String("high".to_string());
                }
                ThinkingEffort::Auto => unreachable!(),
            },
        }
    }

    // 推理模型经典 400 自动避坑（即使处于 Auto 档也保护 o1/o3/o4/gpt-5*）
    if profile.uses_max_completion_tokens
        && let Some(obj) = body.as_object_mut()
        && let Some(max_tok) = obj.remove("max_tokens")
    {
        obj.insert("max_completion_tokens".to_string(), max_tok);
    }
    if profile.disallows_temperature_when_thinking
        && let Some(obj) = body.as_object_mut()
    {
        obj.remove("temperature");
    }
}

pub(super) fn apply_anthropic_thinking(body: &mut Value, provider: &ResolvedProvider) {
    match provider.provider.thinking_effort {
        ThinkingEffort::Auto => {}
        ThinkingEffort::Off => {
            body["thinking"] = json!({ "type": "disabled" });
        }
        ThinkingEffort::Low | ThinkingEffort::Medium | ThinkingEffort::High => {
            let budget: u32 = match provider.provider.thinking_effort {
                ThinkingEffort::Low => 2048,
                ThinkingEffort::Medium => 8192,
                ThinkingEffort::High => 16384,
                _ => unreachable!(),
            };
            body["thinking"] = json!({
                "type": "enabled",
                "budget_tokens": budget,
            });
            let min_max_tokens = budget.saturating_add(2048);
            // 以请求体实际值为准：采样覆盖可能小于供应商配置的 max_tokens
            if body["max_tokens"].as_u64().unwrap_or(0) < u64::from(min_max_tokens) {
                body["max_tokens"] = json!(min_max_tokens);
            }
            if let Some(obj) = body.as_object_mut() {
                obj.remove("temperature");
            }
        }
    }
}

pub(super) fn apply_gemini_thinking(generation_config: &mut Value, provider: &ResolvedProvider) {
    let effort = provider.provider.thinking_effort;
    if effort == ThinkingEffort::Auto {
        return;
    }
    let profile = resolve_model_profile(
        &active_catalog(),
        provider.provider.protocol,
        &provider.provider.base_url,
        &provider.provider.model_name,
    );
    let model_lower = provider.provider.model_name.to_ascii_lowercase();
    if profile.thinking_adapter == "gemini_level" {
        let level = match effort {
            ThinkingEffort::Off => {
                if model_lower.contains("pro") {
                    "LOW"
                } else {
                    "MINIMAL"
                }
            }
            ThinkingEffort::Low => "LOW",
            ThinkingEffort::Medium => "MEDIUM",
            ThinkingEffort::High => "HIGH",
            ThinkingEffort::Auto => unreachable!(),
        };
        generation_config["thinkingConfig"] = json!({ "thinkingLevel": level });
    } else {
        let budget = match effort {
            ThinkingEffort::Off => 0,
            ThinkingEffort::Low => 2048,
            ThinkingEffort::Medium => 8192,
            ThinkingEffort::High => 24576,
            ThinkingEffort::Auto => unreachable!(),
        };
        generation_config["thinkingConfig"] = json!({ "thinkingBudget": budget });
    }
}

pub(super) fn apply_ollama_thinking(body: &mut Value, provider: &ResolvedProvider) {
    match provider.provider.thinking_effort {
        ThinkingEffort::Auto => {}
        ThinkingEffort::Off => {
            body["think"] = Value::Bool(false);
        }
        ThinkingEffort::Low | ThinkingEffort::Medium | ThinkingEffort::High => {
            body["think"] = Value::Bool(true);
        }
    }
}

pub(super) fn is_incompatible_param_400(error_text: &str) -> bool {
    let lower = error_text.to_ascii_lowercase();
    let param_hit = [
        "reasoning_effort",
        "reasoning",
        "thinking",
        "enable_thinking",
        "thinking_budget",
        "thinkingconfig",
        "thinkinglevel",
        "thinkingbudget",
        "max_completion_tokens",
        "\"think\"",
        "'think'",
        "think ",
        "temperature",
        "max_tokens",
        "stream_options",
        "top_k",
        "min_p",
        "repetition_penalty",
    ]
    .iter()
    .any(|k| lower.contains(k));
    if !param_hit {
        return false;
    }
    [
        "unknown",
        "unrecognized",
        "unsupported",
        "not supported",
        "invalid parameter",
        "extra inputs",
        "unexpected",
        "not allowed",
        "cannot be set",
        "does not support",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

pub(super) fn strip_incompatible_params(
    protocol: ModelProtocol,
    body: &mut Value,
    error_text: &str,
) -> bool {
    let lower = error_text.to_ascii_lowercase();
    let mut changed = false;

    if let Some(obj) = body.as_object_mut() {
        for key in [
            "reasoning_effort",
            "reasoning",
            "thinking",
            "enable_thinking",
            "thinking_budget",
            "think",
        ] {
            if obj.remove(key).is_some() {
                changed = true;
            }
        }
        if lower.contains("stream_options") && obj.remove("stream_options").is_some() {
            changed = true;
        }
        if lower.contains("temperature") && obj.remove("temperature").is_some() {
            changed = true;
        }
        // 这三项是非 OpenAI 标准的扩展采样参数，严格网关会逐个报错，命中任一即一并剥离
        const EXTENDED_SAMPLING: [&str; 3] = ["top_k", "min_p", "repetition_penalty"];
        if EXTENDED_SAMPLING.iter().any(|k| lower.contains(k)) {
            for key in EXTENDED_SAMPLING {
                changed |= obj.remove(key).is_some();
            }
        }
        if protocol == ModelProtocol::OpenAiCompat {
            if lower.contains("max_tokens")
                && lower.contains("max_completion_tokens")
                && let Some(val) = obj.remove("max_tokens")
            {
                obj.insert("max_completion_tokens".to_string(), val);
                changed = true;
            } else if let Some(val) = obj.remove("max_completion_tokens") {
                obj.insert("max_tokens".to_string(), val);
                changed = true;
            }
        }
    }

    if protocol == ModelProtocol::Gemini
        && let Some(gc) = body.get_mut("generationConfig").and_then(Value::as_object_mut)
        && gc.remove("thinkingConfig").is_some()
    {
        changed = true;
    }

    changed
}
