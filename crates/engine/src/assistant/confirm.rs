//! 工具执行状态分类、强制确认名单、权限策略计算、参数校验与界面上下文脱敏

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tieba_prime_domain::{AssistantPermissionDomain, AssistantPermissions, PermissionPolicy};

use super::tool_labels::tool_label_zh;
use super::{AssistantToolSpec, ToolExecutionResult};

/// 单次工具执行的真实结果分类（区分全成、部分成功、全败）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolExecutionStatus {
    Succeeded,
    Partial,
    Failed,
}

impl ToolExecutionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Partial => "partial",
            Self::Failed => "failed",
        }
    }

    pub fn is_ok(self) -> bool {
        matches!(self, Self::Succeeded)
    }
}

/// 根据工具返回 JSON 准确判定全成 / 部分成功 / 全败，避免零成功仍上报成功
pub fn classify_tool_execution(result: &ToolExecutionResult) -> ToolExecutionStatus {
    let output = &result.output;
    if let Some(arr) = output.as_array() {
        return classify_ok_items(arr);
    }
    if let Some(obj) = output.as_object() {
        if let Some(ok_bool) = obj.get("ok").and_then(Value::as_bool)
            && !ok_bool
        {
            return ToolExecutionStatus::Failed;
        }
        if let Some(status) = obj.get("status").and_then(Value::as_str) {
            match status.to_ascii_lowercase().as_str() {
                "failed" | "error" => return ToolExecutionStatus::Failed,
                "partial" | "partial_success" => return ToolExecutionStatus::Partial,
                _ => {}
            }
        }
        if let Some(results) = obj.get("results").and_then(Value::as_array) {
            return classify_ok_items(results);
        }
        if let (Some(ok_count), Some(total)) = (
            obj.get("ok_count").and_then(Value::as_u64),
            obj.get("total").and_then(Value::as_u64),
        ) {
            if total == 0 || ok_count == 0 {
                return ToolExecutionStatus::Failed;
            }
            if ok_count < total {
                return ToolExecutionStatus::Partial;
            }
            return ToolExecutionStatus::Succeeded;
        }
        if let (Some(succeeded), Some(failed)) = (
            obj.get("succeeded").and_then(Value::as_u64),
            obj.get("failed").and_then(Value::as_u64),
        ) {
            if failed == 0 {
                return if succeeded == 0 {
                    ToolExecutionStatus::Failed
                } else {
                    ToolExecutionStatus::Succeeded
                };
            }
            return if succeeded > 0 {
                ToolExecutionStatus::Partial
            } else {
                ToolExecutionStatus::Failed
            };
        }
    }
    ToolExecutionStatus::Succeeded
}

fn classify_ok_items(items: &[Value]) -> ToolExecutionStatus {
    if items.is_empty() {
        // 空列表（例如「待审箱共 0 条记录」）是正常的只读查询结果，绝不应误标为失败。
        return ToolExecutionStatus::Succeeded;
    }
    let mut has_ok_flag = false;
    let mut ok_count = 0usize;
    let mut fail_count = 0usize;
    for item in items {
        if let Some(ok) = item.get("ok").and_then(Value::as_bool) {
            has_ok_flag = true;
            if ok {
                ok_count += 1;
            } else {
                fail_count += 1;
            }
        }
    }
    if !has_ok_flag {
        return ToolExecutionStatus::Succeeded;
    }
    if fail_count == 0 {
        ToolExecutionStatus::Succeeded
    } else if ok_count > 0 {
        ToolExecutionStatus::Partial
    } else {
        ToolExecutionStatus::Failed
    }
}

/// 在引擎层统一计算实际生效权限，确保只读总闸覆盖 `LocalAnnotation` 在内的全部写操作域
/// 高风险批量写操作无论权限域设置如何，一律强制弹出操作确认卡。
pub fn requires_forced_confirm(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "purge_user_execute"
            | "unfollow_forums_execute"
            | "self_posts_delete"
            | "create_thread_bump"
            | "update_thread_bump"
            | "run_thread_bump_now"
            | "save_forum_analysis_profile"
            | "analyze_user_history_deep"
            | "send_private_message"
            | "create_thread"
            | "reply_thread"
            | "delete_thread"
            | "delete_post"
            | "block_user"
            | "unblock_user"
            | "manage_forum_blacklist"
            | "execute_blacklist_sync"
            | "process_review_item"
            | "handle_appeal"
            | "create_batch_ban"
            | "create_loop_ban"
            | "create_batch_loop_ban"
            | "pause_loop_ban"
            | "resume_loop_ban"
            | "delete_loop_ban"
            | "set_thread_good"
            | "set_thread_top"
            | "recover_recycle_bin"
            | "retry_batch_job"
            | "sign_all_forums"
            | "sign_single_forum"
            | "toggle_agree"
            | "toggle_follow_forum"
            | "toggle_follow_user"
    )
}

pub fn effective_policy_for_tool(
    permissions: &AssistantPermissions,
    domain: AssistantPermissionDomain,
    tool_name: &str,
) -> PermissionPolicy {
    let base = effective_policy(permissions, domain);
    if requires_forced_confirm(tool_name) && base == PermissionPolicy::Direct {
        return PermissionPolicy::Confirm;
    }
    base
}

pub fn effective_policy(
    permissions: &AssistantPermissions,
    domain: AssistantPermissionDomain,
) -> PermissionPolicy {
    if permissions.read_only_lock
        && !matches!(
            domain,
            AssistantPermissionDomain::BrowseRead | AssistantPermissionDomain::EmbeddedBrowser
        )
    {
        return PermissionPolicy::Disabled;
    }
    permissions.policy_for(domain)
}

/// 按工具声明 Schema 严格校验调用参数：拒绝未声明字段、缺失必填项、空必填数组/字符串与类型错误
pub fn validate_tool_arguments(spec: &AssistantToolSpec, args: &Value) -> Result<(), String> {
    let label = tool_label_zh(&spec.name).unwrap_or("当前操作");
    let Some(obj) = args.as_object() else {
        return Err(format!("「{label}」参数格式不正确，请重试"));
    };
    let props = spec.parameters.get("properties").and_then(Value::as_object);
    if let Some(props_map) = props {
        for key in obj.keys() {
            if !props_map.contains_key(key) {
                return Err(format!(
                    "「{label}」参数不完整或不受支持，请检查输入参数"
                ));
            }
        }
    } else if !obj.is_empty() {
        return Err(format!("「{label}」不需要额外参数"));
    }

    if let Some(required) = spec.parameters.get("required").and_then(Value::as_array) {
        for req_key in required.iter().filter_map(Value::as_str) {
            match obj.get(req_key) {
                None | Some(Value::Null) => {
                    return Err(format!("「{label}」缺少必要参数，请补充后重试"));
                }
                Some(Value::String(s)) if s.trim().is_empty() => {
                    return Err(format!("「{label}」必要参数不能为空"));
                }
                Some(Value::Array(arr)) if arr.is_empty() => {
                    return Err(format!("「{label}」必要列表参数不能为空"));
                }
                _ => {}
            }
        }
    }

    if let Some(props_map) = props {
        for (key, value) in obj {
            if value.is_null() {
                continue;
            }
            let Some(schema) = props_map.get(key) else {
                continue;
            };
            let Some(expected_type) = schema.get("type").and_then(Value::as_str) else {
                continue;
            };
            let valid = match expected_type {
                "integer" => value.is_i64() || value.is_u64(),
                "number" => value.is_number(),
                "string" => value.is_string(),
                "boolean" => value.is_boolean(),
                "array" => value.is_array(),
                "object" => value.is_object(),
                _ => true,
            };
            if !valid {
                return Err(format!("「{label}」参数类型不正确，请检查后重试"));
            }
            if expected_type == "array"
                && let (Some(arr), Some(item_type)) = (
                    value.as_array(),
                    schema
                        .get("items")
                        .and_then(|it| it.get("type"))
                        .and_then(Value::as_str),
                )
            {
                let allow_string_or_object_targets = key == "targets"
                    && matches!(spec.name.as_str(), "create_batch_loop_ban" | "create_batch_ban");
                let items_ok = if allow_string_or_object_targets {
                    arr.iter().all(|item| match item {
                        Value::String(s) => !s.trim().is_empty(),
                        Value::Object(map) => map
                            .get("target")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.trim().is_empty()),
                        _ => false,
                    })
                } else {
                    arr.iter().all(|item| match item_type {
                        "integer" => item.is_i64() || item.is_u64(),
                        "number" => item.is_number(),
                        "string" => item.is_string(),
                        "boolean" => item.is_boolean(),
                        "object" => item.is_object(),
                        _ => true,
                    })
                };
                if !items_ok {
                    return Err(format!("「{label}」列表参数格式不正确，请检查后重试"));
                }
            }
        }
    }

    match spec.name.as_str() {
        "harvest_forum_candidates" => {
            let has_name = obj
                .get("forum_name")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().trim_end_matches('吧').trim().is_empty());
            let has_fid = obj.get("fid").and_then(Value::as_i64).is_some_and(|n| n > 0);
            if !has_name && !has_fid {
                return Err(format!("「{label}」请提供贴吧名称或贴吧编号"));
            }
            if let Some(p) = obj.get("pages").and_then(Value::as_i64)
                && !(1..=5).contains(&p)
            {
                return Err(format!("「{label}」采集页数必须在 1 至 5 页之间"));
            }
            if let Some(t) = obj.get("max_threads").and_then(Value::as_i64)
                && !(0..=15).contains(&t)
            {
                return Err(format!("「{label}」深入抓取帖数必须在 0 至 15 之间"));
            }
            if let Some(u) = obj.get("max_users").and_then(Value::as_i64)
                && !(1..=50).contains(&u)
            {
                return Err(format!("「{label}」返回候选人数必须在 1 至 50 之间"));
            }
            if let Some(s) = obj.get("sample_posts_per_user").and_then(Value::as_i64)
                && !(0..=10).contains(&s)
            {
                return Err(format!("「{label}」单人跨吧样本数必须在 0 至 10 之间"));
            }
        }
        "create_loop_ban" => {
            if obj.get("fid").and_then(Value::as_i64).unwrap_or(0) <= 0 {
                return Err(format!("「{label}」缺少有效的管辖吧编号"));
            }
            if let Some(day) = obj.get("day").and_then(Value::as_i64)
                && !(1..=90).contains(&day)
            {
                return Err(format!("「{label}」封禁天数必须在 1 至 90 天之间"));
            }
            if let Some(h) = obj.get("interval_hours").and_then(Value::as_i64)
                && !(1..=8760).contains(&h)
            {
                return Err(format!("「{label}」续封间隔小时数必须在 1 至 8760 之间"));
            }
            if let Some(r) = obj.get("total_rounds").and_then(Value::as_i64)
                && !(1..=1000).contains(&r)
            {
                return Err(format!("「{label}」循环次数必须在 1 至 1000 之间"));
            }
        }
        "create_batch_loop_ban" => {
            if obj.get("fid").and_then(Value::as_i64).unwrap_or(0) <= 0 {
                return Err(format!("「{label}」缺少有效的管辖吧编号"));
            }
            if let Some(arr) = obj.get("targets").and_then(Value::as_array)
                && !(1..=100).contains(&arr.len())
            {
                return Err(format!("「{label}」目标用户数必须在 1 至 100 人之间"));
            }
            if let Some(day) = obj.get("day").and_then(Value::as_i64)
                && !(1..=90).contains(&day)
            {
                return Err(format!("「{label}」封禁天数必须在 1 至 90 天之间"));
            }
            if let Some(h) = obj.get("interval_hours").and_then(Value::as_i64)
                && !(1..=8760).contains(&h)
            {
                return Err(format!("「{label}」续封间隔小时数必须在 1 至 8760 之间"));
            }
            if let Some(r) = obj.get("total_rounds").and_then(Value::as_i64)
                && !(1..=1000).contains(&r)
            {
                return Err(format!("「{label}」循环次数必须在 1 至 1000 之间"));
            }
        }
        "create_batch_ban" => {
            if obj.get("fid").and_then(Value::as_i64).unwrap_or(0) <= 0 {
                return Err(format!("「{label}」缺少有效的管辖吧编号"));
            }
            if let Some(arr) = obj.get("targets").and_then(Value::as_array)
                && !(1..=100).contains(&arr.len())
            {
                return Err(format!("「{label}」目标用户数必须在 1 至 100 人之间"));
            }
            if let Some(day) = obj.get("day").and_then(Value::as_i64)
                && !(1..=90).contains(&day)
            {
                return Err(format!("「{label}」封禁天数必须在 1 至 90 天之间"));
            }
            if let Some(h) = obj.get("interval_hours").and_then(Value::as_i64)
                && !(1..=8760).contains(&h)
            {
                return Err(format!("「{label}」续封间隔小时数必须在 1 至 8760 之间"));
            }
            if let Some(r) = obj.get("total_rounds").and_then(Value::as_i64)
                && !(1..=1000).contains(&r)
            {
                return Err(format!("「{label}」循环次数必须在 1 至 1000 之间"));
            }
        }
        "create_thread_bump" => {
            if obj.get("fid").and_then(Value::as_i64).unwrap_or(0) <= 0 {
                return Err(format!("「{label}」缺少有效的管辖吧编号"));
            }
            if obj.get("tid").and_then(Value::as_i64).unwrap_or(0) <= 0 {
                return Err(format!("「{label}」缺少有效的帖子编号"));
            }
            if let Some(h) = obj.get("interval_hours").and_then(Value::as_i64)
                && !(1..=8760).contains(&h)
            {
                return Err(format!("「{label}」顶帖间隔小时数必须在 1 至 8760 之间"));
            }
            if let Some(r) = obj.get("max_rounds").and_then(Value::as_i64)
                && !(1..=1000).contains(&r)
            {
                return Err(format!("「{label}」最大顶帖轮次必须在 1 至 1000 之间"));
            }
        }
        _ => {}
    }

    Ok(())
}

/// 剥离 URL 查询参数与片段，防止凭证或敏感参数进入模型上下文
pub fn strip_url_query_and_fragment(raw: &str) -> String {
    let trimmed = raw.trim();
    let end = trimmed.find(['?', '#']).unwrap_or(trimmed.len());
    trimmed[..end].to_string()
}

/// 按当前权限过滤界面上下文：未开放「内嵌网页直接读取」时彻底剔除网页标题/URL/摘要，
/// 允许时仍自动移除 URL 查询参数与片段；**无论权限如何**，始终递归脱敏任何凭据/Cookie/Token/密码字段与敏感值模式。
pub fn sanitize_ui_context(ctx: &Value, permissions: &AssistantPermissions) -> Option<Value> {
    let allow_embedded =
        effective_policy(permissions, AssistantPermissionDomain::EmbeddedBrowser)
            == PermissionPolicy::Direct;

    const EMBEDDED_KEYS: &[&str] = &[
        "embedded_url",
        "embedded_title",
        "embedded_summary",
        "embedded_page",
        "page_url",
        "page_title",
        "page_summary",
        "browser",
        "webview",
        "selected_browser_text",
    ];
    const URL_KEYS: &[&str] = &["url", "embedded_url", "page_url", "href"];

    fn is_sensitive_key(k: &str) -> bool {
        let lower = k.to_ascii_lowercase();
        let compact = lower.replace(['-', '_'], "");
        matches!(
            compact.as_str(),
            "bduss"
                | "stoken"
                | "cookie"
                | "cookies"
                | "setcookie"
                | "authorization"
                | "auth"
                | "authtoken"
                | "token"
                | "accesstoken"
                | "refreshtoken"
                | "idtoken"
                | "localtoken"
                | "sessiontoken"
                | "sessionid"
                | "csrf"
                | "csrftoken"
                | "xsrftoken"
                | "apikey"
                | "xapikey"
                | "secret"
                | "secretkey"
                | "clientsecret"
                | "masterkey"
                | "privatekey"
                | "password"
                | "passwd"
                | "pwd"
                | "credential"
                | "credentials"
                | "tbs"
                | "ptoken"
        ) || lower.contains("cookie")
            || lower.contains("bduss")
            || lower.contains("stoken")
            || lower.contains("token")
            || lower.contains("password")
            || lower.contains("secret")
            || lower.contains("api_key")
            || lower.contains("api-key")
            || lower.contains("authorization")
    }

    fn scrub_value(val: &Value, is_url_key: bool) -> Value {
        match val {
            Value::String(s) => {
                let cleaned = if is_url_key {
                    strip_url_query_and_fragment(s)
                } else {
                    s.clone()
                };
                Value::String(crate::llm::redact_outbound_secrets(&cleaned))
            }
            Value::Array(arr) => Value::Array(arr.iter().map(|v| scrub_value(v, false)).collect()),
            Value::Object(map) => {
                let mut m = serde_json::Map::new();
                for (k, v) in map {
                    if is_sensitive_key(k) {
                        continue;
                    }
                    let url_k = URL_KEYS.iter().any(|uk| k.eq_ignore_ascii_case(uk));
                    m.insert(k.clone(), scrub_value(v, url_k));
                }
                Value::Object(m)
            }
            other => other.clone(),
        }
    }

    let Some(obj) = ctx.as_object() else {
        return Some(scrub_value(ctx, false));
    };
    let mut out = serde_json::Map::new();
    for (k, v) in obj {
        if is_sensitive_key(k) {
            continue;
        }
        let lower = k.to_ascii_lowercase();
        let is_embedded = EMBEDDED_KEYS.iter().any(|ek| lower == *ek);
        if is_embedded && !allow_embedded {
            continue;
        }
        let is_url = URL_KEYS.iter().any(|uk| lower == *uk);
        if is_url && !allow_embedded {
            continue;
        }
        out.insert(k.clone(), scrub_value(v, is_url));
    }
    if out.is_empty() {
        None
    } else {
        Some(Value::Object(out))
    }
}

