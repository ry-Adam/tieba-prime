use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use tieba_prime_domain::*;
use tieba_prime_tieba::ModeratorCheck;

use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

use super::{map_tieba_read_error, map_tieba_write_error};

pub async fn list_forums(State(state): State<AppState>) -> ApiResult<Vec<Value>> {
    let forums = state.store.list_forums().await?;
    let intervals = state.store.list_forum_patrol_intervals().await?;
    let mut out = Vec::with_capacity(forums.len());
    for f in forums {
        let interval = intervals.get(&f.fid).copied().unwrap_or(180);
        let mut val = serde_json::to_value(f).map_err(|e| ApiError::internal(e.to_string()))?;
        if let Some(obj) = val.as_object_mut() {
            obj.insert("patrol_interval_secs".to_string(), json!(interval));
        }
        out.push(val);
    }
    ok_json(out)
}

#[derive(Debug, Deserialize)]
pub struct BindForumRequest {
    pub fname: String,
    pub account_id: Option<String>,
    pub is_pinned: Option<bool>,
}

pub async fn bind_forum(
    State(state): State<AppState>,
    Json(req): Json<BindForumRequest>,
) -> ApiResult<Forum> {
    let fname = req.fname.trim();
    if fname.is_empty() {
        return Err(ApiError::bad_request("请输入贴吧名称"));
    }
    // 没有账号也可以先添加贴吧浏览；指定了账号则严格使用该账号
    let (acc_id, bduss, stoken) = state
        .auth_tuple_or_guest(req.account_id.as_deref())
        .await?;
    let (mut forum, check) = state
        .tieba
        .resolve_forum_checked(fname, &bduss, stoken.as_deref())
        .await
        .map_err(|e| ApiError::bad_request(format!("未找到贴吧「{fname}」：{e}")))?;
    let existing = state.store.get_forum(forum.fid).await?;
    forum.is_pinned = req
        .is_pinned
        .or(existing.as_ref().map(|f| f.is_pinned))
        .unwrap_or(true);
    forum.managed_by_account_id = acc_id.clone();
    forum.bawu_role = check.confirmed_role().unwrap_or(BawuRole::None);
    forum.mod_check_status = match &check {
        ModeratorCheck::Confirmed(_) => ModCheckStatus::Confirmed,
        ModeratorCheck::Failed(_) => ModCheckStatus::Unknown,
    };
    if let Some(old) = existing {
        // 重复添加不得清掉巡检与方案设置
        forum.patrol_enabled = old.patrol_enabled;
        forum.active_preset_id = old.active_preset_id;
        // 核对失败、或以访客身份重新添加时，保留已确认过的吧务身份
        let guest = acc_id.is_none();
        if guest || check.confirmed_role().is_none() {
            forum.bawu_role = old.bawu_role;
            forum.managed_by_account_id = old.managed_by_account_id.or(acc_id);
            if guest {
                forum.mod_check_status = old.mod_check_status;
            }
        }
    }
    forum.updated_at = Utc::now();
    state.store.upsert_forum(&forum).await?;
    state.set_forum_removed(forum.fid, false).await?;
    state.invalidate_moderation_reminders_async().await;
    ok_json(forum)
}

/// 按需核验当前激活账号在指定贴吧的吧务权限（冷启动直跳申诉/吧务子页时触发）。
pub async fn verify_forum_mod(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
) -> ApiResult<Forum> {
    if fid <= 0 {
        return Err(ApiError::bad_request("无效的贴吧 fid"));
    }
    let existing = state.store.get_forum(fid).await?;
    let had_existing = existing.is_some();
    let (acc_id, bduss, stoken) = state.auth_tuple(None, false).await?;

    let mut fname = existing
        .as_ref()
        .map(|f| f.fname.trim().to_string())
        .filter(|s| !s.is_empty());

    if fname.is_none()
        && let Ok(followed) = state.tieba.get_follow_forums(&bduss).await
    {
        fname = followed
            .into_iter()
            .find(|f| f.fid == fid && !f.fname.trim().is_empty())
            .map(|f| f.fname);
    }

    let mut detail_cache: Option<Forum> = None;
    if fname.is_none()
        && let Ok(detail) = state.tieba.get_forum_detail(fid, &bduss).await
    {
        if !detail.fname.trim().is_empty() {
            fname = Some(detail.fname.clone());
        }
        detail_cache = Some(detail);
    }

    if let Some(ref name) = fname {
        match state
            .tieba
            .resolve_forum_checked(name, &bduss, stoken.as_deref())
            .await
        {
            Ok((mut forum, check)) => {
                forum.fid = fid;
                forum.managed_by_account_id = Some(acc_id.clone());
                forum.mod_check_status = match &check {
                    ModeratorCheck::Confirmed(_) => ModCheckStatus::Confirmed,
                    ModeratorCheck::Failed(_) => ModCheckStatus::Unknown,
                };
                if let Some(old) = existing {
                    if forum.avatar_url.is_empty() {
                        forum.avatar_url = old.avatar_url;
                    }
                    if forum.slogan.is_empty() {
                        forum.slogan = old.slogan;
                    }
                    if forum.member_num <= 0 {
                        forum.member_num = old.member_num;
                    }
                    if forum.post_num <= 0 {
                        forum.post_num = old.post_num;
                    }
                    if forum.thread_num <= 0 {
                        forum.thread_num = old.thread_num;
                    }
                    forum.is_pinned = old.is_pinned;
                    forum.patrol_enabled = old.patrol_enabled;
                    forum.active_preset_id = old.active_preset_id;
                    if check.confirmed_role().is_none() {
                        forum.bawu_role = old.bawu_role;
                        forum.managed_by_account_id = old.managed_by_account_id.or(Some(acc_id));
                    }
                }
                forum.updated_at = Utc::now();
                // 未关注且非吧务的贴吧仅返回核验结果，不写入本地关注表
                if had_existing || forum.bawu_role != BawuRole::None {
                    state.store.upsert_forum(&forum).await?;
                    state.invalidate_moderation_reminders_async().await;
                }
                return ok_json(forum);
            }
            Err(err) => {
                tracing::warn!(
                    fid,
                    fname = %name,
                    error = %err,
                    "resolve_forum_checked 失败，自动降级至按 fid 的吧务名单核验"
                );
            }
        }
    }

    // 兜底：无法解析吧名或 resolve_forum_checked 失败时，直接通过 fid 拉吧务名单核对当前账号身份
    if detail_cache.is_none()
        && let Ok(detail) = state.tieba.get_forum_detail(fid, &bduss).await
    {
        detail_cache = Some(detail);
    }
    let account = state
        .store
        .list_accounts()
        .await?
        .into_iter()
        .find(|a| a.id == acc_id)
        .ok_or_else(|| ApiError::not_found("未找到当前账号"))?;
    let bawu_members = state
        .tieba
        .get_bawu_info(fid)
        .await
        .map_err(|e| ApiError::bad_request(format!("拉取吧务名单失败：{e}")))?;
    let mut role = BawuRole::None;
    for m in &bawu_members {
        let uid_match = account.user_id > 0 && m.user_id == account.user_id;
        let name_match = !account.user_name.is_empty()
            && !m.user_name.is_empty()
            && m.user_name.eq_ignore_ascii_case(&account.user_name);
        let portrait_match = !account.portrait.is_empty()
            && !m.portrait.is_empty()
            && account.portrait == m.portrait;
        if uid_match || name_match || portrait_match {
            role = m.role;
            break;
        }
    }
    let pick_str = |detail_val: Option<&str>, old_val: Option<&str>| -> String {
        detail_val
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| old_val.map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or_default()
            .to_string()
    };
    let pick_pos = |detail_val: Option<i64>, old_val: Option<i64>| -> i64 {
        detail_val
            .filter(|&v| v > 0)
            .or_else(|| old_val.filter(|&v| v > 0))
            .unwrap_or(0)
    };
    let d_ref = detail_cache.as_ref();
    let e_ref = existing.as_ref();
    let detail_placeholder = d_ref.is_some_and(|d| {
        tieba_prime_domain::is_placeholder_forum_stats(
            (d.post_num > 0).then_some(d.post_num),
            (d.thread_num > 0).then_some(d.thread_num),
        )
    });
    let old_placeholder = e_ref.is_some_and(|f| {
        tieba_prime_domain::is_placeholder_forum_stats(
            (f.post_num > 0).then_some(f.post_num),
            (f.thread_num > 0).then_some(f.thread_num),
        )
    });
    let now = Utc::now();
    let forum = Forum {
        fid,
        fname: pick_str(d_ref.map(|d| d.fname.as_str()), fname.as_deref().or(e_ref.map(|f| f.fname.as_str()))),
        avatar_url: pick_str(
            d_ref.map(|d| d.avatar_url.as_str()),
            e_ref.map(|f| f.avatar_url.as_str()),
        ),
        slogan: pick_str(
            d_ref.map(|d| d.slogan.as_str()),
            e_ref.map(|f| f.slogan.as_str()),
        ),
        member_num: pick_pos(d_ref.map(|d| d.member_num), e_ref.map(|f| f.member_num)),
        post_num: pick_pos(
            d_ref.filter(|_| !detail_placeholder).map(|d| d.post_num),
            e_ref.filter(|_| !old_placeholder).map(|f| f.post_num),
        ),
        thread_num: pick_pos(
            d_ref.filter(|_| !detail_placeholder).map(|d| d.thread_num),
            e_ref.filter(|_| !old_placeholder).map(|f| f.thread_num),
        ),
        nav_tabs: d_ref
            .filter(|d| !d.nav_tabs.is_empty())
            .map(|d| d.nav_tabs.clone())
            .or_else(|| e_ref.map(|f| f.nav_tabs.clone()))
            .unwrap_or_default(),
        managed_by_account_id: Some(acc_id),
        bawu_role: role,
        mod_check_status: ModCheckStatus::Confirmed,
        is_pinned: existing.as_ref().map(|f| f.is_pinned).unwrap_or(false),
        patrol_enabled: existing.as_ref().map(|f| f.patrol_enabled).unwrap_or(false),
        active_preset_id: existing.and_then(|f| f.active_preset_id),
        updated_at: now,
    };
    if !forum.fname.is_empty() && (had_existing || forum.bawu_role != BawuRole::None) {
        state.store.upsert_forum(&forum).await?;
        state.invalidate_moderation_reminders_async().await;
    }
    ok_json(forum)
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

#[derive(Debug, Deserialize)]
pub struct PatchForumRequest {
    pub is_pinned: Option<bool>,
    pub patrol_enabled: Option<bool>,
    pub patrol_interval_secs: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub active_preset_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub managed_by_account_id: Option<Option<String>>,
}

pub async fn patch_forum(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<PatchForumRequest>,
) -> ApiResult<Value> {
    let mut forum = state
        .store
        .get_forum(fid)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该贴吧"))?;
    if let Some(p) = req.is_pinned {
        forum.is_pinned = p;
    }
    if let Some(pe) = req.patrol_enabled {
        forum.patrol_enabled = pe;
        if pe {
            state.patrol_notify.notify_one();
        }
    }
    if let Some(ap) = req.active_preset_id {
        forum.active_preset_id = ap;
    }
    if let Some(ma) = req.managed_by_account_id {
        forum.managed_by_account_id = ma;
    }
    forum.updated_at = Utc::now();
    state.store.upsert_forum(&forum).await?;
    state.invalidate_moderation_reminders_async().await;
    let interval = if let Some(secs) = req.patrol_interval_secs {
        let clamped = secs.clamp(60, 3600);
        state.store.set_forum_patrol_interval(fid, clamped).await?;
        state.patrol_notify.notify_one();
        clamped
    } else {
        state.store.get_forum_patrol_interval(fid).await?
    };
    let mut val = serde_json::to_value(forum).map_err(|e| ApiError::internal(e.to_string()))?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert("patrol_interval_secs".to_string(), json!(interval));
    }
    ok_json(val)
}

pub async fn delete_forum(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
) -> ApiResult<Value> {
    let deleted = state.store.delete_forum(fid).await?;
    // 记住用户的选择，下次登录自动导入时不再加回
    state.set_forum_removed(fid, true).await?;
    state.invalidate_moderation_reminders_async().await;
    ok_json(json!({ "deleted": deleted }))
}


pub async fn set_forum_follow(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
    Json(req): Json<ForumFollowRequest>,
) -> ApiResult<ForumFollowResult> {
    if fid <= 0 {
        return Err(ApiError::bad_request("贴吧编号无效"));
    }
    let (_, bduss, stoken) = state
        .auth_tuple_or_guest(req.account_id.as_deref())
        .await?;
    if bduss.trim().is_empty() {
        return Err(ApiError::unauthorized("请先登录贴吧账号后再关注贴吧"));
    }
    let fname = if req.fname.trim().is_empty() {
        state
            .store
            .list_forums()
            .await
            .ok()
            .and_then(|fs| fs.into_iter().find(|f| f.fid == fid).map(|f| f.fname))
            .unwrap_or_default()
    } else {
        req.fname.trim().trim_end_matches('吧').trim().to_string()
    };
    let res = state
        .tieba
        .set_forum_follow(fid, &fname, req.follow, &bduss, stoken.as_deref())
        .await
        .map_err(|e| {
            map_tieba_write_error(
                if req.follow {
                    "关注贴吧失败"
                } else {
                    "取消关注失败"
                },
                e,
            )
        })?;
    ok_json(res)
}

#[derive(Debug, Deserialize)]
pub struct SearchForumsQuery {
    pub q: String,
    #[serde(default)]
    pub account_id: Option<String>,
}

pub async fn search_forums(
    State(state): State<AppState>,
    Query(q): Query<SearchForumsQuery>,
) -> ApiResult<ForumSearchResponse> {
    let query = q.q.trim().to_string();
    if query.is_empty() {
        return ok_json(ForumSearchResponse {
            query,
            items: Vec::new(),
        });
    }
    let (_, bduss, _) = state
        .auth_tuple_or_guest(q.account_id.as_deref())
        .await?;
    let bduss_opt = (!bduss.trim().is_empty()).then_some(bduss.as_str());
    let (found, remote_forums) = tokio::join!(
        state.tieba.search_forums(&query, bduss_opt),
        async {
            match bduss_opt {
                Some(b) => state.tieba.get_follow_forums(b).await.unwrap_or_default(),
                None => Vec::new(),
            }
        }
    );
    let mut items = found.map_err(|e| map_tieba_read_error("搜吧失败", e))?;
    let mut followed_fids = std::collections::HashSet::new();
    let mut followed_names = std::collections::HashSet::new();
    if let Ok(local_forums) = state.store.list_forums().await {
        for f in local_forums {
            if f.fid > 0 {
                followed_fids.insert(f.fid);
            }
            if !f.fname.trim().is_empty() {
                followed_names.insert(f.fname.trim().trim_end_matches('吧').to_lowercase());
            }
        }
    }
    for f in remote_forums {
        if f.fid > 0 {
            followed_fids.insert(f.fid);
        }
        if !f.fname.trim().is_empty() {
            followed_names.insert(f.fname.trim().trim_end_matches('吧').to_lowercase());
        }
    }
    for item in &mut items {
        let name_key = item.fname.trim().trim_end_matches('吧').to_lowercase();
        if (item.fid > 0 && followed_fids.contains(&item.fid)) || followed_names.contains(&name_key)
        {
            item.is_followed = true;
        }
    }
    ok_json(ForumSearchResponse { query, items })
}

