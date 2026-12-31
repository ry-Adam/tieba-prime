use axum::{
    Json,
    extract::{Path, State},
};
use chrono::Utc;
use serde_json::{Value, json};
use tieba_prime_domain::*;
use tieba_prime_engine::NotificationPayload;
use uuid::Uuid;

use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

pub async fn list_channels(State(state): State<AppState>) -> ApiResult<Vec<NotificationChannel>> {
    ok_json(state.store.list_notification_channels().await?)
}

async fn validate_channel_before_save(
    state: &AppState,
    ch: &NotificationChannel,
) -> Result<(), ApiError> {
    let mut candidate_config = ch.config.clone();
    if !ch.id.trim().is_empty()
        && let Ok(Some(existing)) = state.store.get_resolved_channel(&ch.id).await
        && let (Some(cand_obj), Some(old_obj)) = (
            candidate_config.as_object_mut(),
            existing.channel.config.as_object(),
        )
    {
        for (k, old_val) in old_obj {
            let masked_or_empty = match cand_obj.get(k) {
                None | Some(serde_json::Value::Null) => true,
                Some(serde_json::Value::String(s)) => {
                    s.trim().is_empty() || crate::crypto::is_redacted_placeholder(s)
                }
                _ => false,
            };
            if masked_or_empty {
                cand_obj.insert(k.clone(), old_val.clone());
            }
        }
    }
    tieba_prime_engine::validate_notification_channel_config(&ch.channel_type, &candidate_config)
        .map_err(ApiError::bad_request)
}

pub async fn upsert_channel(
    State(state): State<AppState>,
    Json(mut ch): Json<NotificationChannel>,
) -> ApiResult<NotificationChannel> {
    if ch.id.trim().is_empty() {
        ch.id = Uuid::new_v4().to_string();
    }
    validate_channel_before_save(&state, &ch).await?;
    ch.updated_at = Utc::now();
    let saved = state.store.upsert_notification_channel(&ch).await?;
    ok_json(saved)
}

pub async fn update_channel(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut ch): Json<NotificationChannel>,
) -> ApiResult<NotificationChannel> {
    ch.id = id;
    validate_channel_before_save(&state, &ch).await?;
    ch.updated_at = Utc::now();
    let saved = state.store.upsert_notification_channel(&ch).await?;
    ok_json(saved)
}

pub async fn delete_channel(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let deleted = state.store.delete_notification_channel(&id).await?;
    ok_json(json!({ "deleted": deleted }))
}

pub async fn test_channel(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let ch = state
        .store
        .get_resolved_channel(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该提醒渠道"))?;
    let payload = NotificationPayload {
        event_type: NotificationEventType::ReviewPending,
        fid: 0,
        fname: "系统测试".to_string(),
        title: "贴吧 Prime 提醒通道测试".to_string(),
        body: format!("渠道「{}」连接正常。", ch.channel.name),
        deep_link: None,
        review_item_id: None,
        created_at: Utc::now(),
    };
    let name = ch.channel.name.clone();
    state
        .notifier
        .send_to_channel(&ch, &payload)
        .await
        .map_err(|e| ApiError::bad_request(format!("测试发送失败：{e}")))?;
    ok_json(json!({
        "ok": true,
        "sent": true,
        "message": format!("已向「{name}」发送测试提醒")
    }))
}

pub async fn list_routes(State(state): State<AppState>) -> ApiResult<Vec<NotificationRoute>> {
    ok_json(state.store.list_notification_routes().await?)
}

pub async fn upsert_route(
    State(state): State<AppState>,
    Json(mut route): Json<NotificationRoute>,
) -> ApiResult<NotificationRoute> {
    if route.id.trim().is_empty() {
        route.id = Uuid::new_v4().to_string();
    }
    state.store.upsert_notification_route(&route).await?;
    ok_json(route)
}

pub async fn update_route(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut route): Json<NotificationRoute>,
) -> ApiResult<NotificationRoute> {
    route.id = id;
    state.store.upsert_notification_route(&route).await?;
    ok_json(route)
}

pub async fn delete_route(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let deleted = state.store.delete_notification_route(&id).await?;
    ok_json(json!({ "deleted": deleted }))
}

#[derive(Debug, serde::Deserialize)]
pub struct DeliveriesQuery {
    pub limit: Option<u32>,
}

pub async fn list_deliveries(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<DeliveriesQuery>,
) -> ApiResult<Value> {
    let items = state
        .store
        .list_notification_deliveries(q.limit.unwrap_or(30))
        .await?;
    ok_json(json!({ "items": items }))
}

pub async fn retry_delivery(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<crate::db::NotificationDeliveryRecord> {
    let rec = state
        .retry_notification_delivery(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该通知投递记录"))?;
    ok_json(rec)
}
