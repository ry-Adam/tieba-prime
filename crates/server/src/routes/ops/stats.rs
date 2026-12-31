use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::IntoResponse,
};
use chrono::Utc;
use serde::Deserialize;
use tieba_prime_domain::*;

use crate::ops::{render_bawu_stats_csv, sanitize_export_filename};
use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct BawuStatsQuery {
    pub pages: Option<u32>,
    pub format: Option<String>,
}

const BAWU_STATS_CACHE_TTL: Duration = Duration::from_secs(60);
const BAWU_STATS_CACHE_MAX_ENTRIES: usize = 128;

pub(super) type BawuStatsCacheKey = (String, u64, u32);
type BawuStatsCache = Mutex<HashMap<BawuStatsCacheKey, (Instant, BawuStatsResponse)>>;

fn bawu_stats_cache() -> &'static BawuStatsCache {
    static CACHE: OnceLock<BawuStatsCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn invalidate_bawu_stats_account(account_id: &str) {
    if let Ok(mut cache) = bawu_stats_cache().lock() {
        cache.retain(|(acc_id, _, _), _| acc_id != account_id);
    }
}

pub(super) fn bawu_stats_cache_get(key: &BawuStatsCacheKey) -> Option<BawuStatsResponse> {
    let cache = bawu_stats_cache().lock().ok()?;
    let (stored_at, stats) = cache.get(key)?;
    if stored_at.elapsed() < BAWU_STATS_CACHE_TTL {
        Some(stats.clone())
    } else {
        None
    }
}

pub(super) fn bawu_stats_cache_put(key: BawuStatsCacheKey, stats: BawuStatsResponse) {
    let Ok(mut cache) = bawu_stats_cache().lock() else {
        return;
    };
    if cache.len() >= BAWU_STATS_CACHE_MAX_ENTRIES && !cache.contains_key(&key) {
        cache.retain(|_, (stored_at, _)| stored_at.elapsed() < BAWU_STATS_CACHE_TTL);
        if cache.len() >= BAWU_STATS_CACHE_MAX_ENTRIES
            && let Some(oldest_key) = cache
                .iter()
                .min_by_key(|(_, (stored_at, _))| *stored_at)
                .map(|(k, _)| k.clone())
        {
            cache.remove(&oldest_key);
        }
    }
    cache.insert(key, (Instant::now(), stats));
}

/// 将吧务日志中的中文动作名精确归类（优先识别否定/撤销动作，防止「解封」「取消加精」「恢复删除」误计入正向操作）。
pub(crate) fn classify_bawu_log_action(act: &str, entry: &mut BawuOperatorStat) {
    let trimmed = act.trim();
    if trimmed.contains("解除封禁")
        || trimmed.contains("解封")
        || trimmed.contains("取消封禁")
        || trimmed.contains("恢复删除")
        || trimmed.contains("恢复删帖")
        || trimmed.contains("恢复主题")
        || trimmed.contains("恢复")
    {
        entry.recovers += 1;
    } else if trimmed.contains("取消加精")
        || trimmed.contains("取消精华")
        || trimmed.contains("取消置顶")
        || trimmed.contains("撤精")
        || trimmed.contains("撤顶")
    {
        entry.other_actions += 1;
    } else if trimmed.contains("删") {
        entry.post_deletes += 1;
    } else if trimmed.contains("封") || trimmed.contains("小黑屋") {
        entry.user_bans += 1;
    } else if trimmed.contains("精") || trimmed.contains("置顶") {
        entry.goods_and_tops += 1;
    } else {
        entry.other_actions += 1;
    }
}

async fn compute_bawu_stats(
    state: &AppState,
    fid: i64,
    pages: u32,
) -> Result<BawuStatsResponse, ApiError> {
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    compute_bawu_stats_with_ctx(state, &ctx, fid, pages).await
}

async fn compute_bawu_stats_with_ctx(
    state: &AppState,
    ctx: &crate::ops::VerifiedForumModContext,
    fid: i64,
    pages: u32,
) -> Result<BawuStatsResponse, ApiError> {
    let (bduss, stoken) = ctx.auth_tuple();
    let sample_pages = pages.clamp(1, 10);
    let mut post_futures = Vec::with_capacity(sample_pages as usize);
    let mut user_futures = Vec::with_capacity(sample_pages as usize);
    for p in 1..=sample_pages {
        post_futures.push(state.tieba.get_bawu_postlogs(bduss, stoken, fid, p));
        user_futures.push(state.tieba.get_bawu_userlogs(bduss, stoken, fid, p));
    }
    let (post_results, user_results) = tokio::join!(
        futures_util::future::join_all(post_futures),
        futures_util::future::join_all(user_futures)
    );
    let mut page_logs = Vec::with_capacity(sample_pages as usize);
    for (post_res, user_res) in post_results.into_iter().zip(user_results) {
        page_logs.push((post_res.unwrap_or_default(), user_res.unwrap_or_default()));
    }
    let mut map: HashMap<String, BawuOperatorStat> = HashMap::new();
    let mut total_post_logs = 0u32;
    let mut total_user_logs = 0u32;
    for (post_logs, user_logs) in page_logs {
        total_post_logs += post_logs.len() as u32;
        total_user_logs += user_logs.len() as u32;
        for log in post_logs.into_iter().chain(user_logs) {
            let op_name = if log.operator.trim().is_empty() {
                "未知操作者".to_string()
            } else {
                log.operator.trim().to_string()
            };
            let entry = map.entry(op_name.clone()).or_insert(BawuOperatorStat {
                operator: op_name,
                post_deletes: 0,
                user_bans: 0,
                recovers: 0,
                goods_and_tops: 0,
                other_actions: 0,
                total_actions: 0,
            });
            classify_bawu_log_action(&log.action, entry);
            entry.total_actions += 1;
        }
    }
    let mut operators: Vec<_> = map.into_values().collect();
    operators.sort_by_key(|a| std::cmp::Reverse(a.total_actions));
    Ok(BawuStatsResponse {
        fid,
        fname: ctx.forum.fname.clone(),
        sample_pages,
        total_post_logs,
        total_user_logs,
        operators,
        generated_at: Utc::now(),
    })
}

pub async fn get_bawu_stats(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Query(q): Query<BawuStatsQuery>,
) -> ApiResult<BawuStatsResponse> {
    let pages = q.pages.unwrap_or(2).clamp(1, 10);
    let force = q
        .format
        .as_deref()
        .is_some_and(|f| matches!(f.to_ascii_lowercase().as_str(), "refresh" | "force"));
    let ctx = state.forum_mod_auth(fid, BawuRole::Manager).await?;
    let cache_key: BawuStatsCacheKey = (ctx.account.account.id.clone(), fid as u64, pages);
    if !force
        && let Some(cached) = bawu_stats_cache_get(&cache_key)
    {
        return ok_json(cached);
    }
    let stats = compute_bawu_stats_with_ctx(&state, &ctx, fid, pages).await?;
    bawu_stats_cache_put(cache_key, stats.clone());
    ok_json(stats)
}

fn percent_encode_rfc5987(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let is_attr_char = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            );
        if is_attr_char {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn build_content_disposition(fid: i64, display_name: &str, ext: &str) -> String {
    let ascii_fallback = format!("bawu-stats-{fid}.{ext}");
    let encoded = percent_encode_rfc5987(display_name);
    format!("attachment; filename=\"{ascii_fallback}\"; filename*=UTF-8''{encoded}")
}

pub async fn export_bawu_stats(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Query(q): Query<BawuStatsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let stats = compute_bawu_stats(&state, fid, q.pages.unwrap_or(3)).await?;
    let format = q.format.as_deref().unwrap_or("csv").to_ascii_lowercase();
    let mut headers = HeaderMap::new();
    if format == "json" {
        let filename = sanitize_export_filename(&format!("bawu-stats-{}", stats.fname), fid, "json");
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        if let Ok(val) = HeaderValue::from_str(&build_content_disposition(fid, &filename, "json")) {
            headers.insert(header::CONTENT_DISPOSITION, val);
        }
        let body = serde_json::to_string_pretty(&stats).unwrap_or_else(|_| "{}".to_string());
        Ok((StatusCode::OK, headers, body))
    } else {
        let filename = sanitize_export_filename(&format!("bawu-stats-{}", stats.fname), fid, "csv");
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/csv; charset=utf-8"),
        );
        if let Ok(val) = HeaderValue::from_str(&build_content_disposition(fid, &filename, "csv")) {
            headers.insert(header::CONTENT_DISPOSITION, val);
        }
        Ok((StatusCode::OK, headers, render_bawu_stats_csv(&stats)))
    }
}
