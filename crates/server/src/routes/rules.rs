use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use tieba_prime_domain::*;
use tieba_prime_engine::{
    DEFAULT_REPLAY_MODEL_CALLS, LlmClient, MAX_REPLAY_ITEMS, MAX_REPLAY_MODEL_CALLS,
    ResolvedProvider, RuleEngine, builtin_scenario_templates, validate_user_regex,
};
use uuid::Uuid;

use crate::routes::{ApiError, ApiResult, ensure_strict_auth, ok_json};
use crate::state::{AppState, validate_preset_regexes};

fn validate_lore_regexes(entry: &LoreEntry) -> Result<(), ApiError> {
    if !entry.is_regex {
        return Ok(());
    }
    for pattern in entry
        .primary_keywords
        .iter()
        .chain(&entry.secondary_keywords)
        .filter(|p| !p.trim().is_empty())
    {
        validate_user_regex(pattern).map_err(|e| {
            ApiError::bad_request(format!("词条「{}」中的正则无法使用：{e}", entry.title))
        })?;
    }
    Ok(())
}

fn validate_cleaner_regex(cleaner: &TextCleaner) -> Result<(), ApiError> {
    if cleaner.is_regex {
        validate_user_regex(&cleaner.pattern).map_err(|e| {
            ApiError::bad_request(format!("清洗规则「{}」无法使用：{e}", cleaner.name))
        })?;
    }
    Ok(())
}

// -----------------------------------------------------------------------------
// 策略方案
// -----------------------------------------------------------------------------

pub async fn list_presets(State(state): State<AppState>) -> ApiResult<Vec<RulePreset>> {
    ok_json(state.store.list_rule_presets().await?)
}

pub async fn upsert_preset(
    State(state): State<AppState>,
    Json(mut preset): Json<RulePreset>,
) -> ApiResult<RulePreset> {
    if preset.id.trim().is_empty() {
        preset.id = Uuid::new_v4().to_string();
    }
    validate_preset_regexes(&preset).map_err(ApiError::bad_request)?;
    preset.updated_at = Utc::now();
    state.store.upsert_rule_preset(&preset).await?;
    state.rule_engine.invalidate_preset_cache(&preset.id);
    ok_json(preset)
}

pub async fn update_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut preset): Json<RulePreset>,
) -> ApiResult<RulePreset> {
    preset.id = id;
    validate_preset_regexes(&preset).map_err(ApiError::bad_request)?;
    preset.updated_at = Utc::now();
    state.store.upsert_rule_preset(&preset).await?;
    state.rule_engine.invalidate_preset_cache(&preset.id);
    ok_json(preset)
}

pub async fn delete_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let deleted = state.store.delete_rule_preset(&id).await?;
    state.rule_engine.invalidate_preset_cache(&id);
    ok_json(json!({ "deleted": deleted }))
}

// -----------------------------------------------------------------------------
// 吧规词库
// -----------------------------------------------------------------------------

pub async fn list_lore(State(state): State<AppState>) -> ApiResult<Vec<LoreEntry>> {
    ok_json(state.store.list_lore_entries().await?)
}

async fn mark_builtin_modified_if_needed(
    state: &AppState,
    entry: &mut LoreEntry,
) -> Result<(), ApiError> {
    if let Some(prev) = state
        .store
        .list_lore_entries()
        .await?
        .into_iter()
        .find(|e| e.id == entry.id)
    {
        if prev.pack_id.is_some() {
            if entry.pack_id.is_none() {
                entry.pack_id = prev.pack_id;
            }
            if entry.builtin_version == 0 {
                entry.builtin_version = prev.builtin_version;
            }
            entry.user_modified = true;
        }
    } else if entry.pack_id.is_some() {
        entry.user_modified = true;
    }
    Ok(())
}

pub async fn upsert_lore(
    State(state): State<AppState>,
    Json(mut entry): Json<LoreEntry>,
) -> ApiResult<LoreEntry> {
    if entry.id.trim().is_empty() {
        entry.id = Uuid::new_v4().to_string();
    }
    validate_lore_regexes(&entry)?;
    mark_builtin_modified_if_needed(&state, &mut entry).await?;
    entry.updated_at = Utc::now();
    state.store.upsert_lore_entry(&entry).await?;
    state.clear_decision_caches();
    ok_json(entry)
}

pub async fn update_lore(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut entry): Json<LoreEntry>,
) -> ApiResult<LoreEntry> {
    entry.id = id;
    validate_lore_regexes(&entry)?;
    mark_builtin_modified_if_needed(&state, &mut entry).await?;
    entry.updated_at = Utc::now();
    state.store.upsert_lore_entry(&entry).await?;
    state.clear_decision_caches();
    ok_json(entry)
}

pub async fn delete_lore(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let deleted = state.store.delete_lore_entry(&id).await?;
    state.clear_decision_caches();
    ok_json(json!({ "deleted": deleted }))
}

// -----------------------------------------------------------------------------
// 文本清洗
// -----------------------------------------------------------------------------

pub async fn list_cleaners(State(state): State<AppState>) -> ApiResult<Vec<TextCleaner>> {
    ok_json(state.store.list_text_cleaners().await?)
}

pub async fn upsert_cleaner(
    State(state): State<AppState>,
    Json(mut cleaner): Json<TextCleaner>,
) -> ApiResult<TextCleaner> {
    if cleaner.id.trim().is_empty() {
        cleaner.id = Uuid::new_v4().to_string();
    }
    validate_cleaner_regex(&cleaner)?;
    state.store.upsert_text_cleaner(&cleaner).await?;
    state.clear_decision_caches();
    ok_json(cleaner)
}

pub async fn update_cleaner(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut cleaner): Json<TextCleaner>,
) -> ApiResult<TextCleaner> {
    cleaner.id = id;
    validate_cleaner_regex(&cleaner)?;
    state.store.upsert_text_cleaner(&cleaner).await?;
    state.clear_decision_caches();
    ok_json(cleaner)
}

pub async fn delete_cleaner(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let deleted = state.store.delete_text_cleaner(&id).await?;
    state.clear_decision_caches();
    ok_json(json!({ "deleted": deleted }))
}

// -----------------------------------------------------------------------------
// 规则包导出 / 导入 & 巡检状态控制
// -----------------------------------------------------------------------------

pub async fn export_rules(State(state): State<AppState>) -> ApiResult<Value> {
    let presets = state.store.list_rule_presets().await?;
    let lore = state.store.list_lore_entries().await?;
    let cleaners = state.store.list_text_cleaners().await?;
    ok_json(json!({
        "version": 1,
        "exported_at": Utc::now(),
        "presets": presets,
        "lore": lore,
        "cleaners": cleaners,
    }))
}

#[derive(Debug, Deserialize)]
pub struct ImportRulesRequest {
    pub version: Option<u32>,
    #[serde(default)]
    pub presets: Vec<RulePreset>,
    #[serde(default)]
    pub lore: Vec<LoreEntry>,
    #[serde(default)]
    pub cleaners: Vec<TextCleaner>,
}

const MAX_IMPORT_ITEMS_PER_SECTION: usize = 200;

fn is_protected_builtin_id(id: &str) -> bool {
    let trimmed = id.trim();
    trimmed.starts_with("builtin-")
        || trimmed.starts_with("preset-builtin-")
        || trimmed.starts_with("lore-builtin-")
        || trimmed.starts_with("cleaner-builtin-")
        || matches!(
            trimmed,
            "default-standard"
                | "default-strict"
                | "default-loose"
                | "default-ad-filter"
                | "default-harassment"
        )
}

pub async fn import_rules(
    State(state): State<AppState>,
    Json(req): Json<ImportRulesRequest>,
) -> ApiResult<Value> {
    if let Some(v) = req.version
        && v != 1
    {
        return Err(ApiError::bad_request(format!("不支持的规则包版本：{v}")));
    }
    const MAX_RAW_IMPORT_ITEMS: usize = 2000;
    let raw_total = req.presets.len() + req.lore.len() + req.cleaners.len();
    if raw_total > MAX_RAW_IMPORT_ITEMS {
        return Err(ApiError::bad_request(format!(
            "单次导入原始条目过多（{raw_total} > {MAX_RAW_IMPORT_ITEMS}），请分批导入"
        )));
    }
    // 跳过内置条目（禁止导入覆盖内置规则/术语/清洗器），保留导出→导入全量备份的无缝往返
    let existing_builtin_lore: std::collections::HashSet<String> = state
        .store
        .list_lore_entries()
        .await?
        .into_iter()
        .filter(|l| l.builtin_version > 0 || is_protected_builtin_id(&l.id))
        .map(|l| l.id)
        .collect();

    let now = Utc::now();
    let mut skipped_builtins: usize = 0;

    let mut presets = Vec::with_capacity(req.presets.len());
    for mut preset in req.presets {
        if is_protected_builtin_id(&preset.id) {
            skipped_builtins += 1;
            continue;
        }
        validate_preset_regexes(&preset).map_err(ApiError::bad_request)?;
        if preset.id.trim().is_empty() {
            preset.id = Uuid::new_v4().to_string();
        }
        preset.updated_at = now;
        presets.push(preset);
    }

    let mut lore = Vec::with_capacity(req.lore.len());
    for mut entry in req.lore {
        if entry.builtin_version > 0
            || is_protected_builtin_id(&entry.id)
            || existing_builtin_lore.contains(&entry.id)
        {
            skipped_builtins += 1;
            continue;
        }
        validate_lore_regexes(&entry)?;
        if entry.id.trim().is_empty() {
            entry.id = Uuid::new_v4().to_string();
        }
        entry.builtin_version = 0;
        entry.updated_at = now;
        lore.push(entry);
    }

    let mut cleaners = Vec::with_capacity(req.cleaners.len());
    for mut cleaner in req.cleaners {
        if is_protected_builtin_id(&cleaner.id) {
            skipped_builtins += 1;
            continue;
        }
        validate_cleaner_regex(&cleaner)?;
        if cleaner.id.trim().is_empty() {
            cleaner.id = Uuid::new_v4().to_string();
        }
        cleaners.push(cleaner);
    }

    let total_items = presets.len() + lore.len() + cleaners.len();
    if presets.len() > MAX_IMPORT_ITEMS_PER_SECTION
        || lore.len() > MAX_IMPORT_ITEMS_PER_SECTION
        || cleaners.len() > MAX_IMPORT_ITEMS_PER_SECTION
        || total_items > MAX_IMPORT_ITEMS_PER_SECTION * 3
    {
        return Err(ApiError::bad_request(format!(
            "单次导入自定义条目上限为每类 {MAX_IMPORT_ITEMS_PER_SECTION} 条，请分批导入"
        )));
    }

    let (imported_presets, imported_lore, imported_cleaners) = state
        .store
        .import_rules_atomic(&presets, &lore, &cleaners)
        .await?;
    state.clear_decision_caches();
    ok_json(json!({
        "imported_presets": imported_presets,
        "imported_lore": imported_lore,
        "imported_cleaners": imported_cleaners,
        "skipped_builtins": skipped_builtins,
    }))
}

pub async fn patrol_status(State(state): State<AppState>) -> ApiResult<Value> {
    let presets = state.store.list_rule_presets().await?;
    let snapshot = state.breaker.snapshot(Utc::now());
    let mut cb_by_fid: std::collections::BTreeMap<i64, (usize, usize, bool)> =
        std::collections::BTreeMap::new();
    for (key, count) in snapshot {
        let (preset_id, fid) = match key.rsplit_once(':') {
            Some((p, f)) => (p.to_string(), f.parse::<i64>().unwrap_or(0)),
            None => (String::new(), key.parse::<i64>().unwrap_or(0)),
        };
        let threshold = presets
            .iter()
            .find(|p| p.id == preset_id)
            .map(|p| p.max_actions_per_10min as usize)
            .unwrap_or(10);
        let tripped = threshold > 0 && count >= threshold;
        let entry = cb_by_fid.entry(fid).or_insert((0, threshold, false));
        if count > entry.0 || (tripped && !entry.2) {
            entry.0 = count;
            entry.1 = threshold;
        }
        entry.2 |= tripped;
    }
    let mut circuit_breakers = serde_json::Map::new();
    for (fid, (count, threshold, tripped)) in cb_by_fid {
        circuit_breakers.insert(
            fid.to_string(),
            json!({
                "tripped": tripped,
                "count": count,
                "threshold": threshold,
                "window_secs": 600,
            }),
        );
    }
    let recent_runs = state.store.list_patrol_runs(30).await?;
    ok_json(json!({
        "paused": state.is_patrol_paused(),
        "circuit_breakers": circuit_breakers,
        "recent_runs": recent_runs,
    }))
}

#[derive(Debug, Deserialize)]
pub struct PausePatrolRequest {
    pub paused: bool,
}

pub async fn pause_patrol(
    State(state): State<AppState>,
    Json(req): Json<PausePatrolRequest>,
) -> ApiResult<Value> {
    state.set_patrol_paused(req.paused).await?;
    ok_json(json!({ "paused": req.paused }))
}

pub async fn reset_patrol_circuit_breaker(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
) -> ApiResult<Value> {
    let reset_count = state.breaker.reset_forum(fid);
    ok_json(json!({ "fid": fid, "reset_count": reset_count }))
}

// -----------------------------------------------------------------------------
// 规则试跑 & 巡检
// -----------------------------------------------------------------------------

pub async fn test_rule(
    State(state): State<AppState>,
    Json(mut req): Json<RuleTestRequest>,
) -> ApiResult<RuleTestResult> {
    if req.fid.is_none() && !req.forum_name.trim().is_empty() {
        let needle = req.forum_name.trim().trim_end_matches('吧');
        if let Ok(forums) = state.store.list_forums().await
            && let Some(found) = forums
                .into_iter()
                .find(|f| f.fname.trim().trim_end_matches('吧') == needle)
        {
            req.fid = Some(found.fid);
        }
    }
    let preset = if let Some(over) = req.preset_override.clone() {
        validate_preset_regexes(&over).map_err(ApiError::bad_request)?;
        over
    } else if let Some(pid) = req.preset_id.as_deref() {
        state
            .store
            .get_rule_preset(pid)
            .await?
            .ok_or_else(|| ApiError::not_found("未找到指定的策略方案"))?
    } else {
        state
            .store
            .list_rule_presets()
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::bad_request("当前没有可用策略方案"))?
    };

    let cleaners = state.store.list_text_cleaners().await?;
    let lore = state.store.list_lore_entries().await?;
    let routed = if req.run_model {
        let role = if preset.model_role.is_empty() {
            "fast"
        } else {
            preset.model_role.as_str()
        };
        state
            .build_routed_llm_for_role(role, None)
            .await
            .ok()
            .flatten()
    } else {
        None
    };

    let res = RuleEngine::test_rule(
        &req,
        &preset,
        &cleaners,
        &lore,
        routed.as_ref().map(|(adapter, _)| adapter.as_ref()),
        routed.as_ref().map(|(_, primary)| primary),
    )
    .await
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    ok_json(res)
}

// -----------------------------------------------------------------------------
// 场景模板、就地「验一下」与近期帖子回放（均为只读，不会执行任何处置）
// -----------------------------------------------------------------------------

/// 「验一下」单次文字总量上限（标题 + 正文 + 上级内容 + 标签等）
const MAX_INSPECT_TEXT_BYTES: usize = 32 * 1024;

pub async fn list_templates() -> ApiResult<Vec<RuleScenarioTemplate>> {
    ok_json(builtin_scenario_templates())
}

async fn preset_by_id(state: &AppState, id: &str) -> Result<RulePreset, ApiError> {
    state
        .store
        .get_rule_preset(id)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到指定的策略方案"))
}

/// 依次取：请求中的临时方案 → 指定编号 → 本吧正在使用的方案 → 启用中的本吧/全局巡检方案 → 任意本吧/全局巡检方案 → 启用中的本吧/全局方案 → 第一套方案
async fn pick_preset(
    state: &AppState,
    fid: i64,
    preset_override: Option<RulePreset>,
    preset_id: Option<&str>,
) -> Result<RulePreset, ApiError> {
    let preset = if let Some(over) = preset_override {
        over
    } else if let Some(id) = preset_id.filter(|s| !s.trim().is_empty()) {
        preset_by_id(state, id).await?
    } else {
        let active = state
            .store
            .get_forum(fid)
            .await?
            .and_then(|f| f.active_preset_id);
        let presets = state.store.list_rule_presets().await?;
        let matches_fid = |p: &RulePreset| p.forum_fids.is_empty() || p.forum_fids.contains(&fid);
        let pick_by = |predicate: &dyn Fn(&RulePreset) -> bool| {
            presets
                .iter()
                .find(|p| predicate(p) && p.forum_fids.contains(&fid))
                .or_else(|| presets.iter().find(|p| predicate(p) && matches_fid(p)))
        };
        presets
            .iter()
            .find(|p| Some(&p.id) == active.as_ref())
            .or_else(|| pick_by(&|p| p.enabled && p.scope == RuleScope::ForumPatrol))
            .or_else(|| pick_by(&|p| p.scope == RuleScope::ForumPatrol))
            .or_else(|| pick_by(&|p| p.enabled))
            .or_else(|| presets.first())
            .cloned()
            .ok_or_else(|| ApiError::bad_request("当前没有可用策略方案"))?
    };
    validate_preset_regexes(&preset).map_err(ApiError::bad_request)?;
    let steps_len: usize = preset.steps.iter().map(|s| s.content.len()).sum();
    if preset.steps.len() > 20 || steps_len > MAX_INSPECT_TEXT_BYTES {
        return Err(ApiError::payload_too_large(
            "判定步骤过多或过长，请精简后再试",
        ));
    }
    Ok(preset)
}

async fn model_for_preset(
    state: &AppState,
    preset: &RulePreset,
) -> Option<(std::sync::Arc<dyn LlmClient>, ResolvedProvider)> {
    let role = if preset.model_role.is_empty() {
        "fast"
    } else {
        preset.model_role.as_str()
    };
    state
        .build_routed_llm_for_role(role, None)
        .await
        .ok()
        .flatten()
}

/// 判断昵称是否命中贴吧吧务名单
fn author_name_in_bawu_roster(
    author_name: &str,
    members: Option<&[tieba_prime_tieba::BawuMember]>,
) -> bool {
    let trimmed = author_name.trim();
    if trimmed.is_empty() {
        return false;
    }
    members.is_some_and(|list| {
        list.iter().any(|m| {
            (!m.nick_name.is_empty() && m.nick_name == trimmed)
                || (!m.user_name.is_empty() && m.user_name == trimmed)
        })
    })
}

/// 单次回放请求内的帖子页缓存（避免同一主题下多条楼层重复拉取首页与翻页）
#[derive(Default)]
struct ReplayThreadCache {
    threads: std::collections::HashMap<i64, CachedThreadPages>,
}

struct CachedThreadPages {
    thread_author: AuthorBrief,
    total_pages: u32,
    pages_fetched: std::collections::HashSet<u32>,
    posts_by_pid: std::collections::HashMap<i64, AuthorBrief>,
    exhausted: bool,
}

impl ReplayThreadCache {
    async fn lookup_author(
        &mut self,
        state: &AppState,
        tid: i64,
        pid: Option<i64>,
        bduss: &str,
    ) -> Option<AuthorBrief> {
        if let std::collections::hash_map::Entry::Vacant(e) = self.threads.entry(tid) {
            let first = state.tieba.get_posts(tid, 1, false, bduss).await.ok()?;
            let mut pages_fetched = std::collections::HashSet::new();
            pages_fetched.insert(1);
            let mut posts_by_pid = std::collections::HashMap::new();
            for p in &first.posts {
                posts_by_pid.insert(p.pid, p.author.clone());
            }
            let max_page = first.total_pages.min(10);
            e.insert(CachedThreadPages {
                thread_author: first.thread.author,
                total_pages: max_page,
                pages_fetched,
                posts_by_pid,
                exhausted: max_page <= 1,
            });
        }

        let entry = self.threads.get_mut(&tid)?;
        let Some(target_pid) = pid else {
            return Some(entry.thread_author.clone());
        };
        if let Some(author) = entry.posts_by_pid.get(&target_pid) {
            return Some(author.clone());
        }
        if entry.exhausted {
            return None;
        }
        for page_num in 2..=entry.total_pages {
            if entry.pages_fetched.contains(&page_num) {
                continue;
            }
            let Ok(page) = state.tieba.get_posts(tid, page_num, false, bduss).await else {
                entry.exhausted = true;
                return None;
            };
            entry.pages_fetched.insert(page_num);
            for p in page.posts {
                entry.posts_by_pid.insert(p.pid, p.author);
            }
            if let Some(author) = entry.posts_by_pid.get(&target_pid) {
                return Some(author.clone());
            }
        }
        entry.exhausted = true;
        None
    }
}

/// 在帖子首页及后续有限页中查找作者并核对是否受保护；查不到时返回 `None`
async fn lookup_protected_author(
    state: &AppState,
    fid: i64,
    tid: i64,
    pid: Option<i64>,
    members: Option<&[tieba_prime_tieba::BawuMember]>,
    thread_cache: Option<&mut ReplayThreadCache>,
) -> Option<bool> {
    let (_, bduss, _) = state.auth_tuple_or_guest(None).await.ok()?;
    let mut local_cache;
    let cache = match thread_cache {
        Some(c) => c,
        None => {
            local_cache = ReplayThreadCache::default();
            &mut local_cache
        }
    };
    let found_author = cache.lookup_author(state, tid, pid, &bduss).await?;
    let owned_members;
    let roster = match members {
        Some(list) => Some(list),
        None => {
            owned_members = state.tieba.get_bawu_info(fid).await.ok();
            owned_members.as_deref()
        }
    };
    Some(
        state
            .is_protected_author(&found_author.portrait, found_author.is_bawu, roster)
            .await
            .0,
    )
}

pub async fn inspect_item(
    State(state): State<AppState>,
    Json(mut req): Json<InspectItemRequest>,
) -> ApiResult<InspectItemResponse> {
    ensure_strict_auth(&state)?;
    let text_bytes = req.thread_title.len()
        + req.content.len()
        + req.parent_content.as_deref().map_or(0, str::len)
        + req.author_name.len()
        + req.author_ip.len()
        + req.forum_name.len()
        + req.user_tags.iter().map(String::len).sum::<usize>();
    if text_bytes > MAX_INSPECT_TEXT_BYTES {
        return Err(ApiError::payload_too_large(
            "内容过长，单次最多检查约 1 万个汉字",
        ));
    }
    let preset = pick_preset(
        &state,
        req.fid,
        req.preset_override.take(),
        req.preset_id.as_deref(),
    )
    .await?;
    let members = state.tieba.get_bawu_info(req.fid).await.ok();
    if author_name_in_bawu_roster(&req.author_name, members.as_deref()) {
        req.is_protected_user = true;
    }
    if let Some(tid) = req.tid.filter(|t| *t > 0)
        && let Some(protected) =
            lookup_protected_author(&state, req.fid, tid, req.pid, members.as_deref(), None).await
    {
        req.is_protected_user |= protected;
    }

    let cleaners = state.store.list_text_cleaners().await?;
    let lore = state.store.list_lore_entries().await?;
    let forum_profile = if req.fid > 0 {
        state
            .store
            .get_forum_analysis_profile(req.fid)
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let routed = if req.run_model {
        model_for_preset(&state, &preset).await
    } else {
        None
    };
    let mut note = (req.run_model && routed.is_none())
        .then_some("还没有可用的模型，以下只是初筛结果");
    let now = Utc::now();
    let cache = Some(state.replay_cache.as_ref());
    let first = tieba_prime_engine::inspect_single_content_with_profile(
        &req,
        &preset,
        &cleaners,
        &lore,
        forum_profile.as_ref(),
        cache,
        routed.as_ref().map(|(c, _)| c.as_ref()),
        routed.as_ref().map(|(_, p)| p),
        now,
    )
    .await;
    let mut res = match first {
        Ok(res) => res,
        Err(err) => {
            // 模型出错时仍给出初筛结果，并明确说明没有复核
            tracing::warn!("单条智能复核失败，改为只返回初筛结果：{err}");
            note = Some("智能复核没有成功，以下只是初筛结果");
            req.run_model = false;
            tieba_prime_engine::inspect_single_content_with_profile(
                &req,
                &preset,
                &cleaners,
                &lore,
                forum_profile.as_ref(),
                cache,
                None,
                None,
                now,
            )
            .await
            .map_err(|e| ApiError::internal(format!("检查失败：{e}")))?
        }
    };
    if let Some(detail) = note.filter(|_| res.awaiting_model_review) {
        res.traces.push(InspectTraceHit {
            stage: "model".to_string(),
            label: "未做智能复核".to_string(),
            detail: detail.to_string(),
        });
    }
    ok_json(res)
}

pub async fn replay_forum(
    State(state): State<AppState>,
    Json(mut req): Json<ReplayForumRequest>,
) -> ApiResult<ReplayForumResponse> {
    ensure_strict_auth(&state)?;
    let limit = req.limit.unwrap_or(MAX_REPLAY_ITEMS);
    if limit == 0 || limit > MAX_REPLAY_ITEMS || req.items.len() > MAX_REPLAY_ITEMS {
        return Err(ApiError::bad_request(format!(
            "单次最多回放 {MAX_REPLAY_ITEMS} 条帖子"
        )));
    }
    let max_calls = req
        .max_model_calls
        .map_or(DEFAULT_REPLAY_MODEL_CALLS, |v| v as usize);
    if max_calls > MAX_REPLAY_MODEL_CALLS {
        return Err(ApiError::bad_request(format!(
            "单次回放最多智能复核 {MAX_REPLAY_MODEL_CALLS} 次"
        )));
    }
    let forum = state
        .store
        .get_forum(req.fid)
        .await?
        .ok_or_else(|| ApiError::not_found("未找到该贴吧，请先添加后再回放"))?;
    if req.run_model_for_changed && forum.bawu_role == BawuRole::None {
        return Err(ApiError::forbidden(
            "只有本吧吧务可以在回放中使用智能复核",
        ));
    }

    let edited_id = req.preset_override.as_ref().map(|p| p.id.clone());
    let candidate = pick_preset(
        &state,
        req.fid,
        req.preset_override.take(),
        req.preset_id.as_deref(),
    )
    .await?;
    let baseline = if let Some(over) = req.baseline_preset_override.take() {
        Some(pick_preset(&state, req.fid, Some(over), None).await?)
    } else if let Some(id) = req
        .baseline_preset_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(preset_by_id(&state, id).await?)
    } else if let Some(id) = edited_id.filter(|s| !s.is_empty()) {
        // 正在编辑已有方案：默认与已保存的版本对比
        state.store.get_rule_preset(&id).await?
    } else {
        None
    };

    // 参数全部有效后才占用次数，填错参数不会白等
    let permit = state.begin_replay(req.fid).await?.map_err(|wait| {
        ApiError::too_many_requests(
            format!("刚刚回放过本吧，请 {wait} 秒后再试"),
            wait.unsigned_abs(),
        )
    })?;

    let (_, bduss, _) = match state.auth_tuple_or_guest(None).await {
        Ok(tuple) => tuple,
        Err(err) => {
            state.rollback_replay(permit).await;
            return Err(err.into());
        }
    };
    // 优先复用 `CachedTiebaGateway` 中 60s 内已缓存的 `list_threads(fid, 1)`，避免每次试跑回放都冷拉；
    // 未命中时再拉取纯本吧按回复排序（sort = 0），并与 `get_bawu_info` 并发执行。
    let cached_recent = state.read_cache.get_cached_threads_within(
        &bduss,
        forum.fid,
        1,
        std::time::Duration::from_secs(60),
    );
    let (recent, members) = tokio::join!(
        async {
            if let Some(page) = cached_recent {
                Ok(page)
            } else {
                state
                    .tieba
                    .get_threads(forum.fid, &forum.fname, 1, 0, &bduss)
                    .await
            }
        },
        async { state.tieba.get_bawu_info(forum.fid).await.ok() }
    );
    let items = if req.items.is_empty() {
        let page = match recent {
            Ok(page) => page,
            Err(e) => {
                // 上游拉取失败导致回放尚未真正执行：释放冷却占位，避免用户白等 15 秒
                state.rollback_replay(permit).await;
                tracing::warn!(fid = forum.fid, "回放读取近期帖子失败：{e}");
                return Err(ApiError::bad_gateway(
                    "暂时读取不到本吧近期帖子，请稍后重试",
                ));
            }
        };
        let mut out = Vec::with_capacity(limit);
        for t in page.items.into_iter().filter(|t| !t.is_ad).take(limit) {
            let (is_protected_user, user_tags) = state
                .is_protected_author(&t.author.portrait, t.author.is_bawu, members.as_deref())
                .await;
            out.push(ReplayItemInput {
                tid: t.tid,
                pid: None,
                // 与正式巡检使用相同的正文拼法，保证结果一致
                content: format!("{}\n{}", t.title, t.snippet),
                thread_title: t.title,
                parent_content: None,
                content_type: "thread".to_string(),
                author_name: t.author.nick_name,
                author_level: t.author.level,
                author_ip: t.author.ip_location,
                user_tags,
                has_images: !t.images.is_empty(),
                is_protected_user,
            });
        }
        out
    } else {
        let authors = recent.map(|p| p.items).unwrap_or_default();
        let mut out = std::mem::take(&mut req.items);
        out.truncate(limit);
        let mut thread_cache = ReplayThreadCache::default();
        for item in &mut out {
            if author_name_in_bawu_roster(&item.author_name, members.as_deref()) {
                item.is_protected_user = true;
            }
            if item.pid.is_none()
                && let Some(t) = authors.iter().find(|t| t.tid == item.tid)
            {
                item.is_protected_user |= state
                    .is_protected_author(&t.author.portrait, t.author.is_bawu, members.as_deref())
                    .await
                    .0;
                continue;
            }
            if item.tid > 0
                && let Some(protected) = lookup_protected_author(
                    &state,
                    forum.fid,
                    item.tid,
                    item.pid,
                    members.as_deref(),
                    Some(&mut thread_cache),
                )
                .await
            {
                item.is_protected_user |= protected;
            }
        }
        out
    };
    let _permit = permit;

    let cleaners = state.store.list_text_cleaners().await?;
    let lore = state.store.list_lore_entries().await?;
    let forum_profile = if forum.fid > 0 {
        state
            .store
            .get_forum_analysis_profile(forum.fid)
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let routed = if req.run_model_for_changed {
        model_for_preset(&state, &candidate).await
    } else {
        None
    };
    let res = tieba_prime_engine::replay_forum_batch_with_profile(
        forum.fid,
        &forum.fname,
        &items,
        &candidate,
        baseline.as_ref(),
        &cleaners,
        &lore,
        forum_profile.as_ref(),
        req.run_model_for_changed,
        Some(max_calls),
        Some(state.replay_cache.as_ref()),
        routed.as_ref().map(|(c, _)| c.as_ref()),
        routed.as_ref().map(|(_, p)| p),
        Utc::now(),
    )
    .await
    .map_err(|e| ApiError::internal(format!("回放失败：{e}")))?;
    ok_json(res)
}

pub async fn trigger_patrol(
    State(state): State<AppState>,
    Path(fid): Path<i64>,
) -> ApiResult<crate::state::PatrolRunSummary> {
    let summary = state.run_patrol_isolated(fid).await?;
    ok_json(summary)
}

// -----------------------------------------------------------------------------
// 待审箱
// -----------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ReviewsQuery {
    pub status: Option<String>,
    pub fid: Option<i64>,
}

pub async fn list_reviews(
    State(state): State<AppState>,
    Query(q): Query<ReviewsQuery>,
) -> ApiResult<Vec<Value>> {
    ok_json(state.store.list_reviews_json(q.status.as_deref(), q.fid).await?)
}

#[derive(Debug, Deserialize)]
pub struct DecideReviewRequest {
    pub decision: String, // "approve_delete" | "approve_block" | "approve" | "dismiss" | "dismiss_add_lore" | "override"
    pub block_days: Option<u32>,
    pub reason: Option<String>,
    pub lore_title: Option<String>,
    pub lore_content: Option<String>,
}

pub async fn decide_review(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<DecideReviewRequest>,
) -> ApiResult<ReviewQueueItem> {
    let Some(mut item) = state.store.claim_review_for_decision(&id).await? else {
        return if state.store.get_review(&id).await?.is_some() {
            Err(ApiError::conflict(
                "该待审记录正在处理中或已完成处置，请勿重复操作",
            ))
        } else {
            Err(ApiError::not_found("未找到该待审记录"))
        };
    };

    match decide_review_inner(&state, &mut item, req).await {
        Ok(()) => {
            state.store.upsert_review(&item).await?;
            ok_json(item)
        }
        Err(err) => {
            let _ = state.store.release_review_claim(&id).await;
            Err(err)
        }
    }
}

async fn decide_review_inner(
    state: &AppState,
    item: &mut ReviewQueueItem,
    req: DecideReviewRequest,
) -> Result<(), ApiError> {

    match req.decision.as_str() {
        "dismiss" => {
            item.status = ReviewItemStatus::Dismissed;
        }
        "dismiss_add_lore" => {
            item.status = ReviewItemStatus::Dismissed;
            let entry = LoreEntry {
                id: Uuid::new_v4().to_string(),
                title: req
                    .lore_title
                    .unwrap_or_else(|| format!("白名单豁免：{}", item.thread_title)),
                category: "放行例外".to_string(),
                enabled: true,
                primary_keywords: vec![item.thread_title.chars().take(12).collect()],
                secondary_keywords: Vec::new(),
                secondary_logic: LoreSecondaryLogic::AndAny,
                always_active: false,
                is_regex: false,
                priority: 80,
                content: req
                    .lore_content
                    .unwrap_or_else(|| format!("此内容经人工复核判定为正常内容：{}", item.content)),
                // CR-46: 来自外部贴吧内容的豁免摘录默认不共享给 AI 助手，防间接提示注入
                shared_with_assistant: false,
                updated_at: Utc::now(),
                scope: if item.fid > 0 {
                    LoreScope::Forum
                } else {
                    LoreScope::Global
                },
                fid: (item.fid > 0).then_some(item.fid),
                ..Default::default()
            };
            state.store.upsert_lore_entry(&entry).await?;
            state.clear_decision_caches();
        }
        "approve_delete" | "approve_block" | "approve" | "override" => {
            let explicit_acc = item
                .account_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let preferred_acc = match explicit_acc {
                Some(id) => id,
                None => state
                    .store
                    .get_forum(item.fid)
                    .await?
                    .and_then(|f| f.managed_by_account_id)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        ApiError::conflict(
                            "该待审记录未关联归属账号，且对应贴吧未绑定吧务账号，已拒绝执行以防错号操作",
                        )
                    })?,
            };
            let (_, bduss, stoken) = state
                .auth_tuple(Some(&preferred_acc), true)
                .await
                .map_err(|e| ApiError::conflict(format!("待审记录归属账号不可用：{e}")))?;
            let mut action_ok = false;
            let mut action_errors: Vec<String> = Vec::new();
            if req.decision == "approve_delete"
                || req.decision == "approve"
                || req.decision == "override"
            {
                // W5 Bug #1: 删帖/删楼与封禁同样必须核验受保护目标（白名单/自己账号/本吧吧务）
                match state
                    .protected_target_reason(item.fid, &item.portrait, 0)
                    .await
                {
                    Ok(Some(reason)) => return Err(ApiError::bad_request(reason)),
                    Ok(None) => {}
                    Err(err) => {
                        return Err(ApiError::internal(format!(
                            "受保护目标核验失败，已拒绝执行删除：{err}"
                        )));
                    }
                }
                // D3-01: 楼中楼记录必须优先删除 cid，避免误删无辜父楼层 pid
                let del_res = if let Some(target_pid) = item.cid.or(item.pid) {
                    state
                        .tieba
                        .del_post(&bduss, stoken.as_deref(), item.fid, item.tid, target_pid)
                        .await
                } else {
                    state
                        .tieba
                        .del_thread(&bduss, stoken.as_deref(), item.fid, item.tid)
                        .await
                };
                match del_res {
                    Ok(()) => action_ok = true,
                    Err(e) => action_errors.push(format!("删帖失败：{e}")),
                }
            }
            if req.decision == "approve_block" || req.block_days.is_some() {
                let day = req
                    .block_days
                    .or(item.suggested_block_days)
                    .unwrap_or(1)
                    .clamp(1, 90);
                let reason = req
                    .reason
                    .clone()
                    .unwrap_or_else(|| item.reason.clone());
                match state
                    .execute_block_request(
                        &BlockRequest {
                            account_id: Some(preferred_acc.clone()),
                            fids: vec![item.fid],
                            target: item.portrait.clone(),
                            day,
                            reason,
                            flag_mode: None,
                            also_add_loop_ban: None,
                            loop_interval_hours: None,
                        },
                        "review_queue",
                    )
                    .await
                {
                    Ok(results) => {
                        if results.iter().any(|r| r.ok) {
                            action_ok = true;
                        } else {
                            let msg = results
                                .first()
                                .map(|r| r.message.clone())
                                .unwrap_or_else(|| "未知封禁错误".to_string());
                            action_errors.push(format!("封禁失败：{msg}"));
                        }
                    }
                    Err(e) => action_errors.push(format!("封禁失败：{e}")),
                }
            }
            if !action_ok {
                // CR-34: 处置动作全部失败时不得将待审项标为已通过，保持 Pending 供重试
                let detail = if action_errors.is_empty() {
                    "未执行任何有效处置动作".to_string()
                } else {
                    action_errors.join("；")
                };
                state
                    .record_audit(
                        "user",
                        "review_approve_failed",
                        &format!("{}:{}", item.fname, item.tid),
                        false,
                        &detail,
                    )
                    .await;
                return Err(ApiError::bad_request(detail));
            }
            item.status = ReviewItemStatus::Approved;
            state
                .record_audit(
                    "user",
                    "review_approve",
                    &format!("{}:{}", item.fname, item.tid),
                    true,
                    &if action_errors.is_empty() {
                        format!("人工复核处置：{}", req.decision)
                    } else {
                        format!("部分处置成功（{}）：{}", req.decision, action_errors.join("；"))
                    },
                )
                .await;
        }
        other => {
            return Err(ApiError::bad_request(format!("不支持的处理动作：{other}")));
        }
    }

    Ok(())
}
