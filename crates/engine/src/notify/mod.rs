//! 11 渠道多路通知分发器、免打扰时段判断、签名计算与短时聚合防轰炸

mod email;
mod im_channels;
mod ssrf;
mod webhook;

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tieba_prime_domain::{
    NotificationChannel, NotificationChannelType, NotificationEventType, NotificationRoute,
};

use crate::EngineError;

#[cfg(test)]
pub(crate) use email::redact_smtp_error_text;
pub use im_channels::{build_channel_request, sign_dingtalk, sign_feishu};
pub use ssrf::validate_notification_channel_config;
pub use webhook::{NotificationAggregator, is_in_quiet_hours};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationPayload {
    pub event_type: NotificationEventType,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub body: String,
    pub deep_link: Option<Value>,
    pub review_item_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// 运行时已解密的通知渠道配置（`Debug` 输出自动隐藏所有密钥与带令牌地址）
#[derive(Clone)]
pub struct ResolvedNotificationChannel {
    pub channel: NotificationChannel,
    pub webhook_url: Option<String>,
    pub secret: Option<String>,
    pub bot_token: Option<String>,
    pub target_id: Option<String>,
    pub send_key: Option<String>,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<u16>,
    pub smtp_username: Option<String>,
    pub smtp_password: Option<String>,
    pub smtp_from: Option<String>,
    pub smtp_to: Option<String>,
    pub extra_headers: Vec<(String, String)>,
}

impl std::fmt::Debug for ResolvedNotificationChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedNotificationChannel")
            .field("channel", &self.channel)
            .field("webhook_url", &self.webhook_url.as_deref().map(|_| "[REDACTED]"))
            .field("secret", &self.secret.as_deref().map(|_| "[REDACTED]"))
            .field("bot_token", &self.bot_token.as_deref().map(|_| "[REDACTED]"))
            .field("target_id", &self.target_id)
            .field("send_key", &self.send_key.as_deref().map(|_| "[REDACTED]"))
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .field("smtp_username", &self.smtp_username)
            .field("smtp_password", &self.smtp_password.as_deref().map(|_| "[REDACTED]"))
            .field("smtp_from", &self.smtp_from)
            .field("smtp_to", &self.smtp_to)
            .field("extra_headers_count", &self.extra_headers.len())
            .finish()
    }
}

impl ResolvedNotificationChannel {
    pub fn from_channel(channel: NotificationChannel) -> Self {
        let cfg = &channel.config;
        let get_str = |k: &str| cfg.get(k).and_then(Value::as_str).map(ToString::to_string);
        Self {
            webhook_url: get_str("webhook_url").or_else(|| get_str("server")),
            secret: get_str("secret"),
            bot_token: get_str("bot_token").or_else(|| get_str("token")),
            target_id: get_str("target_id")
                .or_else(|| get_str("chat_id"))
                .or_else(|| get_str("device_key")),
            send_key: get_str("send_key"),
            smtp_host: get_str("smtp_host"),
            smtp_port: cfg.get("smtp_port").and_then(Value::as_u64).map(|p| p as u16),
            smtp_username: get_str("smtp_username"),
            smtp_password: get_str("smtp_password"),
            smtp_from: get_str("smtp_from"),
            smtp_to: get_str("smtp_to"),
            extra_headers: Vec::new(),
            channel,
        }
    }
}

/// 待发送的 HTTP 请求描述（便于离线单元测试核验 URL、请求头、签名与 JSON 负载）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub json_body: Value,
}

#[derive(Debug, Clone, Default)]
pub struct DispatchReport {
    pub sent: usize,
    pub aggregated: usize,
    pub skipped_quiet_or_unmatched: usize,
    pub errors: Vec<String>,
}

#[async_trait]
pub trait NotificationTransport: Send + Sync {
    async fn send_http(&self, req: OutboundRequest) -> Result<(), EngineError>;
    async fn send_desktop(
        &self,
        channel: &ResolvedNotificationChannel,
        payload: &NotificationPayload,
    ) -> Result<(), EngineError>;
    async fn send_smtp(
        &self,
        channel: &ResolvedNotificationChannel,
        payload: &NotificationPayload,
    ) -> Result<(), EngineError>;
}

/// 默认通知传输实现（HTTP 基于 `reqwest` + `rustls` 并固定已校验 DNS、禁用重定向与代理，邮件基于 `lettre` + `rustls`）
#[derive(Clone)]
pub struct DefaultNotificationTransport {
    desktop_sink: Option<Arc<dyn Fn(NotificationPayload) + Send + Sync>>,
    #[cfg(test)]
    allow_loopback_for_test: bool,
}

impl Default for DefaultNotificationTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl DefaultNotificationTransport {
    pub fn new() -> Self {
        Self {
            desktop_sink: None,
            #[cfg(test)]
            allow_loopback_for_test: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn new_for_loopback_test() -> Self {
        Self {
            desktop_sink: None,
            allow_loopback_for_test: true,
        }
    }

    pub fn with_desktop_sink(
        mut self,
        sink: Arc<dyn Fn(NotificationPayload) + Send + Sync>,
    ) -> Self {
        self.desktop_sink = Some(sink);
        self
    }

    fn allows_loopback_for_test(&self) -> bool {
        #[cfg(test)]
        {
            self.allow_loopback_for_test
        }
        #[cfg(not(test))]
        {
            false
        }
    }
}

#[async_trait]
impl NotificationTransport for DefaultNotificationTransport {
    async fn send_http(&self, req: OutboundRequest) -> Result<(), EngineError> {
        webhook::send_http_request(req, self.allows_loopback_for_test()).await
    }

    async fn send_desktop(
        &self,
        _channel: &ResolvedNotificationChannel,
        payload: &NotificationPayload,
    ) -> Result<(), EngineError> {
        if let Some(sink) = &self.desktop_sink {
            sink(payload.clone());
        } else {
            tracing::info!(title = %payload.title, "桌面提醒（未挂载前端回调）");
        }
        Ok(())
    }

    async fn send_smtp(
        &self,
        channel: &ResolvedNotificationChannel,
        payload: &NotificationPayload,
    ) -> Result<(), EngineError> {
        email::send_smtp_email(channel, payload).await
    }
}

/// 通知路由与分发引擎
pub struct NotificationDispatcher {
    transport: Arc<dyn NotificationTransport>,
    aggregator: NotificationAggregator,
}

impl NotificationDispatcher {
    pub fn new(transport: Arc<dyn NotificationTransport>) -> Self {
        Self {
            transport,
            aggregator: NotificationAggregator::new(),
        }
    }

    pub fn aggregator(&self) -> &NotificationAggregator {
        &self.aggregator
    }

    pub fn route_matches(
        route: &NotificationRoute,
        payload: &NotificationPayload,
        now_hhmm: &str,
    ) -> bool {
        if !route.enabled {
            return false;
        }
        if !route.event_types.is_empty() && !route.event_types.contains(&payload.event_type) {
            return false;
        }
        if !route.forum_fids.is_empty() && !route.forum_fids.contains(&payload.fid) {
            return false;
        }
        if is_in_quiet_hours(
            now_hhmm,
            route.quiet_hours_start.as_deref(),
            route.quiet_hours_end.as_deref(),
        ) {
            return false;
        }
        true
    }

    pub async fn dispatch(
        &self,
        payload: &NotificationPayload,
        routes: &[NotificationRoute],
        channels: &[ResolvedNotificationChannel],
        now_hhmm: &str,
    ) -> DispatchReport {
        let mut report = DispatchReport::default();
        let ch_map: HashMap<&str, &ResolvedNotificationChannel> = channels
            .iter()
            .filter(|c| c.channel.enabled)
            .map(|c| (c.channel.id.as_str(), c))
            .collect();

        for route in routes {
            if !Self::route_matches(route, payload, now_hhmm) {
                report.skipped_quiet_or_unmatched += 1;
                continue;
            }
            for ch_id in &route.channel_ids {
                let Some(ch) = ch_map.get(ch_id.as_str()) else {
                    continue;
                };
                if route.aggregate_window_secs > 0 {
                    self.aggregator
                        .push(&route.id, ch_id, payload.clone());
                    report.aggregated += 1;
                } else {
                    match self.send_to_channel(ch, payload).await {
                        Ok(()) => report.sent += 1,
                        Err(err) => report.errors.push(err.to_string()),
                    }
                }
            }
        }

        report
    }

    pub async fn flush_aggregated(
        &self,
        channels: &[ResolvedNotificationChannel],
        now: DateTime<Utc>,
    ) -> DispatchReport {
        let mut report = DispatchReport::default();
        let ch_map: HashMap<&str, &ResolvedNotificationChannel> = channels
            .iter()
            .filter(|c| c.channel.enabled)
            .map(|c| (c.channel.id.as_str(), c))
            .collect();

        for (route_id, ch_id, payload, retry_count) in self.aggregator.flush_all_with_retries(now) {
            let Some(ch) = ch_map.get(ch_id.as_str()) else {
                continue;
            };
            match self.send_to_channel(ch, &payload).await {
                Ok(()) => report.sent += 1,
                Err(err) => {
                    report.errors.push(err.to_string());
                    let _ = self.aggregator.requeue_failed(
                        &route_id,
                        &ch_id,
                        payload,
                        retry_count.saturating_add(1),
                        3,
                    );
                }
            }
        }
        report
    }

    /// 供后台调度器定期调用：冲刷到期聚合窗口并派发，失败条目按有界次数保留重试
    pub async fn flush_ready_and_dispatch(
        &self,
        channels: &[ResolvedNotificationChannel],
        route_windows: &HashMap<String, u32>,
        now: DateTime<Utc>,
    ) -> DispatchReport {
        let mut report = DispatchReport::default();
        let ch_map: HashMap<&str, &ResolvedNotificationChannel> = channels
            .iter()
            .filter(|c| c.channel.enabled)
            .map(|c| (c.channel.id.as_str(), c))
            .collect();

        for (route_id, ch_id, payload, retry_count) in
            self.aggregator.flush_ready_with_retries(route_windows, now)
        {
            let Some(ch) = ch_map.get(ch_id.as_str()) else {
                report.errors.push(format!("找不到可用渠道 {ch_id}"));
                continue;
            };
            match self.send_to_channel(ch, &payload).await {
                Ok(()) => report.sent += 1,
                Err(err) => {
                    report.errors.push(err.to_string());
                    let _ = self.aggregator.requeue_failed(
                        &route_id,
                        &ch_id,
                        payload,
                        retry_count.saturating_add(1),
                        3,
                    );
                }
            }
        }
        report
    }

    pub async fn send_to_channel(
        &self,
        ch: &ResolvedNotificationChannel,
        payload: &NotificationPayload,
    ) -> Result<(), EngineError> {
        match ch.channel.channel_type {
            NotificationChannelType::DesktopNative => self.transport.send_desktop(ch, payload).await,
            NotificationChannelType::SmtpEmail => self.transport.send_smtp(ch, payload).await,
            _ => {
                let req = build_channel_request(ch, payload, Utc::now().timestamp())?;
                self.transport.send_http(req).await
            }
        }
    }

    pub async fn send_test(&self, ch: &ResolvedNotificationChannel) -> Result<(), EngineError> {
        let payload = NotificationPayload {
            event_type: NotificationEventType::InterestRadarHit,
            fid: 0,
            fname: "贴吧 Prime".to_string(),
            title: "通知渠道连通性测试".to_string(),
            body: format!("渠道「{}」配置正常，后续提醒将通过此渠道送达。", ch.channel.name),
            deep_link: None,
            review_item_id: None,
            created_at: Utc::now(),
        };
        self.send_to_channel(ch, &payload).await
    }
}

#[cfg(test)]
mod tests;
