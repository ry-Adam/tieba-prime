use anyhow::{Result, anyhow};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::Row;
use tieba_prime_domain::*;

use crate::crypto::SecretCipher;
use super::{DbBackend, Store};

#[cfg(unix)]
pub(super) fn tighten_sqlite_file_permissions(db_path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let base = db_path.as_os_str().to_string_lossy();
    for suffix in ["", "-wal", "-shm"] {
        let candidate = std::path::PathBuf::from(format!("{base}{suffix}"));
        if let Ok(meta) = std::fs::metadata(&candidate)
            && meta.is_file()
        {
            let mut perms = meta.permissions();
            if perms.mode() & 0o077 != 0 {
                perms.set_mode(0o600);
                let _ = std::fs::set_permissions(&candidate, perms);
            }
        }
    }
}

#[cfg(not(unix))]
pub(super) fn tighten_sqlite_file_permissions(_db_path: &std::path::Path) {}


pub(super) fn split_sql_statements(script: &str) -> Vec<&str> {
    script
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

pub(super) fn parse_dt(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

pub(super) fn parse_opt_dt(s: Option<String>) -> Option<DateTime<Utc>> {
    s.as_deref().and_then(|v| {
        if v.is_empty() {
            None
        } else {
            DateTime::parse_from_rfc3339(v)
                .ok()
                .map(|d| d.with_timezone(&Utc))
        }
    })
}

pub(super) fn role_to_str(role: AccountRole) -> &'static str {
    match role {
        AccountRole::Moderator => "moderator",
        AccountRole::Crawler => "crawler",
        AccountRole::Reader => "reader",
    }
}

pub(super) fn str_to_role(s: &str) -> AccountRole {
    match s {
        "crawler" => AccountRole::Crawler,
        "reader" => AccountRole::Reader,
        _ => AccountRole::Moderator,
    }
}

pub(super) fn health_to_str(h: AccountHealth) -> &'static str {
    match h {
        AccountHealth::Active => "active",
        AccountHealth::Expired => "expired",
        AccountHealth::RateLimited => "rate_limited",
        AccountHealth::Unknown => "unknown",
    }
}

pub(super) fn str_to_health(s: &str) -> AccountHealth {
    match s {
        "active" => AccountHealth::Active,
        "expired" => AccountHealth::Expired,
        "rate_limited" => AccountHealth::RateLimited,
        _ => AccountHealth::Unknown,
    }
}

pub(super) fn bawu_to_str(r: BawuRole) -> &'static str {
    match r {
        BawuRole::None => "none",
        BawuRole::Admin => "admin",
        BawuRole::Manager => "manager",
        BawuRole::Assistant => "assistant",
    }
}

pub(super) fn str_to_bawu(s: &str) -> BawuRole {
    match s {
        "admin" => BawuRole::Admin,
        "manager" => BawuRole::Manager,
        "assistant" => BawuRole::Assistant,
        _ => BawuRole::None,
    }
}

pub(super) fn batch_status_to_str(s: BatchJobStatus) -> &'static str {
    match s {
        BatchJobStatus::Pending => "pending",
        BatchJobStatus::Running => "running",
        BatchJobStatus::Completed => "completed",
        BatchJobStatus::PartialFailed => "partial_failed",
        BatchJobStatus::Cancelled => "cancelled",
    }
}

pub(super) fn str_to_batch_status(s: &str) -> BatchJobStatus {
    match s {
        "running" => BatchJobStatus::Running,
        "completed" => BatchJobStatus::Completed,
        "partial_failed" => BatchJobStatus::PartialFailed,
        "cancelled" => BatchJobStatus::Cancelled,
        _ => BatchJobStatus::Pending,
    }
}

/// 跨对话关键词召回命中片段
#[derive(Debug, Clone, serde::Serialize)]
pub struct AssistantMessageSearchHit {
    pub session_id: String,
    pub session_title: String,
    pub role: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

/// 从首条用户消息生成简洁中文对话标题（截断到 24 字以内）
pub fn derive_session_title(first_message: &str) -> String {
    let collapsed = first_message
        .replace(['\r', '\n', '\t'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut s = collapsed.trim().to_string();
    for prefix in [
        "请帮我",
        "麻烦帮我",
        "能不能帮我",
        "可以帮我",
        "帮我",
        "请问一下",
        "请问",
        "麻烦你",
        "麻烦",
        "能不能",
        "能否",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            let trimmed = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '，' || c == ',');
            if !trimmed.is_empty() {
                s = trimmed.to_string();
                break;
            }
        }
    }
    let truncated: String = s.chars().take(24).collect();
    if truncated.is_empty() {
        "新对话".to_string()
    } else {
        truncated
    }
}

pub(super) fn memory_category_to_str(cat: AssistantMemoryCategory) -> &'static str {
    match cat {
        AssistantMemoryCategory::Preference => "preference",
        AssistantMemoryCategory::Identity => "identity",
        AssistantMemoryCategory::Workflow => "workflow",
        AssistantMemoryCategory::Fact => "fact",
    }
}

pub(super) fn str_to_memory_category(s: &str) -> AssistantMemoryCategory {
    match s {
        "preference" => AssistantMemoryCategory::Preference,
        "identity" => AssistantMemoryCategory::Identity,
        "workflow" => AssistantMemoryCategory::Workflow,
        _ => AssistantMemoryCategory::Fact,
    }
}

pub(super) fn loop_status_to_str(s: LoopBanStatus) -> &'static str {
    match s {
        LoopBanStatus::Active => "active",
        LoopBanStatus::Paused => "paused",
        LoopBanStatus::Completed => "completed",
        LoopBanStatus::ErrorPaused => "error_paused",
    }
}

pub(super) fn parse_dt_strict(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|e| anyhow!("时间戳格式无效 '{s}': {e}"))
}

pub(super) fn try_str_to_loop_status(s: &str) -> Result<LoopBanStatus> {
    match s {
        "active" => Ok(LoopBanStatus::Active),
        "paused" => Ok(LoopBanStatus::Paused),
        "completed" => Ok(LoopBanStatus::Completed),
        "error_paused" => Ok(LoopBanStatus::ErrorPaused),
        other => Err(anyhow!("未知的循环封禁状态：{other}")),
    }
}

pub(super) fn scope_to_str(s: RuleScope) -> &'static str {
    match s {
        RuleScope::BrowseControl => "browse_control",
        RuleScope::InterestRadar => "interest_radar",
        RuleScope::ForumPatrol => "forum_patrol",
    }
}

pub(super) fn stage_to_str(s: TextCleanerStage) -> &'static str {
    match s {
        TextCleanerStage::PreMatch => "pre_match",
        TextCleanerStage::PostModel => "post_model",
        TextCleanerStage::UserInput => "user_input",
        TextCleanerStage::AiPrompt => "ai_prompt",
        TextCleanerStage::AiDisplay => "ai_display",
    }
}

pub(super) fn thinking_effort_to_str(t: ThinkingEffort) -> &'static str {
    match t {
        ThinkingEffort::Auto => "auto",
        ThinkingEffort::Off => "off",
        ThinkingEffort::Low => "low",
        ThinkingEffort::Medium => "medium",
        ThinkingEffort::High => "high",
    }
}

pub(super) fn str_to_thinking_effort(s: &str) -> ThinkingEffort {
    match s.trim().to_ascii_lowercase().as_str() {
        "off" => ThinkingEffort::Off,
        "low" => ThinkingEffort::Low,
        "medium" => ThinkingEffort::Medium,
        "high" => ThinkingEffort::High,
        _ => ThinkingEffort::Auto,
    }
}

pub(super) fn review_status_to_str(s: ReviewItemStatus) -> &'static str {
    match s {
        ReviewItemStatus::Pending => "pending",
        ReviewItemStatus::Approved => "approved",
        ReviewItemStatus::Dismissed => "dismissed",
        ReviewItemStatus::AutoExecuted => "auto_executed",
    }
}

pub(super) fn protocol_to_str(p: ModelProtocol) -> &'static str {
    match p {
        ModelProtocol::OpenAiCompat => "open_ai_compat",
        ModelProtocol::Anthropic => "anthropic",
        ModelProtocol::Gemini => "gemini",
        ModelProtocol::Ollama => "ollama",
    }
}

pub(super) fn channel_type_to_str(c: NotificationChannelType) -> &'static str {
    match c {
        NotificationChannelType::DesktopNative => "desktop_native",
        NotificationChannelType::Feishu => "feishu",
        NotificationChannelType::Dingtalk => "dingtalk",
        NotificationChannelType::Wecom => "wecom",
        NotificationChannelType::Telegram => "telegram",
        NotificationChannelType::OneBot => "one_bot",
        NotificationChannelType::ServerChan => "server_chan",
        NotificationChannelType::PushPlus => "push_plus",
        NotificationChannelType::Bark => "bark",
        NotificationChannelType::SmtpEmail => "smtp_email",
        NotificationChannelType::CustomWebhook => "custom_webhook",
    }
}

/// 递归剥离敏感密钥字段，保证落库明文与对外返回的 `NotificationChannel.config` 仅保留脱敏摘要。
pub fn redact_channel_config(config: &Value) -> Value {
    let exact_sensitive = [
        "webhook_url",
        "webhook",
        "hook_url",
        "url",
        "server",
        "host",
        "secret",
        "signing_secret",
        "client_secret",
        "app_secret",
        "bot_token",
        "access_token",
        "refresh_token",
        "bearer_token",
        "auth_token",
        "token",
        "target_id",
        "chat_id",
        "device_key",
        "send_key",
        "push_key",
        "sckey",
        "corpid",
        "corpsecret",
        "agentid",
        "app_id",
        "app_key",
        "private_key",
        "smtp_password",
        "smtp_user",
        "smtp_username",
        "password",
        "passwd",
        "pass",
        "api_key",
        "apikey",
        "api_secret",
        "authorization",
        "proxy_authorization",
        "credential",
        "credentials",
        "cookie",
        "set_cookie",
        "session_token",
        "session_id",
        "headers",
        "extra_headers",
        "bark_url",
        "push_url",
        "gotify_url",
        "ntfy_url",
        "dingtalk_url",
        "feishu_url",
        "wecom_url",
        "telegram_url",
        "slack_url",
        "discord_url",
    ];
    match config {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let lower = k.to_lowercase();
                let is_sensitive = exact_sensitive.iter().any(|s| lower == *s)
                    || lower.contains("token")
                    || lower.contains("secret")
                    || lower.contains("password")
                    || lower.contains("passwd")
                    || lower.contains("webhook")
                    || lower.contains("hook_url")
                    || lower.contains("api_key")
                    || lower.contains("api-key")
                    || lower.contains("apikey")
                    || lower.contains("authorization")
                    || lower.contains("credential")
                    || lower.contains("private_key")
                    || lower.contains("private-key")
                    || lower.contains("send_key")
                    || lower.contains("device_key")
                    || lower.contains("push_key")
                    || lower.contains("access_key")
                    || lower.contains("secret_key")
                    || lower.contains("bearer")
                    || lower.contains("cookie")
                    || lower.contains("signature")
                    || lower.contains("oauth");
                if is_sensitive {
                    let present = match v {
                        Value::String(s) => !s.is_empty(),
                        Value::Object(o) => !o.is_empty(),
                        Value::Array(a) => !a.is_empty(),
                        _ => !v.is_null(),
                    };
                    if present {
                        out.insert(format!("has_{k}"), Value::Bool(true));
                    }
                    continue;
                }
                // 对非敏感键继续递归脱敏嵌套对象/数组，防止密钥藏在子字段中泄漏
                out.insert(k.clone(), redact_channel_config(v));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_channel_config).collect()),
        other => other.clone(),
    }
}

/// 确保对外返回给 API 的 `ModelProvider` 仅保留非敏感请求头，绝不回显解密后的敏感 header。
pub fn sanitize_provider_for_api(mut provider: ModelProvider) -> ModelProvider {
    let (public_headers, _) = crate::crypto::split_sensitive_headers(&provider.extra_headers);
    provider.extra_headers = public_headers;
    provider
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ProviderSecretsEnvelope {
    __tp_secrets: bool,
    api_key: Option<String>,
    extra_headers: Vec<(String, String)>,
}

pub(super) fn encode_provider_secrets(
    cipher: &SecretCipher,
    api_key: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<Option<String>> {
    let clean_key = api_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if clean_key.is_none() && extra_headers.is_empty() {
        return Ok(None);
    }
    if extra_headers.is_empty() {
        return cipher.encrypt_opt(clean_key.as_deref());
    }
    let env = ProviderSecretsEnvelope {
        __tp_secrets: true,
        api_key: clean_key,
        extra_headers: extra_headers.to_vec(),
    };
    let json = serde_json::to_string(&env)?;
    Ok(Some(cipher.encrypt(&json)?))
}

pub(super) fn decode_provider_secrets(
    cipher: &SecretCipher,
    enc: Option<&str>,
) -> Result<(Option<String>, Vec<crate::crypto::HeaderPair>)> {
    let Some(raw) = cipher.decrypt_opt(enc)? else {
        return Ok((None, Vec::new()));
    };
    if raw.trim_start().starts_with('{')
        && let Ok(env) = serde_json::from_str::<ProviderSecretsEnvelope>(&raw)
        && env.__tp_secrets
    {
        return Ok((env.api_key, env.extra_headers));
    }
    Ok((Some(raw), Vec::new()))
}

pub(super) fn mod_check_to_str(status: ModCheckStatus) -> &'static str {
    match status {
        ModCheckStatus::Confirmed => "confirmed",
        ModCheckStatus::Unknown => "unknown",
    }
}

pub(super) fn str_to_mod_check(raw: &str) -> ModCheckStatus {
    if raw == "confirmed" {
        ModCheckStatus::Confirmed
    } else {
        ModCheckStatus::Unknown
    }
}

pub(super) fn usage_from_row<'r, R>(row: &'r R) -> Result<DailyUsageSnapshot>
where
    R: Row,
    &'static str: sqlx::ColumnIndex<R>,
    String: sqlx::Decode<'r, R::Database> + sqlx::Type<R::Database>,
    i64: sqlx::Decode<'r, R::Database> + sqlx::Type<R::Database>,
{
    let n = |name: &'static str| -> Result<u64> {
        Ok(u64::try_from(row.try_get::<i64, _>(name)?).unwrap_or(0))
    };
    Ok(DailyUsageSnapshot {
        date: row.try_get("usage_date")?,
        used_tokens: n("used_tokens")?,
        prompt_tokens: n("prompt_tokens")?,
        cached_input_tokens: n("cached_input_tokens")?,
        cache_creation_tokens: n("cache_creation_tokens")?,
        completion_tokens: n("completion_tokens")?,
    })
}

impl Store {
    // -------------------------------------------------------------------------
    // Shared helpers
    // -------------------------------------------------------------------------

    pub(super) async fn fetch_payloads(&self, table: &str, order_by: &str) -> Result<Vec<String>> {
        let allowed_tables = [
            "rule_presets",
            "lore_entries",
            "text_cleaners",
            "review_queue",
            "notification_routes",
        ];
        if !allowed_tables.contains(&table) {
            return Err(anyhow!("非法表名：{table}"));
        }
        let sql = format!("SELECT payload_json FROM {table} ORDER BY {order_by}");
        match &self.backend {
            DbBackend::Sqlite(pool) => Ok(sqlx::query(&sql)
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| r.get("payload_json"))
                .collect()),
            DbBackend::Postgres(pool) => Ok(sqlx::query(&sql)
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| r.get("payload_json"))
                .collect()),
        }
    }

    pub(super) async fn delete_by_id(&self, table: &str, id: &str) -> Result<bool> {
        let allowed_tables = [
            "rule_presets",
            "lore_entries",
            "text_cleaners",
            "model_providers",
            "notification_channels",
            "notification_routes",
        ];
        if !allowed_tables.contains(&table) {
            return Err(anyhow!("非法表名：{table}"));
        }
        let affected = match &self.backend {
            DbBackend::Sqlite(pool) => {
                let sql = format!("DELETE FROM {table} WHERE id = ?1");
                sqlx::query(&sql)
                    .bind(id)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
            DbBackend::Postgres(pool) => {
                let sql = format!("DELETE FROM {table} WHERE id = $1");
                sqlx::query(&sql)
                    .bind(id)
                    .execute(pool)
                    .await?
                    .rows_affected()
            }
        };
        Ok(affected > 0)
    }

}
