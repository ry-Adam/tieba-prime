//! Round 9 REST 路由集合：
//! - 签到全量清单：`GET /api/sign/forums`
//! - 个人页懒加载：`GET /api/users/{portrait}/mod-status`、`GET /api/users/{portrait}/posts`
//! - 三层「历史智能分析」口径 CRUD / 草案起草 / L1 规则初筛 / L2 深度语义分析
//! - 原生体验增强：吧内限定搜索、官方点赞提醒、官方收藏、发私信（含 TestWriteGuard 护栏）

use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tieba_prime_domain::{
    ForumAnalysisProfile, ForumSearchPage, HistoryAnalysisResult, HotTopicDetail, HotTopicItem,
    OfficialBookmarkPage,
    Forum, OfficialNoticeItem, OfficialNoticesPage, PersonalizedFeedItem, PersonalizedFeedPage, SendPrivateMessageRequest,
    SendPrivateMessageResponse, SignForumListSnapshot, TiebaAgreePage, UserCard,
    UserModStatusResponse, UserPostsPage, UserSearchItem,
};
use tieba_prime_tieba::{
    Page, TestWriteGuard, TiebaError, build_official_notices_page,
    client::MAX_PRIVATE_MESSAGE_CHARS,
};

use crate::history_analysis::{
    DeepAnalysisError, DraftProfileWithTrials, draft_profile_from_instruction,
    resolve_effective_profile, run_deep_analysis, run_quick_analysis, sanitize_profile,
};
use crate::routes::{ApiError, ApiResult, ensure_strict_auth, ok_json};
use crate::db::AccountWithSecrets;
use crate::routes::forums::hot_owner;
use crate::state::AppState;

fn map_tieba_err(prefix: &str, err: TiebaError) -> ApiError {
    if err.is_auth_expired() {
        // 贴吧侧登录失效不用 401，避免前端误判为本地管理会话失效
        ApiError::with_code(
            StatusCode::CONFLICT,
            "auth_expired",
            format!("{prefix}：该账号贴吧登录状态已失效，请重新登录"),
        )
    } else if err.is_rate_limited_or_risk() {
        ApiError::with_code(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            format!("{prefix}：{err}"),
        )
    } else {
        ApiError::bad_gateway(format!("{prefix}：{err}"))
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct AccountQuery {
    pub account_id: Option<String>,
}

async fn optional_account(
    state: &AppState,
    account_id: Option<&str>,
) -> Result<Option<crate::db::AccountWithSecrets>, ApiError> {
    match account_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => {
            ensure_strict_auth(state)?;
            state
                .store
                .get_account_with_secrets(id)
                .await?
                .map(Some)
                .ok_or_else(|| {
                    ApiError::with_code(
                        StatusCode::NOT_FOUND,
                        "account_not_found",
                        "未找到该账号，请重新选择",
                    )
                })
        }
        None => {
            let account = state.resolve_account(None, false).await?;
            if account.is_some() {
                ensure_strict_auth(state)?;
            }
            Ok(account)
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct SignForumsQuery {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub refresh: Option<bool>,
}

/// `GET /api/sign/forums`：拉取全量已关注吧及实时签到状态、等级、经验、连签天数。
pub async fn get_sign_forums(
    State(state): State<AppState>,
    Query(q): Query<SignForumsQuery>,
) -> ApiResult<SignForumListSnapshot> {
    let acc = optional_account(&state, q.account_id.as_deref()).await?;
    let Some(acc) = acc else {
        return ok_json(SignForumListSnapshot::default());
    };
    if q.refresh.unwrap_or(false) {
        state.read_cache.invalidate_sign_list();
    }
    let snapshot = state
        .tieba
        .get_forum_list_for_sign(&acc.bduss)
        .await
        .map_err(|e| map_tieba_err("获取签到关注列表失败", e))?;
    ok_json(snapshot)
}

/// `GET /api/users/{portrait}/mod-status`：后台有界 4 路并发核查管辖吧封禁/吧务状态。
pub async fn get_user_mod_status(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
) -> ApiResult<UserModStatusResponse> {
    let trimmed = portrait.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("缺少目标用户标识"));
    }
    ok_json(state.build_user_mod_status(trimmed).await?)
}

#[derive(Debug, Default, Deserialize)]
pub struct UserPostsQuery {
    pub page: Option<u32>,
    pub rn: Option<u32>,
}

/// `GET /api/users/{portrait}/posts`：按需懒加载用户历史发帖/回复。
pub async fn get_user_posts(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
    Query(q): Query<UserPostsQuery>,
) -> ApiResult<UserPostsPage> {
    let trimmed = portrait.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("缺少目标用户标识"));
    }
    let page = q.page.unwrap_or(1).max(1);
    let rn = q.rn.unwrap_or(20).clamp(1, 50);
    ok_json(state.build_user_posts_page(trimmed, page, rn).await?)
}

/// `GET /api/analysis/profiles`：列出全部已保存的本吧分析口径。
pub async fn list_analysis_profiles(
    State(state): State<AppState>,
) -> ApiResult<Vec<ForumAnalysisProfile>> {
    ok_json(state.store.list_forum_analysis_profiles().await?)
}

/// `GET /api/analysis/profiles/{fid}`：查询指定吧口径，未配置时回退全局默认（`fid=0`），否则返回空白口径。
pub async fn get_analysis_profile(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
) -> ApiResult<ForumAnalysisProfile> {
    let fallback_fname = if fid > 0 {
        state
            .store
            .get_forum(fid)
            .await
            .ok()
            .flatten()
            .map(|f| f.fname)
            .unwrap_or_default()
    } else {
        "全局默认".to_string()
    };
    ok_json(resolve_effective_profile(&state, fid, &fallback_fname).await?)
}

/// `PUT /api/analysis/profiles/{fid}`：保存本吧分析口径（强制对齐 fid、消毒字段、限制上限并自动刷新指纹）。
pub async fn put_analysis_profile(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(profile): Json<ForumAnalysisProfile>,
) -> ApiResult<ForumAnalysisProfile> {
    if fid < 0 {
        return Err(ApiError::bad_request("无效的贴吧编号 fid"));
    }
    let cleaned = sanitize_profile(fid, profile);
    state.store.upsert_forum_analysis_profile(&cleaned).await?;
    ok_json(cleaned)
}

#[derive(Debug, Serialize)]
pub struct DeleteProfileResponse {
    pub deleted: bool,
}

/// `DELETE /api/analysis/profiles/{fid}`：删除指定吧的分析口径。
pub async fn delete_analysis_profile(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
) -> ApiResult<DeleteProfileResponse> {
    let deleted = state.store.delete_forum_analysis_profile(fid).await?;
    ok_json(DeleteProfileResponse { deleted })
}

#[derive(Debug, Deserialize)]
pub struct DraftProfileRequest {
    pub instruction: String,
    #[serde(default)]
    pub fname: Option<String>,
    #[serde(default)]
    pub sample_portraits: Vec<String>,
}

/// `POST /api/analysis/profiles/{fid}/draft`：按自然语言起草本吧分析口径草案（绝不自动保存），可选样本用户试跑。
pub async fn draft_analysis_profile(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<DraftProfileRequest>,
) -> ApiResult<DraftProfileWithTrials> {
    if fid < 0 {
        return Err(ApiError::bad_request("无效的贴吧编号 fid"));
    }
    let res = draft_profile_from_instruction(
        &state,
        fid,
        req.fname.as_deref().unwrap_or(""),
        &req.instruction,
        &req.sample_portraits,
    )
    .await
    .map_err(|e| ApiError::bad_request(e.to_string()))?;
    ok_json(res)
}

#[derive(Debug, Deserialize)]
pub struct UserAnalysisRequest {
    pub fid: i64,
    #[serde(default)]
    pub force_refresh: bool,
}

/// `POST /api/analysis/users/{portrait}/quick`：第一层规则初筛（零模型额度，TTL 6h）。
pub async fn quick_analyze_user(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
    Json(req): Json<UserAnalysisRequest>,
) -> ApiResult<HistoryAnalysisResult> {
    if req.fid < 0 {
        return Err(ApiError::bad_request("无效的贴吧编号 fid"));
    }
    let res = run_quick_analysis(&state, &portrait, req.fid, req.force_refresh)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    ok_json(res)
}

/// `POST /api/analysis/users/{portrait}/deep`：第二层深度语义分析（按需触发，TTL 24h，防注入隔离）。
pub async fn deep_analyze_user(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
    Json(req): Json<UserAnalysisRequest>,
) -> ApiResult<HistoryAnalysisResult> {
    if req.fid < 0 {
        return Err(ApiError::bad_request("无效的贴吧编号 fid"));
    }
    match run_deep_analysis(&state, &portrait, req.fid, req.force_refresh).await {
        Ok(res) => ok_json(res),
        Err(DeepAnalysisError::NoModelConfigured(msg)) => {
            Err(ApiError::with_code(StatusCode::BAD_REQUEST, "model_not_configured", msg))
        }
        Err(DeepAnalysisError::BudgetExceeded(msg)) => {
            Err(ApiError::with_code(StatusCode::TOO_MANY_REQUESTS, "budget_exceeded", msg))
        }
        Err(DeepAnalysisError::UpstreamOrParse(msg)) => Err(ApiError::bad_gateway(msg)),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SearchPostsQuery {
    pub word: String,
    pub fname: Option<String>,
    pub only_thread: Option<String>,
    pub page: Option<u32>,
    pub rn: Option<u32>,
}

fn parse_boolish(raw: Option<&str>, default: bool) -> bool {
    match raw.map(|s| s.trim().to_lowercase()).as_deref() {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

/// `GET /api/search/posts`：吧内或全站原生搜帖。
pub async fn search_posts(
    State(state): State<AppState>,
    Query(q): Query<SearchPostsQuery>,
) -> ApiResult<ForumSearchPage> {
    let word = q.word.trim();
    if word.is_empty() {
        return Err(ApiError::bad_request("请输入搜索关键词"));
    }
    let only_thread = parse_boolish(q.only_thread.as_deref(), true);
    let page = q.page.unwrap_or(1).max(1);
    let rn = q.rn.unwrap_or(20).clamp(1, 50);
    let fname = q
        .fname
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let (_, bduss, _) = state.auth_tuple_or_guest(None).await?;
    let bduss_opt = (!bduss.is_empty()).then_some(bduss.as_str());
    let res = state
        .tieba
        .search_posts(word, fname, only_thread, page, rn, bduss_opt)
        .await
        .map_err(|e| map_tieba_err("搜索帖子失败", e))?;
    ok_json(res)
}

fn is_truthy_flag(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "true" | "yes")
    )
}

#[derive(Debug, Default, Deserialize)]
pub struct AgreeMessagesQuery {
    pub page: Option<u32>,
    pub account_id: Option<String>,
    pub force_refresh: Option<bool>,
    #[serde(default)]
    pub refresh: Option<String>,
    #[serde(default)]
    pub force: Option<String>,
}

/// `GET /api/messages/agrees`：官方「点赞我的」提醒（60s 缓存，支持 `refresh=1` / `force=1` 绕过）。
pub async fn get_agree_messages(
    State(state): State<AppState>,
    Query(q): Query<AgreeMessagesQuery>,
) -> ApiResult<TiebaAgreePage> {
    let page = q.page.unwrap_or(1).max(1);
    let Some(acc) = optional_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(TiebaAgreePage {
            page,
            ..TiebaAgreePage::default()
        });
    };
    if q.force_refresh == Some(true)
        || is_truthy_flag(q.refresh.as_deref())
        || is_truthy_flag(q.force.as_deref())
    {
        state
            .read_cache
            .invalidate_agree_messages(&acc.bduss, page);
    }
    let res = state
        .tieba
        .get_agree_messages(&acc.bduss, page)
        .await
        .map_err(|e| map_tieba_err("获取点赞提醒失败", e))?;
    let merged = match state
        .store
        .preserve_agree_page(&acc.account.id, page, res.clone())
        .await
    {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("点赞提醒防删留存合并失败：{err}");
            res
        }
    };
    ok_json(merged)
}

#[derive(Debug, Default, Deserialize)]
pub struct PersonalizedFeedQuery {
    pub load_type: Option<u8>,
    pub pn: Option<u32>,
    pub rn: Option<u32>,
    pub refresh: Option<bool>,
    pub account_id: Option<String>,
}

/// `GET /api/feed/personalized`：官方手机端风格纯净「首页个性化推荐流」（零广告 / 零直播）。
pub async fn get_personalized_feed(
    State(state): State<AppState>,
    Query(q): Query<PersonalizedFeedQuery>,
) -> ApiResult<PersonalizedFeedPage> {
    let load_type = if q.load_type == Some(2) { 2 } else { 1 };
    let pn = q.pn.unwrap_or(1).max(1);
    let rn = q.rn.unwrap_or(15).clamp(1, 30);
    if q.refresh.unwrap_or(false) {
        state.read_cache.invalidate_personalized_feed();
    }
    let acc = optional_account(&state, q.account_id.as_deref()).await?;
    let bduss = acc.as_ref().map(|a| a.bduss.as_str());
    let mut res = state
        .tieba
        .get_personalized_feed(bduss, load_type, pn, rn)
        .await
        .map_err(|e| map_tieba_err("获取首页推荐失败", e))?;
    enrich_feed_from_local(&state, acc.as_ref(), &mut res.items).await;
    if !state.config.fixture_mode {
        crate::routes::system::prewarm_avatars(
            res.items
                .iter()
                .take(12)
                .map(|t| t.author_portrait.clone())
                .collect(),
        );
    }
    ok_json(res)
}

/// 用本地已存的贴吧资料补全卡片的吧头像与关注状态，绝不额外请求贴吧。
async fn enrich_feed_from_local(
    state: &AppState,
    acc: Option<&AccountWithSecrets>,
    items: &mut [PersonalizedFeedItem],
) {
    if items.is_empty() {
        return;
    }
    let forums: HashMap<i64, Forum> = match state.store.list_forums().await {
        Ok(list) => list.into_iter().map(|f| (f.fid, f)).collect(),
        Err(err) => {
            tracing::warn!("读取本地贴吧资料失败，推荐卡片跳过补全：{err}");
            HashMap::new()
        }
    };
    let (listed, changes) = acc
        .map(|a| state.read_cache.local_follow_state(&a.bduss))
        .unwrap_or_default();
    for item in items.iter_mut().filter(|i| i.fid > 0) {
        let local = forums.get(&item.fid);
        if item.forum_avatar.is_empty()
            && let Some(f) = local
        {
            item.forum_avatar.clone_from(&f.avatar_url);
        }
        let Some(acc) = acc else { continue };
        item.is_forum_followed = match changes.get(&item.fid) {
            Some(followed) => *followed,
            None => {
                item.is_forum_followed
                    || listed.as_ref().is_some_and(|l| l.contains(&item.fid))
                    // 同步关注列表时入库的贴吧会记在该账号名下；仅浏览过的吧没有归属账号
                    || local.is_some_and(|f| {
                        f.managed_by_account_id.as_deref() == Some(acc.account.id.as_str())
                    })
            }
        };
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct HotTopicsQuery {
    pub account_id: Option<String>,
    pub force_refresh: Option<bool>,
}

type HotTopicMetaMap = std::collections::HashMap<String, (std::time::Instant, Vec<HotTopicItem>)>;
static HOT_TOPIC_META_CACHE: std::sync::OnceLock<std::sync::Mutex<HotTopicMetaMap>> =
    std::sync::OnceLock::new();

fn store_hot_topic_meta(owner_key: &str, items: &[HotTopicItem]) {
    let cache =
        HOT_TOPIC_META_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(mut map) = cache.lock() {
        let now = std::time::Instant::now();
        map.retain(|_, (ts, _)| {
            now.saturating_duration_since(*ts) < std::time::Duration::from_secs(600)
        });
        map.insert(owner_key.to_string(), (now, items.to_vec()));
    }
}

fn load_hot_topic_meta(owner_key: &str) -> Option<Vec<HotTopicItem>> {
    let cache = HOT_TOPIC_META_CACHE.get()?;
    let map = cache.lock().ok()?;
    let (ts, items) = map.get(owner_key)?;
    if std::time::Instant::now().saturating_duration_since(*ts) < std::time::Duration::from_secs(600)
    {
        Some(items.clone())
    } else {
        None
    }
}

static OFFICIAL_NOTICE_FIRST_SEEN: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, chrono::DateTime<Utc>>>,
> = std::sync::OnceLock::new();

fn stable_notice_created_at(
    account_id: &str,
    local_id: &str,
    now: chrono::DateTime<Utc>,
) -> chrono::DateTime<Utc> {
    let cache = OFFICIAL_NOTICE_FIRST_SEEN
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let key = format!("{account_id}:{local_id}");
    if let Ok(mut map) = cache.lock() {
        if map.len() > 2000 {
            let cutoff = now - chrono::Duration::days(7);
            map.retain(|_, dt| *dt >= cutoff);
        }
        return *map.entry(key).or_insert(now);
    }
    now
}

/// `GET /api/hot-topics`：贴吧热点榜（按排名升序，最多 30 条）。
pub async fn get_hot_topics(
    State(state): State<AppState>,
    Query(q): Query<HotTopicsQuery>,
) -> ApiResult<Vec<HotTopicItem>> {
    let acc = optional_account(&state, q.account_id.as_deref()).await?;
    let bduss = acc.as_ref().map(|a| a.bduss.as_str());
    let stamp = state.hot_read_stamp();
    let hot_key = format!("hot_topics:{}", hot_owner(bduss.unwrap_or_default()));
    if q.force_refresh == Some(true) {
        state.read_cache.refresh_hot_topics();
    } else if let Some(hit) = state.hot_reads.get::<Vec<HotTopicItem>>(&hot_key, stamp) {
        return ok_json(Vec::clone(&hit));
    }
    let items = state
        .tieba
        .get_hot_topics(bduss)
        .await
        .map_err(|e| map_tieba_err("获取贴吧热点失败", e))?;
    if !items.is_empty() {
        store_hot_topic_meta(&hot_key, &items);
        state
            .hot_reads
            .put(hot_key, stamp, Arc::new(items.clone()));
    }
    ok_json(items)
}

#[derive(Debug, Default, Deserialize)]
pub struct HotTopicDetailQuery {
    #[serde(default)]
    pub name: String,
    pub topic_id: Option<i64>,
    pub page: Option<u32>,
    pub account_id: Option<String>,
    pub force_refresh: Option<bool>,
}

/// `GET /api/hot-topics/detail`：热点话题简介、热议贴与相关讨论吧。
pub async fn get_hot_topic_detail(
    State(state): State<AppState>,
    Query(q): Query<HotTopicDetailQuery>,
) -> ApiResult<HotTopicDetail> {
    let name: String = q.name.trim().chars().take(120).collect();
    let topic_id = q.topic_id.filter(|id| *id > 0);
    if name.is_empty() && topic_id.is_none() {
        return Err(ApiError::bad_request("请选择要查看的热点话题"));
    }
    let acc = optional_account(&state, q.account_id.as_deref()).await?;
    let bduss = acc.as_ref().map(|a| a.bduss.as_str());
    let force = q.force_refresh.unwrap_or(false);
    if force {
        state.read_cache.invalidate_prefix("hot_topic_detail:");
    }
    let mut res = state
        .tieba
        .get_hot_topic_detail(&name, topic_id, q.page.unwrap_or(1).max(1), bduss)
        .await
        .map_err(|e| map_tieba_err("获取热点话题失败", e))?;
    // 详情不带排名与标签，讨论量口径也与榜单不同；优先用榜单热缓存，否则回退 10 分钟元信息缓存
    let list_key = format!("hot_topics:{}", hot_owner(bduss.unwrap_or_default()));
    let cached_list = if !force {
        state
            .hot_reads
            .get::<Vec<HotTopicItem>>(&list_key, state.hot_read_stamp())
            .map(|v| (*v).clone())
            .or_else(|| load_hot_topic_meta(&list_key))
    } else {
        None
    };
    if let Some(list) = cached_list
        && let Some(listed) = list.iter().find(|t| {
            t.topic_name == res.topic.topic_name
                || (t.topic_id > 0 && t.topic_id == res.topic.topic_id)
        })
    {
        res.topic.rank = listed.rank;
        res.topic.tag.clone_from(&listed.tag);
        res.topic.discuss_num = listed.discuss_num;
        res.topic.heat_score = listed.heat_score;
    }
    enrich_feed_from_local(&state, acc.as_ref(), &mut res.threads).await;
    ok_json(res)
}

#[derive(Debug, Default, Deserialize)]
pub struct MeProfileQuery {
    pub account_id: Option<String>,
}

/// `GET /api/me/profile`：个人中心「我的」实时资料卡（含个性签名、关注/粉丝/关注吧/贴子数与 SVIP）。
pub async fn get_me_profile(
    State(state): State<AppState>,
    Query(q): Query<MeProfileQuery>,
) -> ApiResult<Option<UserCard>> {
    let Some(acc) = optional_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(None);
    };
    let portrait = acc.account.portrait.trim().to_string();
    let target = if !portrait.is_empty() {
        portrait
    } else if !acc.account.user_name.trim().is_empty() {
        acc.account.user_name.trim().to_string()
    } else {
        return ok_json(None);
    };
    let mut card = match state.build_user_card_lite(&target).await {
        Ok(card) => card,
        Err(err) => {
            let api_err = ApiError::from(err);
            if api_err.status == axum::http::StatusCode::NOT_FOUND {
                return ok_json(Option::<tieba_prime_domain::UserCard>::None);
            }
            return Err(api_err);
        }
    };
    if acc.account.is_svip {
        card.is_svip = true;
    }
    // `build_user_card_lite` 为追求速度跳过逐吧远程核查，但本地 SQLite 已经存有当前账号已核实
    // 的管辖贴吧（吧主/小吧主）；直接低开销补回，避免「我的资料」和 AI 工具误报管辖贴吧为空。
    if card.managed_forum_statuses.is_empty()
        && let Ok(forums) = state.store.list_forums().await
    {
        card.managed_forum_statuses = forums
            .into_iter()
            .filter(|f| {
                f.bawu_role != tieba_prime_domain::BawuRole::None
                    && (f.managed_by_account_id.as_deref() == Some(acc.account.id.as_str())
                        || f.managed_by_account_id.is_none())
            })
            .map(|f| tieba_prime_domain::UserForumStatus {
                fid: f.fid,
                fname: f.fname,
                bawu_account_id: acc.account.id.clone(),
                bawu_role: f.bawu_role,
                max_block_days: acc.account.max_block_days,
                is_target_bawu: true,
                is_blocked: false,
                block_days_left: None,
                block_total_days: None,
                block_end_time: None,
                block_remaining_secs: None,
                loop_ban_task_id: None,
                is_whitelisted: false,
            })
            .collect();
    }
    ok_json(Some(card))
}

#[derive(Debug, Default, Deserialize)]
pub struct OfficialBookmarksQuery {
    pub offset: Option<u32>,
    pub rn: Option<u32>,
    pub account_id: Option<String>,
}

/// `GET /api/me/bookmarks`：官方收藏帖子列表。
pub async fn get_official_bookmarks(
    State(state): State<AppState>,
    Query(q): Query<OfficialBookmarksQuery>,
) -> ApiResult<OfficialBookmarkPage> {
    let offset = q.offset.unwrap_or(0);
    let rn = q.rn.unwrap_or(20).clamp(1, 50);
    let Some(acc) = optional_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(OfficialBookmarkPage {
            offset,
            ..OfficialBookmarkPage::default()
        });
    };
    let res = state
        .tieba
        .get_official_bookmarks(&acc.bduss, offset, rn)
        .await
        .map_err(|e| map_tieba_err("获取官方收藏失败", e))?;
    ok_json(res)
}

/// `POST /api/messages/private/send`：发送私信（含 TestWriteGuard 双白名单校验，受限时诚实降级）。
pub async fn send_private_message(
    State(state): State<AppState>,
    Json(req): Json<SendPrivateMessageRequest>,
) -> ApiResult<SendPrivateMessageResponse> {
    if req.chat_uid <= 0 {
        return Err(ApiError::bad_request("无效的私信对方账号标识 chat_uid"));
    }
    let content = req.content.trim();
    if content.is_empty() {
        return Err(ApiError::bad_request("私信内容不能为空"));
    }
    if content.chars().count() > MAX_PRIVATE_MESSAGE_CHARS {
        return Err(ApiError::bad_request(format!(
            "单条私信内容不能超过 {MAX_PRIVATE_MESSAGE_CHARS} 字"
        )));
    }
    let guard = TestWriteGuard::from_env();
    let target_label = req.chat_uid.to_string();
    if state.test_guard_active || guard.enabled {
        guard
            .check_target_only(&target_label)
            .map_err(|e| ApiError::forbidden(e.to_string()))?;
    }
    let Some(acc) = optional_account(&state, req.account_id.as_deref()).await? else {
        return Err(ApiError::with_code(
            StatusCode::BAD_REQUEST,
            "not_logged_in",
            "请先登录账号后再发送私信",
        ));
    };
    let res = state
        .tieba
        .send_private_message(&acc.bduss, acc.stoken.as_deref(), req.chat_uid, content)
        .await
        .map_err(|e| map_tieba_err("发送私信失败", e))?;
    let detail = if res.sent {
        state.private_contacts_cache.invalidate_account(&acc.account.id);
        "已发送私信".to_string()
    } else {
        res.reason
            .clone()
            .unwrap_or_else(|| "上游受限，已降级提示".to_string())
    };
    state
        .record_audit("local", "send_private_message", &target_label, res.sent, &detail)
        .await;
    ok_json(res)
}

#[derive(Debug, Default, Deserialize)]
pub struct OfficialNoticesQuery {
    pub account_id: Option<String>,
    #[serde(default)]
    pub refresh: Option<String>,
    #[serde(default)]
    pub force: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct MarkOfficialNoticesReadRequest {
    pub account_id: Option<String>,
    /// 可选分组：`bazhu` / `broadcast` / `station` / `system` / `all`（缺省清空全部分组）
    pub category: Option<String>,
}

/// `GET /api/messages/official?account_id=...`
/// 拉取官方通知（吧主通知 / 吧广播 / 站务消息 / 系统消息），并合并本地管辖吧待处理申诉提醒（去重）。
/// 按账号隔离缓存 60 秒（暖命中 < 5ms），仅当 query 携带 `refresh=1` 或 `force=1` 时绕过缓存重连 IM WebSocket。
pub async fn get_official_notices(
    State(state): State<AppState>,
    Query(q): Query<OfficialNoticesQuery>,
) -> ApiResult<OfficialNoticesPage> {
    let Some(acc) = optional_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(OfficialNoticesPage::default());
    };
    let force_refresh = is_truthy_flag(q.refresh.as_deref()) || is_truthy_flag(q.force.as_deref());
    if force_refresh {
        state
            .official_notices_cache
            .invalidate_account(&acc.account.id);
        state
            .read_cache
            .invalidate_official_notices(&acc.bduss, acc.stoken.as_deref());
    } else if let Some(cached) = state.official_notices_cache.get(&acc.account.id) {
        return ok_json(cached);
    }

    let mut page = match state
        .tieba
        .get_official_notices(&acc.bduss, acc.stoken.as_deref())
        .await
    {
        Ok(page) => page,
        Err(err) => {
            tracing::warn!("拉取官方通知异常，降级为空并继续合并本地申诉提醒: {err}");
            OfficialNoticesPage::default()
        }
    };

    if let Ok(reminders) = state.get_moderation_reminders(false).await {
        let now = Utc::now();
        for forum in reminders.forums {
            let pending = forum.pending_appeals.unwrap_or(0);
            if pending == 0 {
                continue;
            }
            let local_id = format!("local:appeal:{}", forum.fid);
            let duplicated = page.items.iter().any(|item| {
                item.id == local_id
                    || (item.category == "bazhu"
                        && forum.fid > 0
                        && item.fid == forum.fid
                        && (item.content.contains("申诉") || item.title.contains("申诉")))
            });
            if duplicated {
                continue;
            }
            let notice_created_at = stable_notice_created_at(&acc.account.id, &local_id, now);
            page.items.push(OfficialNoticeItem {
                id: local_id,
                category: "bazhu".to_string(),
                title: format!("{}吧待处理解封申诉", forum.forum_name),
                content: format!(
                    "您在{}吧有 {} 条解封申诉待处理，请及时查看并审核。",
                    forum.forum_name, pending
                ),
                forum_name: forum.forum_name,
                fid: forum.fid,
                tid: 0,
                cover_url: String::new(),
                link_url: String::new(),
                created_at: notice_created_at,
                unread: true,
            });
        }
    }

    let built = build_official_notices_page(page.items);
    state
        .official_notices_cache
        .put(acc.account.id.clone(), built.clone());
    ok_json(built)
}

/// `POST /api/messages/official/read`
/// 标记官方通知已读：同步更新本进程内该账号对应分组的未读缓存，避免下次打开消息页重新走 IM WebSocket 握手。
pub async fn mark_official_notices_read(
    State(state): State<AppState>,
    req: Option<Json<MarkOfficialNoticesReadRequest>>,
) -> ApiResult<serde_json::Value> {
    let body = req.map(|Json(v)| v).unwrap_or_default();
    let Some(acc) = optional_account(&state, body.account_id.as_deref()).await? else {
        return ok_json(serde_json::json!({
            "ok": true,
            "unread_bazhu": 0,
            "unread_broadcast": 0,
            "unread_station": 0,
            "unread_system": 0,
        }));
    };
    let updated_gateway = state.read_cache.mark_official_notices_read(
        &acc.bduss,
        acc.stoken.as_deref(),
        body.category.as_deref(),
    );
    let updated_route = state
        .official_notices_cache
        .mark_read(&acc.account.id, body.category.as_deref());
    let updated = updated_route.or(updated_gateway);
    ok_json(serde_json::json!({
        "ok": true,
        "unread_bazhu": updated.as_ref().map(|p| p.unread_bazhu).unwrap_or(0),
        "unread_broadcast": updated.as_ref().map(|p| p.unread_broadcast).unwrap_or(0),
        "unread_station": updated.as_ref().map(|p| p.unread_station).unwrap_or(0),
        "unread_system": updated.as_ref().map(|p| p.unread_system).unwrap_or(0),
    }))
}

#[derive(Debug, Default, Deserialize)]
pub struct FanMessagesQuery {
    pub page: Option<u32>,
    pub account_id: Option<String>,
    pub force_refresh: Option<bool>,
    #[serde(default)]
    pub refresh: Option<String>,
    #[serde(default)]
    pub force: Option<String>,
}

/// `GET /api/messages/fans?page=1&account_id=...`
/// 使用当前登录账号的 `user_id` 拉取我的粉丝列表（60s 缓存，支持 `refresh=1` / `force=1` 绕过）。
pub async fn get_fan_messages(
    State(state): State<AppState>,
    Query(q): Query<FanMessagesQuery>,
) -> ApiResult<Page<UserSearchItem>> {
    let Some(acc) = optional_account(&state, q.account_id.as_deref()).await? else {
        return ok_json(Page {
            items: Vec::new(),
            has_more: false,
        });
    };
    let uid = if acc.account.user_id > 0 {
        acc.account.user_id
    } else {
        state
            .tieba
            .get_self_info(&acc.bduss, acc.stoken.as_deref())
            .await
            .map_err(|e| map_tieba_err("获取当前账号信息失败", e))?
            .user_id
    };
    if uid <= 0 {
        return ok_json(Page {
            items: Vec::new(),
            has_more: false,
        });
    }
    let page = q.page.unwrap_or(1).max(1);
    if q.force_refresh == Some(true)
        || is_truthy_flag(q.refresh.as_deref())
        || is_truthy_flag(q.force.as_deref())
    {
        state
            .read_cache
            .invalidate_user_fans(uid, page, Some(&acc.bduss));
    }
    // 并发拉取粉丝列表与当前账号第 1 页关注列表（两者均享 60s 缓存），
    // 冷启免除串行 RTT 瀑布，暖命中 < 5ms。
    let (fans_res, _) = tokio::join!(
        state.tieba.get_user_fans(uid, page, Some(&acc.bduss)),
        async {
            let _ = state
                .tieba
                .get_user_follows(uid, 1, Some(&acc.bduss))
                .await;
        }
    );
    let mut res = fans_res.map_err(|e| map_tieba_err("加载我的粉丝列表失败", e))?;
    crate::routes::users::enrich_followed_status(&state, Some(&acc), &mut res.items).await;
    ok_json(res)
}
