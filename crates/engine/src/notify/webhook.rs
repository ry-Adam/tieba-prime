//! 免打扰时段判断、短时防轰炸聚合器及 HTTP/Webhook 退避发送

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use chrono::{DateTime, Utc};

use crate::EngineError;

use super::NotificationPayload;
use super::OutboundRequest;
use super::ssrf::{
    build_pinned_http_client, resolve_and_validate_addrs, strip_ip_brackets, validate_notify_url,
};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

/// 判断 `"HH:MM"` 当前时间是否落在免打扰时段内，同时支持当日（`01:00–06:00`）与跨夜（`23:00–07:30`）窗口。
pub fn is_in_quiet_hours(now_hhmm: &str, start_opt: Option<&str>, end_opt: Option<&str>) -> bool {
    let (Some(start_str), Some(end_str)) = (start_opt, end_opt) else {
        return false;
    };
    let (Some(now), Some(start), Some(end)) = (
        parse_hhmm(now_hhmm),
        parse_hhmm(start_str),
        parse_hhmm(end_str),
    ) else {
        return false;
    };
    if start == end {
        return false;
    }
    if start < end {
        now >= start && now < end
    } else {
        now >= start || now < end
    }
}

fn parse_hhmm(input: &str) -> Option<u32> {
    let (h, m) = input.trim().split_once(':')?;
    let hour: u32 = h.parse().ok()?;
    let minute: u32 = m.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(hour * 60 + minute)
}

const DEFAULT_MAX_BUCKET_ITEMS: usize = 200;
const DEFAULT_MAX_BUCKETS: usize = 512;

#[derive(Debug, Default)]
struct AggregateBucket {
    first_at: Option<DateTime<Utc>>,
    items: Vec<NotificationPayload>,
    overflow_dropped: usize,
    retry_count: u32,
}

/// 按 `(route_id, channel_id)` 对短时内到达的多条通知做有界合并防轰炸
#[derive(Debug)]
pub struct NotificationAggregator {
    buckets: Mutex<HashMap<(String, String), AggregateBucket>>,
    max_items_per_bucket: usize,
    max_buckets: usize,
}

impl Default for NotificationAggregator {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationAggregator {
    pub fn new() -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
            max_items_per_bucket: DEFAULT_MAX_BUCKET_ITEMS,
            max_buckets: DEFAULT_MAX_BUCKETS,
        }
    }

    pub fn with_limits(max_items_per_bucket: usize, max_buckets: usize) -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
            max_items_per_bucket: max_items_per_bucket.max(1),
            max_buckets: max_buckets.max(1),
        }
    }

    pub fn push(&self, route_id: &str, channel_id: &str, payload: NotificationPayload) {
        let mut map = lock_unpoisoned(&self.buckets);
        let key = (route_id.to_string(), channel_id.to_string());
        if !map.contains_key(&key)
            && map.len() >= self.max_buckets
            && let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, b)| b.first_at.unwrap_or_else(Utc::now))
                .map(|(k, _)| k.clone())
        {
            map.remove(&oldest_key);
            tracing::warn!("聚合队列已达桶数上限，已淘汰最旧待聚合桶");
        }
        let bucket = map.entry(key).or_default();
        if bucket.first_at.is_none() {
            bucket.first_at = Some(payload.created_at);
        }
        if bucket.items.len() >= self.max_items_per_bucket {
            bucket.overflow_dropped = bucket.overflow_dropped.saturating_add(1);
        } else {
            bucket.items.push(payload);
        }
    }

    /// 推送失败后重新放回队列等待下次重试（不超过 `max_retries` 次）
    pub fn requeue_failed(
        &self,
        route_id: &str,
        channel_id: &str,
        payload: NotificationPayload,
        next_retry_count: u32,
        max_retries: u32,
    ) -> bool {
        if next_retry_count > max_retries {
            return false;
        }
        let mut map = lock_unpoisoned(&self.buckets);
        let key = (route_id.to_string(), channel_id.to_string());
        let bucket = map.entry(key).or_default();
        if bucket.first_at.is_none() {
            bucket.first_at = Some(Utc::now());
        }
        bucket.retry_count = bucket.retry_count.max(next_retry_count);
        if bucket.items.len() >= self.max_items_per_bucket {
            bucket.overflow_dropped = bucket.overflow_dropped.saturating_add(1);
        } else {
            bucket.items.push(payload);
        }
        true
    }

    pub fn pending_count(&self, route_id: &str, channel_id: &str) -> usize {
        let map = lock_unpoisoned(&self.buckets);
        map.get(&(route_id.to_string(), channel_id.to_string()))
            .map(|b| b.items.len())
            .unwrap_or(0)
    }

    pub fn bucket_count(&self) -> usize {
        lock_unpoisoned(&self.buckets).len()
    }

    pub fn total_pending(&self) -> usize {
        lock_unpoisoned(&self.buckets)
            .values()
            .map(|b| b.items.len())
            .sum()
    }

    pub fn flush_key(
        &self,
        route_id: &str,
        channel_id: &str,
        now: DateTime<Utc>,
    ) -> Option<NotificationPayload> {
        let mut map = lock_unpoisoned(&self.buckets);
        let bucket = map.remove(&(route_id.to_string(), channel_id.to_string()))?;
        merge_bucket(bucket.items, bucket.overflow_dropped, now)
    }

    pub fn flush_all(&self, now: DateTime<Utc>) -> Vec<(String, String, NotificationPayload)> {
        self.flush_all_with_retries(now)
            .into_iter()
            .map(|(r, c, p, _)| (r, c, p))
            .collect()
    }

    pub fn flush_all_with_retries(
        &self,
        now: DateTime<Utc>,
    ) -> Vec<(String, String, NotificationPayload, u32)> {
        let mut map = lock_unpoisoned(&self.buckets);
        let drained = std::mem::take(&mut *map);
        drained
            .into_iter()
            .filter_map(|((r, c), bucket)| {
                let overflow = bucket.overflow_dropped;
                let retries = bucket.retry_count;
                merge_bucket(bucket.items, overflow, now).map(|p| (r, c, p, retries))
            })
            .collect()
    }

    pub fn flush_ready(
        &self,
        route_windows: &HashMap<String, u32>,
        now: DateTime<Utc>,
    ) -> Vec<(String, String, NotificationPayload)> {
        self.flush_ready_with_retries(route_windows, now)
            .into_iter()
            .map(|(r, c, p, _)| (r, c, p))
            .collect()
    }

    /// 取出已超过对应聚合窗口的待发送批次，并携带当前重试计数
    pub fn flush_ready_with_retries(
        &self,
        route_windows: &HashMap<String, u32>,
        now: DateTime<Utc>,
    ) -> Vec<(String, String, NotificationPayload, u32)> {
        let mut map = lock_unpoisoned(&self.buckets);
        let ready_keys: Vec<(String, String)> = map
            .iter()
            .filter_map(|((route_id, channel_id), bucket)| {
                let first_at = bucket.first_at?;
                let win = route_windows.get(route_id).copied().unwrap_or(0) as i64;
                if now.signed_duration_since(first_at).num_seconds() >= win {
                    Some((route_id.clone(), channel_id.clone()))
                } else {
                    None
                }
            })
            .collect();

        ready_keys
            .into_iter()
            .filter_map(|key| {
                let bucket = map.remove(&key)?;
                let overflow = bucket.overflow_dropped;
                let retries = bucket.retry_count;
                merge_bucket(bucket.items, overflow, now).map(|p| (key.0, key.1, p, retries))
            })
            .collect()
    }
}

fn merge_bucket(
    mut items: Vec<NotificationPayload>,
    overflow_dropped: usize,
    now: DateTime<Utc>,
) -> Option<NotificationPayload> {
    if items.is_empty() {
        return None;
    }
    if items.len() == 1 && overflow_dropped == 0 {
        return Some(items.remove(0));
    }

    let count = items.len();
    let total = count.saturating_add(overflow_dropped);
    let first = &items[0];
    let lines: Vec<String> = items
        .iter()
        .take(10)
        .enumerate()
        .map(|(idx, item)| format!("{}. [{}] {}", idx + 1, item.fname, item.title))
        .collect();
    let mut body = lines.join("\n");
    if count > 10 {
        body.push_str(&format!("\n……其余 {} 条请前往应用内查看", count - 10));
    }
    if overflow_dropped > 0 {
        body.push_str(&format!("\n……另有 {overflow_dropped} 条超出队列上限已折叠"));
    }

    Some(NotificationPayload {
        event_type: first.event_type,
        fid: first.fid,
        fname: first.fname.clone(),
        title: format!("「{}」等 {} 条合并提醒", first.fname, total),
        body,
        deep_link: first.deep_link.clone(),
        review_item_id: None,
        created_at: now,
    })
}

const NOTIFY_MAX_RETRIES: u32 = 2;
const NOTIFY_MAX_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(5);

fn is_retryable_notify_status(status: reqwest::StatusCode) -> bool {
    status.as_u16() == 429 || status.is_server_error()
}

fn notify_retry_delay(
    attempt: u32,
    retry_after: Option<std::time::Duration>,
) -> std::time::Duration {
    if let Some(ra) = retry_after {
        return ra.min(NOTIFY_MAX_RETRY_DELAY);
    }
    let base_ms = 250u64.saturating_mul(1u64 << attempt.min(4));
    let jitter_ms = rand::random::<u64>() % base_ms.max(1);
    std::time::Duration::from_millis(jitter_ms.max(1)).min(NOTIFY_MAX_RETRY_DELAY)
}

fn sanitize_notify_reqwest_error(context: &str, err: reqwest::Error) -> EngineError {
    let safe_err = err.without_url();
    let reason = if safe_err.is_timeout() {
        "请求超时"
    } else if safe_err.is_connect() {
        "无法连接目标渠道"
    } else {
        "网络请求异常"
    };
    EngineError::Notification(format!("{context}：{reason}"))
}

pub(super) async fn send_http_request(
    req: OutboundRequest,
    allow_loopback: bool,
) -> Result<(), EngineError> {
    let parsed = if allow_loopback {
        let trimmed = req.url.trim();
        if trimmed.chars().any(char::is_control) {
            return Err(EngineError::Notification("通知地址包含非法控制字符".into()));
        }
        let u = url::Url::parse(trimmed)
            .map_err(|_| EngineError::Notification("通知地址格式无效".into()))?;
        let scheme = u.scheme().to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(EngineError::Notification("通知地址仅支持 http:// 或 https://".into()));
        }
        if !u.username().is_empty() || u.password().is_some() {
            return Err(EngineError::Notification("通知地址不允许包含账号或密码信息".into()));
        }
        u
    } else {
        validate_notify_url("通知地址", &req.url).map_err(EngineError::Notification)?
    };
    let host = parsed
        .host_str()
        .ok_or_else(|| EngineError::Notification("通知地址缺少有效主机名".into()))?
        .to_string();
    let host_unbracketed = strip_ip_brackets(&host);
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| EngineError::Notification("通知地址缺少有效端口".into()))?;
    let addrs = resolve_and_validate_addrs(host_unbracketed, port, allow_loopback).await?;
    let client = build_pinned_http_client(host_unbracketed, &addrs)?;

    let total_attempts = NOTIFY_MAX_RETRIES + 1;
    for attempt in 0..total_attempts {
        let mut builder = client.post(parsed.clone()).json(&req.json_body);
        for (k, v) in &req.headers {
            builder = builder.header(k, v);
        }
        let resp = builder
            .send()
            .await
            .map_err(|e| sanitize_notify_reqwest_error("通知发送失败", e))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        if is_retryable_notify_status(status) && attempt + 1 < total_attempts {
            let retry_after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| crate::llm::parse_retry_after(s, Utc::now()));
            let delay = notify_retry_delay(attempt, retry_after);
            tracing::warn!(
                status = status.as_u16(),
                attempt = attempt + 1,
                delay_ms = delay.as_millis() as u64,
                "通知渠道返回瞬态错误，准备退避重试"
            );
            tokio::time::sleep(delay).await;
            continue;
        }
        // 不回显上游响应原文，避免对方回显 webhook/key/token 导致密钥泄露
        return Err(EngineError::Notification(format!(
            "渠道返回错误状态 {status}（上游响应详情已脱敏隐藏）"
        )));
    }
    Err(EngineError::Notification("通知发送重试次数已耗尽".into()))
}
