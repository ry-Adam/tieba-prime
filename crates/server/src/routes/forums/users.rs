use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::Utc;
use serde::Deserialize;
use tieba_prime_domain::*;

use crate::routes::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct UserSearchQuery {
    pub query: Option<String>,
    pub q: Option<String>,
    pub page: Option<u32>,
    #[serde(default)]
    pub refresh: Option<String>,
    #[serde(default)]
    pub force: Option<String>,
}

fn match_source_priority(src: Option<&str>) -> u8 {
    match src {
        Some("exact") => 5,
        Some("nickname_exact") => 5,
        Some("note_alias") => 4,
        Some("former_nickname") => 3,
        Some("fuzzy") => 1,
        _ => 0,
    }
}

fn merge_user_search_item(existing: &mut UserSearchItem, incoming: UserSearchItem) {
    if existing.user_id == 0 && incoming.user_id > 0 {
        existing.user_id = incoming.user_id;
    }
    if existing.tieba_uid == 0 && incoming.tieba_uid > 0 {
        existing.tieba_uid = incoming.tieba_uid;
    }
    if tieba_prime_tieba::clean_user_name(&existing.user_name).is_empty() {
        let incoming_un = tieba_prime_tieba::clean_user_name(&incoming.user_name);
        if !incoming_un.is_empty() {
            existing.user_name = incoming_un;
        } else {
            existing.user_name.clear();
        }
    }
    if tieba_prime_tieba::is_visually_blank_name(&existing.nick_name)
        && !tieba_prime_tieba::is_visually_blank_name(&incoming.nick_name)
    {
        existing.nick_name = incoming.nick_name;
    }
    if existing.avatar_url.is_empty() && !incoming.avatar_url.is_empty() {
        existing.avatar_url = incoming.avatar_url;
    }
    if existing.intro.is_empty() && !incoming.intro.is_empty() {
        existing.intro = incoming.intro;
    }
    if incoming.fans_num > existing.fans_num {
        existing.fans_num = incoming.fans_num;
    }
    if existing.tb_age.is_empty() && !incoming.tb_age.is_empty() {
        existing.tb_age = incoming.tb_age;
    }
    if existing.ip_location.is_empty() && !incoming.ip_location.is_empty() {
        existing.ip_location = incoming.ip_location;
    }
    existing.is_followed |= incoming.is_followed;
    if incoming.match_kind == "exact" {
        existing.match_kind = "exact".to_string();
    }
    if match_source_priority(incoming.match_source.as_deref())
        > match_source_priority(existing.match_source.as_deref())
    {
        existing.match_source = incoming.match_source;
    }
    for alias in incoming.aliases {
        if !alias.is_empty() && !existing.aliases.contains(&alias) {
            existing.aliases.push(alias);
        }
    }
}

fn search_relevance_tier(item: &UserSearchItem, q: &str, q_lower: &str) -> u32 {
    let exact_identity = item.portrait.eq_ignore_ascii_case(q)
        || (item.tieba_uid > 0 && item.tieba_uid.to_string() == q)
        || (!item.user_name.is_empty() && item.user_name.eq_ignore_ascii_case(q))
        || (!item.nick_name.is_empty() && item.nick_name.eq_ignore_ascii_case(q))
        || matches!(
            item.match_source.as_deref(),
            Some("exact" | "nickname_exact")
        );
    if exact_identity {
        return 1000;
    }
    if matches!(
        item.match_source.as_deref(),
        Some("note_alias" | "former_nickname")
    ) {
        return 800;
    }
    let nick_lower = item.nick_name.to_lowercase();
    let user_lower = item.user_name.to_lowercase();
    if (!nick_lower.is_empty() && nick_lower.starts_with(q_lower))
        || (!user_lower.is_empty() && user_lower.starts_with(q_lower))
    {
        return 600;
    }
    if (!nick_lower.is_empty() && nick_lower.contains(q_lower))
        || (!user_lower.is_empty() && user_lower.contains(q_lower))
    {
        return 400;
    }
    100
}

pub async fn search_users(
    State(state): State<AppState>,
    Query(q): Query<UserSearchQuery>,
) -> ApiResult<UserSearchResponse> {
    let query = q.query.or(q.q).unwrap_or_default().trim().to_string();
    if query.is_empty() {
        return ok_json(UserSearchResponse {
            query,
            items: Vec::new(),
        });
    }
    let (acc_id, bduss, _) = state.auth_tuple_or_guest(None).await?;
    let acc_scope = acc_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("guest");
    let force_refresh = matches!(
        q.refresh
            .as_deref()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("1" | "true" | "yes")
    ) || matches!(
        q.force
            .as_deref()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("1" | "true" | "yes")
    );
    let cache_key = format!("{acc_scope}:{}", query.to_lowercase());
    if !force_refresh && let Some(cached) = state.user_search_cache.get(&cache_key) {
        return ok_json(cached);
    }
    let opt_bduss = (!bduss.is_empty()).then_some(bduss.as_str());
    let should_discover = !query.starts_with("tb.1.") && query.chars().count() >= 2;
    let exact_hit = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let exact_hit_c1 = Arc::clone(&exact_hit);
    let exact_hit_c2 = Arc::clone(&exact_hit);
    let exact_hit_c4 = Arc::clone(&exact_hit);

    // 四路并发检索：直解 + 百度搜人 + 本地别名/备注 + 全站 @/回复 昵称反查（Channel 4 施加 2600ms 软超时）
    let (direct_res, remote_hits, local_aliases, local_notes, discovered) = tokio::join!(
        async {
            let res = state.tieba.resolve_user(&query, &bduss).await.ok();
            if let Some(card) = &res
                && ((!card.nick_name.is_empty() && card.nick_name.eq_ignore_ascii_case(&query))
                    || (!card.user_name.is_empty() && card.user_name.eq_ignore_ascii_case(&query)))
            {
                exact_hit_c1.store(true, std::sync::atomic::Ordering::Release);
            }
            res
        },
        async {
            let hits = state
                .tieba
                .search_users(&query, &bduss)
                .await
                .unwrap_or_default();
            if hits.iter().any(|item| {
                (!item.nick_name.is_empty() && item.nick_name.eq_ignore_ascii_case(&query))
                    || (!item.user_name.is_empty() && item.user_name.eq_ignore_ascii_case(&query))
            }) {
                exact_hit_c2.store(true, std::sync::atomic::Ordering::Release);
            }
            hits
        },
        async {
            state
                .store
                .search_aliases_rich(&query)
                .await
                .unwrap_or_default()
        },
        async {
            state
                .store
                .search_user_notes_by_keyword(&query)
                .await
                .unwrap_or_default()
        },
        async {
            if should_discover {
                tokio::time::timeout(
                    std::time::Duration::from_millis(2600),
                    state.tieba.discover_portraits_by_nickname_with_exact_hint(
                        &query,
                        opt_bduss,
                        Some(exact_hit_c4),
                    ),
                )
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        }
    );

    let mut merged: Vec<UserSearchItem> = Vec::new();
    let mut index_by_portrait: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();

    let push_or_merge = |item: UserSearchItem,
                         merged: &mut Vec<UserSearchItem>,
                         index_by_portrait: &mut std::collections::HashMap<String, usize>| {
        let clean_p = tieba_prime_tieba::clean_portrait(&item.portrait);
        if clean_p.is_empty() {
            return;
        }
        let mut normalized = item;
        normalized.portrait = clean_p.clone();
        if normalized.avatar_url.is_empty() {
            normalized.avatar_url = tieba_prime_tieba::avatar_url_for_portrait(&clean_p);
        }
        if let Some(&idx) = index_by_portrait.get(&clean_p) {
            merge_user_search_item(&mut merged[idx], normalized);
        } else {
            let idx = merged.len();
            index_by_portrait.insert(clean_p, idx);
            merged.push(normalized);
        }
    };

    let mut direct_portrait: Option<String> = None;
    if let Some(card) = direct_res {
        let mut item = tieba_prime_tieba::user_search_item_from_card(&card, "exact");
        if card.nick_name.eq_ignore_ascii_case(&query) {
            item.match_source = Some("nickname_exact".to_string());
        } else {
            item.match_source = Some("exact".to_string());
        }
        direct_portrait = Some(item.portrait.clone());
        push_or_merge(item, &mut merged, &mut index_by_portrait);
    }

    for item in remote_hits {
        push_or_merge(item, &mut merged, &mut index_by_portrait);
    }

    // 收集路 3（本地别名/备注）与路 4（全站昵称反查）的新候选，最多并发补查前 4 个实时资料
    #[derive(Clone)]
    struct Candidate {
        portrait: String,
        matched_label: String,
        is_exact: bool,
        from_note: bool,
    }
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut cand_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(ref dp) = direct_portrait {
        cand_seen.insert(dp.clone());
    }
    for (portrait, matched_nick, is_exact) in discovered {
        let cp = tieba_prime_tieba::clean_portrait(&portrait);
        if !cp.is_empty() && cand_seen.insert(cp.clone()) {
            candidates.push(Candidate {
                portrait: cp,
                matched_label: matched_nick,
                is_exact,
                from_note: false,
            });
        }
    }
    for (portrait, alias) in &local_notes {
        let cp = tieba_prime_tieba::clean_portrait(portrait);
        if !cp.is_empty() && cand_seen.insert(cp.clone()) {
            let is_exact = alias.eq_ignore_ascii_case(&query);
            candidates.push(Candidate {
                portrait: cp,
                matched_label: alias.clone(),
                is_exact,
                from_note: true,
            });
        }
    }
    for alias in &local_aliases {
        let cp = tieba_prime_tieba::clean_portrait(&alias.portrait);
        if !cp.is_empty() && cand_seen.insert(cp.clone()) {
            let user_name = tieba_prime_tieba::clean_user_name(&alias.user_name);
            let label = tieba_prime_tieba::display_name_fallback(
                &alias.nick_name,
                &user_name,
                &cp,
                alias.user_id,
            );
            let is_exact = alias.nick_name.eq_ignore_ascii_case(&query)
                || (!user_name.is_empty() && user_name.eq_ignore_ascii_case(&query))
                || (alias.tieba_uid > 0 && alias.tieba_uid.to_string() == query);
            candidates.push(Candidate {
                portrait: cp,
                matched_label: label,
                is_exact,
                from_note: false,
            });
        }
    }
    candidates.sort_by(|a, b| b.is_exact.cmp(&a.is_exact).then_with(|| b.from_note.cmp(&a.from_note)));
    let to_enrich: Vec<Candidate> = candidates.into_iter().take(4).collect();

    let mut join_set = tokio::task::JoinSet::new();
    for cand in to_enrich {
        let tieba = state.tieba.clone();
        let bduss_owned = bduss.clone();
        join_set.spawn(async move {
            let card = tieba.resolve_user(&cand.portrait, &bduss_owned).await.ok();
            (cand, card)
        });
    }
    let mut enriched = Vec::new();
    while let Some(res) = join_set.join_next().await {
        if let Ok(pair) = res {
            enriched.push(pair);
        }
    }

    let mut alias_records: Vec<(String, String)> = Vec::new();
    for (cand, card_opt) in enriched {
        if let Some(card) = card_opt {
            let (match_kind, match_source) = if card.nick_name.eq_ignore_ascii_case(&query) {
                ("exact", "nickname_exact")
            } else if card.user_name.eq_ignore_ascii_case(&query) {
                ("exact", "exact")
            } else if cand.from_note {
                ("local_alias", "note_alias")
            } else {
                ("local_alias", "former_nickname")
            };
            let mut item = tieba_prime_tieba::user_search_item_from_card(&card, match_kind);
            item.match_source = Some(match_source.to_string());
            if !cand.matched_label.is_empty()
                && !cand.matched_label.eq_ignore_ascii_case(&item.nick_name)
            {
                item.aliases.push(cand.matched_label.clone());
            }
            if !item.nick_name.is_empty() {
                alias_records.push((item.portrait.clone(), item.nick_name.clone()));
            }
            if !item.user_name.is_empty() && item.user_name != item.nick_name {
                alias_records.push((item.portrait.clone(), item.user_name.clone()));
            }
            push_or_merge(item, &mut merged, &mut index_by_portrait);
        }
    }

    if !alias_records.is_empty() {
        let store = state.store.clone();
        tokio::spawn(async move {
            for (p, n) in alias_records {
                let _ = store.record_user_alias(&p, &n).await;
            }
        });
    }

    // 兜底补充未被实时资料覆盖的本地备注与曾用名记录
    for (portrait, alias) in local_notes {
        let cp = tieba_prime_tieba::clean_portrait(&portrait);
        if cp.is_empty() || index_by_portrait.contains_key(&cp) {
            continue;
        }
        push_or_merge(
            UserSearchItem {
                portrait: cp.clone(),
                user_id: 0,
                tieba_uid: 0,
                user_name: String::new(),
                nick_name: alias.clone(),
                avatar_url: tieba_prime_tieba::avatar_url_for_portrait(&cp),
                intro: String::new(),
                fans_num: 0,
                tb_age: String::new(),
                ip_location: String::new(),
                match_kind: "local_alias".to_string(),
                match_source: Some("note_alias".to_string()),
                aliases: if alias.is_empty() { vec![] } else { vec![alias] },
                is_followed: false,
            },
            &mut merged,
            &mut index_by_portrait,
        );
    }
    for alias in local_aliases {
        let cp = tieba_prime_tieba::clean_portrait(&alias.portrait);
        if cp.is_empty() || index_by_portrait.contains_key(&cp) {
            continue;
        }
        let user_name = tieba_prime_tieba::clean_user_name(&alias.user_name);
        let nick_name = tieba_prime_tieba::display_name_fallback(
            &alias.nick_name,
            &user_name,
            &cp,
            alias.user_id,
        );
        let mut aliases = Vec::new();
        if !alias.nick_name.trim().is_empty()
            && !tieba_prime_tieba::is_visually_blank_name(&alias.nick_name)
        {
            aliases.push(alias.nick_name.trim().to_string());
        }
        if !user_name.is_empty() && !aliases.iter().any(|a| a == &user_name) {
            aliases.push(user_name.clone());
        }
        push_or_merge(
            UserSearchItem {
                portrait: cp.clone(),
                user_id: alias.user_id,
                tieba_uid: alias.tieba_uid,
                user_name,
                nick_name,
                avatar_url: tieba_prime_tieba::avatar_url_for_portrait(&cp),
                intro: String::new(),
                fans_num: 0,
                tb_age: String::new(),
                ip_location: String::new(),
                match_kind: "local_alias".to_string(),
                match_source: Some("former_nickname".to_string()),
                aliases,
                is_followed: false,
            },
            &mut merged,
            &mut index_by_portrait,
        );
    }

    // 智能相关度排序
    let q_lower = query.to_lowercase();
    merged.sort_by(|a, b| {
        let ta = search_relevance_tier(a, &query, &q_lower);
        let tb = search_relevance_tier(b, &query, &q_lower);
        tb.cmp(&ta).then_with(|| b.fans_num.cmp(&a.fans_num))
    });

    // 返回前对前 6 条用户头像发起并发 sm（portraitn）预热，最多尽力等待 250ms；
    // 未完成任务继续在后台落盘，其余 6..12 条异步后台预热。
    if !state.config.fixture_mode {
        crate::routes::system::prewarm_avatars_bounded(
            merged
                .iter()
                .take(6)
                .map(|item| item.portrait.clone())
                .collect(),
            6,
            std::time::Duration::from_millis(250),
        )
        .await;
        if merged.len() > 6 {
            crate::routes::system::prewarm_avatars(
                merged
                    .iter()
                    .skip(6)
                    .take(6)
                    .map(|item| item.portrait.clone())
                    .collect(),
            );
        }
    }

    let response = UserSearchResponse {
        query,
        items: merged,
    };
    state.user_search_cache.put(cache_key, response.clone());
    ok_json(response)
}

#[derive(Debug, Deserialize)]
pub struct ResolveUserQuery {
    pub query: Option<String>,
    pub target: Option<String>,
    pub q: Option<String>,
}

pub async fn resolve_user(
    State(state): State<AppState>,
    Query(q): Query<ResolveUserQuery>,
) -> ApiResult<UserCard> {
    let target = q
        .query
        .or(q.target)
        .or(q.q)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ApiError::bad_request("请输入用户名、昵称、贴吧号或主页链接"))?;
    ok_json(state.build_user_card(&target).await?)
}

#[derive(Debug, Default, Deserialize)]
pub struct UserCardQuery {
    pub lite: Option<String>,
}

pub async fn get_user_card(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
    Query(q): Query<UserCardQuery>,
) -> ApiResult<UserCard> {
    let is_lite = matches!(
        q.lite.as_deref().map(|s| s.trim().to_lowercase()).as_deref(),
        Some("1" | "true" | "yes")
    );
    if is_lite {
        ok_json(state.build_user_card_lite(&portrait).await?)
    } else {
        ok_json(state.build_user_card(&portrait).await?)
    }
}

pub async fn get_user_dossier(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
) -> ApiResult<UserDossier> {
    ok_json(state.build_user_dossier(&portrait).await?)
}

pub async fn probe_user_forums(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
    Json(req): Json<ProbeUserForumsRequest>,
) -> ApiResult<ProbeUserForumsResponse> {
    ok_json(state.probe_user_forums(&portrait, &req).await?)
}

#[derive(Debug, Deserialize)]
pub struct UpsertNoteRequest {
    pub alias: Option<String>,
    pub tags: Option<Vec<String>>,
    pub color: Option<String>,
    pub is_whitelisted: Option<bool>,
    pub memo: Option<String>,
    pub note: Option<String>,
}

pub async fn upsert_user_note(
    State(state): State<AppState>,
    Path(portrait): Path<String>,
    Json(req): Json<UpsertNoteRequest>,
) -> ApiResult<UserLocalNote> {
    let mut existing = state
        .store
        .get_user_note(&portrait)
        .await?
        .unwrap_or_else(|| UserLocalNote {
            portrait: portrait.clone(),
            alias: String::new(),
            tags: Vec::new(),
            color: "#64748b".to_string(),
            is_whitelisted: false,
            memo: String::new(),
            violation_count: 0,
            updated_at: Utc::now(),
        });
    if let Some(a) = req.alias {
        existing.alias = a;
    }
    if let Some(t) = req.tags {
        existing.tags = t;
    }
    if let Some(c) = req.color {
        existing.color = c;
    }
    if let Some(w) = req.is_whitelisted {
        existing.is_whitelisted = w;
    }
    if let Some(m) = req.memo.or(req.note) {
        existing.memo = m;
    }
    existing.updated_at = Utc::now();
    state.store.upsert_user_note(&existing).await?;
    state.user_card_cache.invalidate_user(&portrait, None);
    ok_json(existing)
}
