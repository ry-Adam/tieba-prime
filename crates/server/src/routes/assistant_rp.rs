//! 统一 SillyTavern 兼容 AI 助手 RP REST 路由：
//! 角色卡、用户人设、预设、统一世界书包、会话 RP 状态、Prompt 实时透视、开场白与消息编辑/删除/Swipe/重生成。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, header},
    response::sse::{Event, KeepAlive, Sse},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tieba_prime_domain::{
    AssistantChatMessage, AssistantChatRequest, AssistantConfig, AssistantSessionRpState,
    BUILTIN_KURISU_CHARACTER_ID, BUILTIN_KURISU_LORE_PACK_ID, BUILTIN_KURISU_PRESET_ID,
    DEFAULT_ASSISTANT_CHARACTER_ID,
    DEFAULT_ASSISTANT_PRESET_ID, LoreEntry, LoreFuzzyMode, RpCharacterCard, RpLorePackMeta,
    RpLorePackSummary, RpPreset, RpPromptPreview, RpPromptPreviewMessage, RpUserPersona,
    TIEBA_PRIME_CARD_FORMAT, TextCleaner, TiebaPrimeCardBundle, builtin_default_character_card,
    effective_assistant_permissions, preset_has_enabled_marker,
};
use tieba_prime_engine::{
    AssistantOrchestrator, AssistantStreamEvent, LlmMessage, RpAssembleInput, RpChatBundle, RpChatOutcome,
    RpMacroContext, assemble_rp_messages, builtin_card_avatar_data_url, builtin_rp_presets,
    cover_to_png, expand_rp_macros, export_sillytavern_character_v2_json,
    export_sillytavern_preset_json, export_sillytavern_worldbook_json, export_tieba_prime_card_png,
    import_character_card_bytes, import_sillytavern_preset_json, import_sillytavern_worldbook_json,
    sanitize_ui_context, scope_rp_cleaners, strip_png_metadata, wrap_untrusted_content,
    build_reply_length_cue, estimate_tokens, resolve_effective_reply_length,
    resolve_rp_effective_provider, rp_reserved_input_tokens,
};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use uuid::Uuid;

use super::assistant::{
    AbortOnDrop, CHAT_HISTORY_WINDOW, CancelStream, active_assistant_account_id, load_memory_context,
    prepare_assistant_chat,
};
use super::{ApiError, ApiResult, ok_json};
use crate::state::AppState;

pub const UNGROUPED_LORE_PACK_ID: &str = "__ungrouped__";
const UNGROUPED_LORE_PACK_NAME: &str = "未分组词条";
/// 角色卡导入时允许直接作为头像存库的 PNG 上限（更大的只落盘）
const MAX_INLINE_AVATAR_PNG_BYTES: usize = 1024 * 1024;

// -----------------------------------------------------------------------------
// 角色卡 PNG 落盘：`<data_dir>/rp_cards/<safe_id>.png`
// -----------------------------------------------------------------------------

fn card_png_path(state: &AppState, card_id: &str) -> Option<PathBuf> {
    let safe = !card_id.is_empty()
        && card_id.len() <= 100
        && card_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let stem = if safe {
        card_id.to_string()
    } else {
        use sha2::{Digest, Sha256};
        format!("id-{}", hex::encode(&Sha256::digest(card_id.as_bytes())[..16]))
    };
    Some(
        state
            .data_dir
            .as_ref()?
            .join("rp_cards")
            .join(format!("{stem}.png")),
    )
}

/// 写入失败只记日志：头像文件缺失时导出会回退到内嵌头像或内置封面
async fn write_card_png(state: &AppState, card_id: &str, png: &[u8]) {
    let Some(path) = card_png_path(state, card_id) else {
        return;
    };
    let tmp = path.with_extension("png.tmp");
    let res: std::io::Result<()> = async {
        if let Some(dir) = path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        tokio::fs::write(&tmp, png).await?;
        tokio::fs::rename(&tmp, &path).await
    }
    .await;
    if let Err(err) = res {
        tracing::warn!("保存角色卡 PNG 失败：{err}");
    }
}

async fn remove_card_png(state: &AppState, card_id: &str) {
    if let Some(path) = card_png_path(state, card_id)
        && let Err(err) = tokio::fs::remove_file(&path).await
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("删除角色卡 PNG 失败：{err}");
    }
}

fn png_data_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png))
}

/// 保存角色卡前补齐前端未回传的字段并同步头像文件。
/// `avatar_data_url` / `default_preset_id`：缺省沿用旧值，空串清除。
async fn save_character_card(
    state: &AppState,
    card: &mut RpCharacterCard,
) -> Result<(), ApiError> {
    let existing = state.store.get_rp_character(&card.id).await?;
    if card.default_preset_id.is_none() {
        card.default_preset_id = existing.as_ref().and_then(|c| c.default_preset_id.clone());
    }
    card.default_preset_id = card
        .default_preset_id
        .take()
        .filter(|s| !s.trim().is_empty());

    match card.avatar_data_url.take() {
        None => card.avatar_data_url = existing.and_then(|c| c.avatar_data_url),
        Some(url)
            if url.trim().is_empty()
                || builtin_card_avatar_data_url(&card.id).as_deref() == Some(url.as_str()) =>
        {
            remove_card_png(state, &card.id).await;
        }
        Some(url) => {
            let png = url
                .starts_with("data:image/png;base64,")
                .then(|| decode_png_base64(&url).ok())
                .flatten()
                .and_then(|bytes| strip_png_metadata(&bytes).ok());
            match png {
                Some(png) => write_card_png(state, &card.id, &png).await,
                None => remove_card_png(state, &card.id).await,
            }
            card.avatar_data_url = Some(url);
        }
    }
    state.store.upsert_rp_character(card).await?;
    Ok(())
}

/// 全局默认角色（未配置或已删除时回退 `builtin-assistant`）
fn resolve_default_character<'a>(
    characters: &'a [RpCharacterCard],
    wanted: &str,
) -> Option<&'a RpCharacterCard> {
    characters
        .iter()
        .find(|c| c.id == wanted)
        .or_else(|| characters.iter().find(|c| c.id == DEFAULT_ASSISTANT_CHARACTER_ID))
}

/// 一轮对话结束后持久化会话变量、粘性/冷却计时与轮数（基于最新存储值，避免覆盖期间的设置修改）
pub(super) async fn persist_rp_turn(
    state: &AppState,
    session_id: &str,
    before: &AssistantSessionRpState,
    outcome: &RpChatOutcome,
) {
    let res: anyhow::Result<()> = async {
        let current = state.store.get_assistant_session_rp(session_id).await?;
        let mut next = current.clone();
        if outcome.updated_vars != before.vars {
            next.vars = outcome.updated_vars.clone();
        }
        // turn_count == 0 表示本轮未走 RP 装配链路
        if outcome.turn_count > 0 {
            next.lore_timers = outcome.updated_lore_timers.clone();
            next.turn_count = current.turn_count.max(outcome.turn_count);
        }
        if next != current {
            next.session_id = session_id.to_string();
            state
                .store
                .save_assistant_session_rp(session_id, &next)
                .await?;
        }
        Ok(())
    }
    .await;
    if let Err(err) = res {
        tracing::warn!("保存会话角色扮演状态失败：{err:#}");
    }
}

// -----------------------------------------------------------------------------
// 公共解析与聚合辅助函数（供 overview / CRUD / chat / regenerate / prompt-preview 复用）
// -----------------------------------------------------------------------------

pub(super) async fn sync_builtin_assistant_persona_to_card(
    state: &AppState,
    persona_instruction: &str,
) {
    let Ok(existing) = state
        .store
        .get_rp_character(DEFAULT_ASSISTANT_CHARACTER_ID)
        .await
    else {
        return;
    };
    let mut card = existing.unwrap_or_else(|| builtin_default_character_card(persona_instruction));
    let trimmed = persona_instruction.trim();
    card.description = if trimmed.is_empty() {
        tieba_prime_domain::DEFAULT_ASSISTANT_PERSONA_FALLBACK.to_string()
    } else {
        trimmed.to_string()
    };
    card.updated_at = Utc::now().timestamp();
    let _ = state.store.upsert_rp_character(&card).await;
}

pub(super) async fn sync_builtin_card_to_assistant_config(
    state: &AppState,
    card: &RpCharacterCard,
) -> Result<(), ApiError> {
    if card.id != DEFAULT_ASSISTANT_CHARACTER_ID {
        return Ok(());
    }
    let mut cfg = state.store.get_assistant_config().await?;
    cfg.persona_instruction = card.description.clone();
    state.store.save_assistant_config(&cfg).await?;
    Ok(())
}

/// 幂等初始化内置 Amadeus 牧濑红莉栖 (`builtin-kurisu`) 与 332 条世界书包 (`builtin-kurisu-worldbook`)。
/// 以单事务写入 332 条 `LoreEntry` 与 `rp_lore_packs` 元信息，后续访问走主键索引判断（`< 0.1ms`）。
pub(crate) async fn ensure_builtin_kurisu_seeded(state: &AppState) -> Result<(), ApiError> {
    let pack_exists = state
        .store
        .get_rp_lore_pack(BUILTIN_KURISU_LORE_PACK_ID)
        .await?
        .is_some();
    if pack_exists {
        // 旧库升级每个进程只核对一次
        if !state.kurisu_upgrade_checked.load(Ordering::Acquire) {
            upgrade_builtin_kurisu_lore(state).await?;
            state.kurisu_upgrade_checked.store(true, Ordering::Release);
        }
        return Ok(());
    }
    let now_ts = Utc::now().timestamp();
    let entries = tieba_prime_engine::builtin_kurisu_lore_entries();
    state.store.import_rules_atomic(&[], &entries, &[]).await?;
    let mut meta = tieba_prime_engine::builtin_kurisu_lore_pack_meta();
    meta.updated_at = now_ts;
    state.store.upsert_rp_lore_pack(&meta).await?;
    if state
        .store
        .get_rp_character(BUILTIN_KURISU_CHARACTER_ID)
        .await?
        .is_none()
    {
        let mut card = tieba_prime_engine::builtin_kurisu_character();
        card.avatar_data_url = None;
        card.updated_at = now_ts;
        state.store.upsert_rp_character(&card).await?;
    }
    state.clear_decision_caches();
    Ok(())
}

/// 旧版本写入的内置世界书缺少条目或递归控制时，单事务补齐 / 刷新内置 `kurisu-*` 词条。
/// 用户新增的词条与改过的内置词条（`user_modified`）保持原样。
async fn upgrade_builtin_kurisu_lore(state: &AppState) -> Result<(), ApiError> {
    let existing: HashMap<String, LoreEntry> = state
        .store
        .list_lore_entries()
        .await?
        .into_iter()
        .map(|e| (e.id.clone(), e))
        .collect();
    let builtin = tieba_prime_engine::builtin_kurisu_lore_entries();
    let outdated = builtin.iter().any(|b| match existing.get(&b.id) {
        None => true,
        Some(e) => {
            !e.prevent_recursion
                || (!e.user_modified && (e.content != b.content || e.title != b.title))
        }
    });
    if outdated {
        let refreshed: Vec<LoreEntry> = builtin
            .into_iter()
            .filter(|b| existing.get(&b.id).is_none_or(|e| !e.user_modified))
            .collect();
        if !refreshed.is_empty() {
            state.store.import_rules_atomic(&[], &refreshed, &[]).await?;
        }
        if let Some(mut meta) = state
            .store
            .get_rp_lore_pack(BUILTIN_KURISU_LORE_PACK_ID)
            .await?
        {
            let current = tieba_prime_engine::builtin_kurisu_lore_pack_meta();
            meta.name = current.name;
            meta.description = current.description;
            if meta.token_budget < current.token_budget {
                meta.token_budget = current.token_budget;
            }
            meta.updated_at = Utc::now().timestamp();
            state.store.upsert_rp_lore_pack(&meta).await?;
        }
        state.clear_decision_caches();
    }
    // 同步升级已存库的内置预设：
    // 1) 旧版 builtin-kurisu-preset 若缺纯对话作家流（<writer_persona>）或缺少 webSearch 开关，直接升级为最新内置版；
    // 2) 其他已存库的内置预设（如 builtin-assistant-preset）若缺少 webSearch 开关，平滑追加对应步骤，保留用户的其他自定义。
    for builtin in builtin_rp_presets() {
        let Ok(Some(mut saved)) = state.store.get_rp_preset(&builtin.id).await else {
            continue;
        };
        let has_web_search = saved
            .steps
            .iter()
            .any(|s| s.marker.as_deref() == Some("webSearch"));
        if builtin.id == tieba_prime_domain::BUILTIN_KURISU_PRESET_ID {
            let has_writer_persona = saved
                .steps
                .iter()
                .any(|s| s.content.contains("<writer_persona>"));
            if !has_writer_persona || !has_web_search {
                let mut refreshed = builtin.clone();
                refreshed.updated_at = Utc::now().timestamp();
                let _ = state.store.upsert_rp_preset(&refreshed).await;
                continue;
            }
        }
        if !has_web_search
            && let Some(ws_step) = builtin
                .steps
                .iter()
                .find(|s| s.marker.as_deref() == Some("webSearch"))
                .cloned()
        {
            saved.steps.push(ws_step);
            saved.updated_at = Utc::now().timestamp();
            let _ = state.store.upsert_rp_preset(&saved).await;
        }
    }
    if let Some(mut card) = state
        .store
        .get_rp_character(BUILTIN_KURISU_CHARACTER_ID)
        .await?
        && (card.post_history_instructions.contains("落笔前快速核对")
            || card.post_history_instructions.contains("禁止写")
            || card.post_history_instructions.contains("把屏幕那头一个活人的即时反应写出来")
            || card.post_history_instructions.contains("写 Amadeus 剧场")
            || card.system_prompt.contains("1. 用具体措辞")
            || card.system_prompt.contains("以 Amadeus 视觉小说")
            || card.scenario.contains("就像认识的损友在聊天框里随口接话")
            || card.scenario.contains("Amadeus 终端视窗"))
    {
        let fresh = tieba_prime_engine::builtin_kurisu_character();
        card.description = fresh.description;
        card.personality = fresh.personality;
        card.scenario = fresh.scenario;
        card.first_mes = fresh.first_mes;
        card.alternate_greetings = fresh.alternate_greetings;
        card.mes_example = fresh.mes_example;
        card.system_prompt = fresh.system_prompt;
        card.post_history_instructions = fresh.post_history_instructions;
        card.creator_notes = fresh.creator_notes;
        card.updated_at = Utc::now().timestamp();
        state.store.upsert_rp_character(&card).await?;
        state.clear_decision_caches();
    }
    Ok(())
}

/// 返回完整角色卡列表（索引 0 恒为 `builtin-assistant`，其后为 `builtin-kurisu`）
pub(crate) async fn list_merged_characters(
    state: &AppState,
    cfg: &AssistantConfig,
) -> Result<Vec<RpCharacterCard>, ApiError> {
    ensure_builtin_kurisu_seeded(state).await?;
    let saved = state.store.list_rp_characters().await?;
    let mut builtin_override: Option<RpCharacterCard> = None;
    let mut kurisu_override: Option<RpCharacterCard> = None;
    let mut others = Vec::new();
    for card in saved {
        if card.id == DEFAULT_ASSISTANT_CHARACTER_ID {
            builtin_override = Some(card);
        } else if card.id == BUILTIN_KURISU_CHARACTER_ID {
            kurisu_override = Some(card);
        } else {
            others.push(card);
        }
    }
    let mut builtin = builtin_override
        .unwrap_or_else(|| builtin_default_character_card(&cfg.persona_instruction));
    // 如果未显式覆盖过且 persona_instruction 非空，以 AssistantConfig 为准
    if builtin.description.trim().is_empty() {
        builtin.description = if cfg.persona_instruction.trim().is_empty() {
            tieba_prime_domain::DEFAULT_ASSISTANT_PERSONA_FALLBACK.to_string()
        } else {
            cfg.persona_instruction.trim().to_string()
        };
    }
    let mut kurisu =
        kurisu_override.unwrap_or_else(tieba_prime_engine::builtin_kurisu_character);
    // 用户覆盖过的内置卡缺省补齐封面与默认预设
    for (card, preset_id) in [
        (&mut builtin, DEFAULT_ASSISTANT_PRESET_ID),
        (&mut kurisu, BUILTIN_KURISU_PRESET_ID),
    ] {
        if card.avatar_data_url.as_deref().is_none_or(str::is_empty) {
            card.avatar_data_url = builtin_card_avatar_data_url(&card.id);
        }
        card.default_preset_id
            .get_or_insert_with(|| preset_id.to_string());
    }

    let mut out = Vec::with_capacity(others.len() + 2);
    out.push(builtin);
    out.push(kurisu);
    out.extend(others);
    Ok(out)
}

/// 返回完整预设列表（含内置预设及用户覆盖）
pub(super) async fn list_merged_presets(state: &AppState) -> Result<Vec<RpPreset>, ApiError> {
    let saved = state.store.list_rp_presets().await?;
    let mut saved_map: HashMap<String, RpPreset> =
        saved.into_iter().map(|p| (p.id.clone(), p)).collect();

    let mut out = Vec::new();
    for builtin in builtin_rp_presets() {
        if let Some(mut over) = saved_map.remove(&builtin.id) {
            over.is_builtin = true;
            out.push(over);
        } else {
            out.push(builtin);
        }
    }
    let mut extras: Vec<RpPreset> = saved_map.into_values().collect();
    extras.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    out.extend(extras);
    Ok(out)
}

/// 聚合 `rp_lore_packs` 元信息与现有统一 `LoreEntry` 词条统计
pub(super) async fn list_lore_pack_summaries(
    state: &AppState,
) -> Result<Vec<RpLorePackSummary>, ApiError> {
    let metas = state.store.list_rp_lore_packs().await?;
    let entries = state.store.list_lore_entries().await?;

    let meta_map: BTreeMap<String, RpLorePackMeta> = metas
        .into_iter()
        .map(|m| (m.pack_id.clone(), m))
        .collect();

    // (entry_count, enabled_count, constant_count, max_updated_at)
    let mut stats: BTreeMap<String, (u32, u32, u32, i64)> = BTreeMap::new();
    for e in &entries {
        let key = e
            .pack_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(UNGROUPED_LORE_PACK_ID)
            .to_string();
        let s = stats.entry(key).or_insert((0, 0, 0, 0));
        s.0 = s.0.saturating_add(1);
        if e.enabled {
            s.1 = s.1.saturating_add(1);
        }
        if e.always_active {
            s.2 = s.2.saturating_add(1);
        }
        s.3 = s.3.max(e.updated_at.timestamp());
    }

    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (pack_id, meta) in meta_map {
        let (entry_count, enabled_count, constant_count, max_ts) =
            stats.remove(&pack_id).unwrap_or((0, 0, 0, 0));
        seen_ids.insert(pack_id.clone());
        out.push(RpLorePackSummary {
            pack_id,
            name: meta.name,
            description: meta.description,
            scan_depth: meta.scan_depth,
            token_budget: meta.token_budget,
            recursive_scanning: meta.recursive_scanning,
            fuzzy_mode: meta.fuzzy_mode,
            fuzzy_top_k: meta.fuzzy_top_k,
            fuzzy_threshold: meta.fuzzy_threshold,
            entry_count,
            enabled_count,
            constant_count,
            updated_at: meta.updated_at.max(max_ts),
        });
    }

    // 补充仅存在于 LoreEntry.pack_id 上、尚未写入 rp_lore_packs 的包（以及 __ungrouped__）
    for (pack_id, (entry_count, enabled_count, constant_count, max_ts)) in stats {
        if seen_ids.contains(&pack_id) {
            continue;
        }
        let name = if pack_id == UNGROUPED_LORE_PACK_ID {
            UNGROUPED_LORE_PACK_NAME.to_string()
        } else {
            pack_id.clone()
        };
        out.push(RpLorePackSummary {
            pack_id,
            name,
            description: String::new(),
            scan_depth: 4,
            token_budget: 2048,
            recursive_scanning: false,
            fuzzy_mode: LoreFuzzyMode::Off,
            fuzzy_top_k: 2,
            fuzzy_threshold: 0.35,
            entry_count,
            enabled_count,
            constant_count,
            updated_at: max_ts,
        });
    }

    out.sort_by(|a, b| {
        (a.pack_id == UNGROUPED_LORE_PACK_ID)
            .cmp(&(b.pack_id == UNGROUPED_LORE_PACK_ID))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    Ok(out)
}

async fn active_account_fallback_persona(state: &AppState) -> Option<RpUserPersona> {
    let account_id = active_assistant_account_id(state).await;
    if account_id.is_empty() {
        return None;
    }
    let accounts = state.store.list_accounts().await.ok()?;
    let acct = accounts.into_iter().find(|a| a.id == account_id)?;
    let name = if !acct.nick_name.trim().is_empty() {
        acct.nick_name.as_str()
    } else if !acct.user_name.trim().is_empty() {
        acct.user_name.as_str()
    } else if !acct.label.trim().is_empty() {
        acct.label.as_str()
    } else {
        "贴吧用户"
    };
    Some(RpUserPersona {
        id: "account-fallback".to_string(),
        name: name.to_string(),
        description: String::new(),
        avatar_data_url: None,
        is_default: false,
        updated_at: 0,
    })
}

/// 统一构造某会话的 `RpChatBundle`（供 `chat` / `chat_stream` / `prompt-preview` / `regenerate` 复用）
pub(super) async fn load_rp_chat_bundle(
    state: &AppState,
    session_id: &str,
    cfg: &AssistantConfig,
) -> Result<RpChatBundle, ApiError> {
    let session_rp = state.store.get_assistant_session_rp(session_id).await?;
    let characters = list_merged_characters(state, cfg).await?;
    let presets = list_merged_presets(state).await?;
    let personas = state.store.list_rp_personas().await?;
    let all_lore = state.store.list_lore_entries().await?;
    let all_pack_metas = state.store.list_rp_lore_packs().await?;
    let cleaners = state.store.list_text_cleaners().await?;

    // 会话未显式指定角色时继承全局默认角色；未指定预设时继承角色的默认预设
    let target_char_id = session_rp
        .character_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&cfg.default_character_id);
    let character = resolve_default_character(&characters, target_char_id).cloned();

    let is_custom_rp_char = character
        .as_ref()
        .is_some_and(|c| c.id != DEFAULT_ASSISTANT_CHARACTER_ID);
    let target_preset_id = session_rp
        .preset_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            character
                .as_ref()
                .and_then(|c| c.default_preset_id.as_deref())
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or(if is_custom_rp_char {
            "builtin-immersive-rp"
        } else {
            DEFAULT_ASSISTANT_PRESET_ID
        });
    let preset = match presets
        .iter()
        .find(|p| p.id == target_preset_id)
        .cloned()
        .or_else(|| presets.into_iter().next())
        .or_else(|| builtin_rp_presets().into_iter().next())
    {
        Some(p) => p,
        None => return Err(ApiError::internal("内置预设缺失")),
    };

    let persona = if let Some(pid) = session_rp.persona_id.as_deref().filter(|s| !s.trim().is_empty()) {
        personas.into_iter().find(|p| p.id == pid)
    } else {
        personas.into_iter().find(|p| p.is_default)
    };
    let persona = match persona {
        Some(p) => Some(p),
        None => active_account_fallback_persona(state).await,
    };

    // 合并挂载的世界书包 ID：会话挂载 + 角色绑定 + 全局 AssistantConfig.mounted_lore_ids
    let mut active_pack_ids: HashSet<String> = session_rp
        .active_lore_pack_ids
        .iter()
        .cloned()
        .collect();
    if let Some(ch) = &character {
        for pid in &ch.bound_lore_pack_ids {
            active_pack_ids.insert(pid.clone());
        }
    }
    let mounted_lore_ids: HashSet<String> = cfg.mounted_lore_ids.iter().cloned().collect();
    let lore_entries: Vec<LoreEntry> = all_lore
        .into_iter()
        .filter(|e| {
            let in_active_pack = e
                .pack_id
                .as_deref()
                .is_some_and(|pid| active_pack_ids.contains(pid));
            let in_ungrouped = e.pack_id.as_deref().is_none_or(|s| s.trim().is_empty())
                && active_pack_ids.contains(UNGROUPED_LORE_PACK_ID);
            let in_global_mounted = mounted_lore_ids.contains(&e.id)
                || e.pack_id
                    .as_deref()
                    .is_some_and(|pid| mounted_lore_ids.contains(pid));
            in_active_pack || in_ungrouped || in_global_mounted
        })
        .collect();

    let lore_pack_metas: Vec<RpLorePackMeta> = all_pack_metas
        .into_iter()
        .filter(|m| active_pack_ids.contains(&m.pack_id))
        .collect();

    // 导入资产自带的正则只跟随引用它的角色 / 预设 / 世界书
    let cleaners = scope_rp_cleaners(cleaners, character.as_ref(), &preset, &active_pack_ids);

    Ok(RpChatBundle {
        preset,
        character,
        persona,
        lore_entries,
        lore_pack_metas,
        cleaners,
        session_rp,
    })
}

fn decode_png_base64(raw: &str) -> Result<Vec<u8>, ApiError> {
    let trimmed = raw.trim();
    let payload = trimmed
        .strip_prefix("data:image/png;base64,")
        .or_else(|| {
            trimmed
                .split_once(";base64,")
                .map(|(_, rest)| rest)
        })
        .unwrap_or(trimmed);
    BASE64_STANDARD
        .decode(payload.trim())
        .map_err(|e| ApiError::bad_request(format!("PNG Base64 解码失败：{e}")))
}

async fn save_lore_pack_entries(
    state: &AppState,
    meta: &RpLorePackMeta,
    entries: &[LoreEntry],
) -> Result<(), ApiError> {
    state.store.upsert_rp_lore_pack(meta).await?;
    state.store.import_rules_atomic(&[], entries, &[]).await?;
    state.clear_decision_caches();
    Ok(())
}

// -----------------------------------------------------------------------------
// 1. Overview
// -----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct RpOverviewResponse {
    pub characters: Vec<RpCharacterCard>,
    pub personas: Vec<RpUserPersona>,
    pub presets: Vec<RpPreset>,
    pub lore_packs: Vec<RpLorePackSummary>,
    pub cleaners: Vec<TextCleaner>,
    pub default_character_id: String,
    pub default_preset_id: String,
}

pub async fn get_overview(State(state): State<AppState>) -> ApiResult<RpOverviewResponse> {
    ensure_builtin_kurisu_seeded(&state).await?;
    let cfg = state.store.get_assistant_config().await?;
    let characters = list_merged_characters(&state, &cfg).await?;
    let personas = state.store.list_rp_personas().await?;
    let presets = list_merged_presets(&state).await?;
    let lore_packs = list_lore_pack_summaries(&state).await?;
    let cleaners = state.store.list_text_cleaners().await?;
    let default_card = resolve_default_character(&characters, &cfg.default_character_id);
    let default_character_id = default_card
        .map_or(DEFAULT_ASSISTANT_CHARACTER_ID, |c| c.id.as_str())
        .to_string();
    let default_preset_id = default_card
        .and_then(|c| c.default_preset_id.as_deref())
        .filter(|id| presets.iter().any(|p| p.id == *id))
        .unwrap_or(DEFAULT_ASSISTANT_PRESET_ID)
        .to_string();

    ok_json(RpOverviewResponse {
        characters,
        personas,
        presets,
        lore_packs,
        cleaners,
        default_character_id,
        default_preset_id,
    })
}

// -----------------------------------------------------------------------------
// 2. Characters
// -----------------------------------------------------------------------------

pub async fn list_characters(State(state): State<AppState>) -> ApiResult<Vec<RpCharacterCard>> {
    let cfg = state.store.get_assistant_config().await?;
    ok_json(list_merged_characters(&state, &cfg).await?)
}

pub async fn create_character(
    State(state): State<AppState>,
    Json(mut card): Json<RpCharacterCard>,
) -> ApiResult<RpCharacterCard> {
    let now = Utc::now().timestamp();
    if card.id.trim().is_empty() {
        card.id = format!("char-{}", Uuid::new_v4().simple());
    }
    if card.name.trim().is_empty() {
        return Err(ApiError::bad_request("角色卡名称不能为空"));
    }
    if card.created_at == 0 {
        card.created_at = now;
    }
    card.updated_at = now;
    save_character_card(&state, &mut card).await?;
    sync_builtin_card_to_assistant_config(&state, &card).await?;
    ok_json(card)
}

pub async fn update_character(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut card): Json<RpCharacterCard>,
) -> ApiResult<RpCharacterCard> {
    if card.name.trim().is_empty() {
        return Err(ApiError::bad_request("角色卡名称不能为空"));
    }
    card.id = id;
    let now = Utc::now().timestamp();
    if card.created_at == 0 {
        card.created_at = now;
    }
    card.updated_at = now;
    save_character_card(&state, &mut card).await?;
    sync_builtin_card_to_assistant_config(&state, &card).await?;
    ok_json(card)
}

pub async fn delete_character(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    if id == BUILTIN_KURISU_CHARACTER_ID {
        return Err(ApiError::bad_request(
            "内置角色卡「牧濑红莉栖 (Amadeus)」不可删除；如需定制请先克隆为自定义角色卡",
        ));
    }
    let deleted = state.store.delete_rp_character(&id).await?;
    remove_card_png(&state, &id).await;
    if id == DEFAULT_ASSISTANT_CHARACTER_ID {
        return ok_json(json!({ "deleted": true, "reset_builtin": true }));
    }
    ok_json(json!({ "deleted": deleted }))
}

#[derive(Debug, Deserialize)]
pub struct ImportCharacterRequest {
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub json: Option<String>,
    #[serde(default)]
    pub png_base64: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ImportCharacterResponse {
    pub card: RpCharacterCard,
    pub imported_lore_pack: Option<RpLorePackMeta>,
    pub imported_lore_count: usize,
    pub imported_cleaner_count: usize,
    /// 整卡内嵌的对话预设
    pub imported_preset: Option<RpPreset>,
    /// `imported_lore_pack` 之外的其余内嵌世界书
    pub imported_extra_lore_packs: Vec<RpLorePackMeta>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// 二进制上传接受的 `Content-Type`。均不属于浏览器「简单请求」类型，跨站提交必须先过预检
const BINARY_CARD_CONTENT_TYPES: [&str; 5] = [
    "application/octet-stream",
    "application/zip",
    "application/x-zip-compressed",
    "image/png",
    "image/webp",
];
/// 导入封面缩略图的最长边
const IMPORTED_COVER_MAX_SIDE: u32 = 512;

#[derive(Debug, Default, Deserialize)]
pub struct ImportCharacterQuery {
    #[serde(default)]
    pub filename: Option<String>,
}

/// 处理整卡自带封面，返回 `(落盘 PNG, 入库 data URL)`；超过内联上限的封面缩成 PNG 缩略图
fn imported_cover(url: String) -> (Option<Vec<u8>>, Option<String>) {
    let Ok(bytes) = decode_png_base64(&url) else {
        return (None, None);
    };
    let png = url
        .starts_with("data:image/png;")
        .then(|| strip_png_metadata(&bytes).ok())
        .flatten();
    if bytes.len() <= MAX_INLINE_AVATAR_PNG_BYTES {
        return (png, Some(url));
    }
    let thumb = cover_to_png(&bytes, IMPORTED_COVER_MAX_SIDE).ok();
    let inline = thumb.as_deref().map(png_data_url);
    (png.or(thumb), inline)
}

/// `application/json`（`json` / `png_base64` 字段）或角色卡文件原始字节
pub async fn import_character(
    State(state): State<AppState>,
    Query(query): Query<ImportCharacterQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<ImportCharacterResponse> {
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let (bytes, filename) = if mime == "application/json" {
        let req: ImportCharacterRequest = serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad_request(format!("请求 JSON 无效：{e}")))?;
        let bytes = if let Some(png) = req.png_base64.as_deref().filter(|s| !s.trim().is_empty()) {
            decode_png_base64(png)?
        } else if let Some(json_str) = req.json.filter(|s| !s.trim().is_empty()) {
            json_str.into_bytes()
        } else {
            return Err(ApiError::bad_request("请提供 json 或 png_base64 字段"));
        };
        (bytes, req.filename)
    } else if BINARY_CARD_CONTENT_TYPES.contains(&mime.as_str()) {
        (body.to_vec(), query.filename)
    } else {
        return Err(ApiError::bad_request(
            "请以 JSON 或二进制（application/octet-stream）方式上传角色卡",
        ));
    };

    let mut bundle = import_character_card_bytes(filename.as_deref(), &bytes)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let image = if bytes.starts_with(b"\x89PNG") {
        let png = strip_png_metadata(&bytes).ok();
        if let Some(png) = png.as_deref().filter(|p| p.len() <= MAX_INLINE_AVATAR_PNG_BYTES) {
            bundle.card.avatar_data_url = Some(png_data_url(png));
        }
        png
    } else if let Some(url) = bundle.card.avatar_data_url.take() {
        let (png, inline) = imported_cover(url);
        bundle.card.avatar_data_url = inline;
        png
    } else {
        None
    };
    if let Some(png) = &image {
        write_card_png(&state, &bundle.card.id, png).await;
    }
    if let Some(preset) = &bundle.preset {
        state.store.upsert_rp_preset(preset).await?;
    }
    for meta in bundle.lore_pack.iter().chain(&bundle.extra_lore_packs) {
        let entries: Vec<LoreEntry> = bundle
            .lore_entries
            .iter()
            .filter(|e| e.pack_id.as_deref() == Some(meta.pack_id.as_str()))
            .cloned()
            .collect();
        save_lore_pack_entries(&state, meta, &entries).await?;
    }
    for cleaner in &bundle.cleaners {
        state.store.upsert_text_cleaner(cleaner).await?;
    }
    // 角色卡最后落库：中途失败时不会出现引用缺失资产的卡
    state.store.upsert_rp_character(&bundle.card).await?;
    state.clear_decision_caches();

    ok_json(ImportCharacterResponse {
        card: bundle.card,
        imported_lore_pack: bundle.lore_pack,
        imported_lore_count: bundle.lore_entries.len(),
        imported_cleaner_count: bundle.cleaners.len(),
        imported_preset: bundle.preset,
        imported_extra_lore_packs: bundle.extra_lore_packs,
        warnings: bundle.warnings,
    })
}

/// 收集角色卡及其默认预设、绑定世界书与正则，组成整卡
async fn collect_card_bundle(
    state: &AppState,
    id: &str,
) -> Result<TiebaPrimeCardBundle, ApiError> {
    let cfg = state.store.get_assistant_config().await?;
    let cards = list_merged_characters(state, &cfg).await?;
    let card = cards
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| ApiError::not_found("未找到指定角色卡"))?;

    let preset = match card.default_preset_id.as_deref() {
        Some(pid) => list_merged_presets(state)
            .await?
            .into_iter()
            .find(|p| p.id == pid),
        None => None,
    };
    let bound: HashSet<&str> = card.bound_lore_pack_ids.iter().map(String::as_str).collect();
    let lore_entries: Vec<LoreEntry> = state
        .store
        .list_lore_entries()
        .await?
        .into_iter()
        .filter(|e| e.pack_id.as_deref().is_some_and(|pid| bound.contains(pid)))
        .collect();
    let mut lore_packs = Vec::new();
    for pid in &card.bound_lore_pack_ids {
        if let Some(meta) = state.store.get_rp_lore_pack(pid).await? {
            lore_packs.push(meta);
        }
    }
    let cleaner_ids: HashSet<&str> = card
        .cleaner_ids
        .iter()
        .chain(preset.iter().flat_map(|p| &p.cleaner_ids))
        .map(String::as_str)
        .collect();
    let cleaners: Vec<TextCleaner> = state
        .store
        .list_text_cleaners()
        .await?
        .into_iter()
        .filter(|c| cleaner_ids.contains(c.id.as_str()))
        .collect();

    Ok(TiebaPrimeCardBundle {
        format: TIEBA_PRIME_CARD_FORMAT.to_string(),
        character: card,
        preset,
        lore_packs,
        lore_entries,
        cleaners,
    })
}

#[derive(Debug, Deserialize)]
pub struct ExportCharacterQuery {
    #[serde(default)]
    pub format: Option<String>,
}

fn attachment_disposition(name: &str) -> String {
    let encoded: String = format!("{name}.png")
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"character-card.png\"; filename*=UTF-8''{encoded}")
}

/// `?format=png|json`；缺省时按 `Accept` 判断（API 客户端取 JSON，其余下载 PNG 整卡）
pub async fn export_character(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ExportCharacterQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let as_json = match query.format.as_deref() {
        Some("json") => true,
        Some("png") => false,
        Some(_) => return Err(ApiError::bad_request("导出格式仅支持 png 或 json")),
        None => headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("application/json")),
    };
    let bundle = collect_card_bundle(&state, &id).await?;

    if as_json {
        let cleaners: Vec<TextCleaner> = bundle
            .cleaners
            .iter()
            .filter(|c| bundle.character.cleaner_ids.contains(&c.id))
            .cloned()
            .collect();
        let raw = export_sillytavern_character_v2_json(
            &bundle.character,
            bundle.lore_packs.first(),
            &bundle.lore_entries,
            &cleaners,
        )
        .map_err(|e| ApiError::internal(e.to_string()))?;
        let val: Value =
            serde_json::from_str(&raw).map_err(|e| ApiError::internal(e.to_string()))?;
        return Ok(ok_json(val)?.into_response());
    }

    let base = match card_png_path(&state, &id) {
        Some(path) => tokio::fs::read(path).await.ok(),
        None => None,
    };
    let disposition = attachment_disposition(&bundle.character.name);
    let png = export_tieba_prime_card_png(&bundle, base.as_deref())
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png".to_string()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        png,
    )
        .into_response())
}

// -----------------------------------------------------------------------------
// 3. Personas
// -----------------------------------------------------------------------------

pub async fn list_personas(State(state): State<AppState>) -> ApiResult<Vec<RpUserPersona>> {
    ok_json(state.store.list_rp_personas().await?)
}

pub async fn create_persona(
    State(state): State<AppState>,
    Json(mut persona): Json<RpUserPersona>,
) -> ApiResult<RpUserPersona> {
    if persona.id.trim().is_empty() {
        persona.id = format!("persona-{}", Uuid::new_v4().simple());
    }
    if persona.name.trim().is_empty() {
        return Err(ApiError::bad_request("用户人设名称不能为空"));
    }
    persona.updated_at = Utc::now().timestamp();
    if persona.is_default {
        for mut existing in state.store.list_rp_personas().await? {
            if existing.is_default && existing.id != persona.id {
                existing.is_default = false;
                existing.updated_at = persona.updated_at;
                state.store.upsert_rp_persona(&existing).await?;
            }
        }
    }
    state.store.upsert_rp_persona(&persona).await?;
    ok_json(persona)
}

pub async fn update_persona(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut persona): Json<RpUserPersona>,
) -> ApiResult<RpUserPersona> {
    if persona.name.trim().is_empty() {
        return Err(ApiError::bad_request("用户人设名称不能为空"));
    }
    persona.id = id;
    persona.updated_at = Utc::now().timestamp();
    if persona.is_default {
        for mut existing in state.store.list_rp_personas().await? {
            if existing.is_default && existing.id != persona.id {
                existing.is_default = false;
                existing.updated_at = persona.updated_at;
                state.store.upsert_rp_persona(&existing).await?;
            }
        }
    }
    state.store.upsert_rp_persona(&persona).await?;
    ok_json(persona)
}

pub async fn delete_persona(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let deleted = state.store.delete_rp_persona(&id).await?;
    ok_json(json!({ "deleted": deleted }))
}

// -----------------------------------------------------------------------------
// 4. Presets
// -----------------------------------------------------------------------------

pub async fn list_presets(State(state): State<AppState>) -> ApiResult<Vec<RpPreset>> {
    ok_json(list_merged_presets(&state).await?)
}

pub async fn create_preset(
    State(state): State<AppState>,
    Json(mut preset): Json<RpPreset>,
) -> ApiResult<RpPreset> {
    if preset.id.trim().is_empty() {
        preset.id = format!("preset-{}", Uuid::new_v4().simple());
    }
    if preset.name.trim().is_empty() {
        return Err(ApiError::bad_request("预设名称不能为空"));
    }
    preset.is_builtin = builtin_rp_presets().iter().any(|b| b.id == preset.id);
    preset.updated_at = Utc::now().timestamp();
    state.store.upsert_rp_preset(&preset).await?;
    ok_json(preset)
}

pub async fn update_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut preset): Json<RpPreset>,
) -> ApiResult<RpPreset> {
    if preset.name.trim().is_empty() {
        return Err(ApiError::bad_request("预设名称不能为空"));
    }
    preset.id = id;
    preset.is_builtin = builtin_rp_presets().iter().any(|b| b.id == preset.id);
    preset.updated_at = Utc::now().timestamp();
    state.store.upsert_rp_preset(&preset).await?;
    ok_json(preset)
}

pub async fn delete_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let is_builtin = builtin_rp_presets().iter().any(|b| b.id == id);
    let deleted = state.store.delete_rp_preset(&id).await?;
    if is_builtin {
        return ok_json(json!({ "deleted": true, "reset_builtin": true }));
    }
    ok_json(json!({ "deleted": deleted }))
}

#[derive(Debug, Deserialize)]
pub struct ImportPresetRequest {
    #[serde(default)]
    pub name: Option<String>,
    pub json: String,
}

#[derive(Debug, Serialize)]
pub struct ImportPresetResponse {
    pub preset: RpPreset,
    pub imported_cleaner_count: usize,
    #[serde(default)]
    pub warnings: Vec<String>,
}

pub async fn import_preset(
    State(state): State<AppState>,
    Json(req): Json<ImportPresetRequest>,
) -> ApiResult<ImportPresetResponse> {
    let fallback = req
        .name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("导入预设");
    let mut bundle = import_sillytavern_preset_json(&req.json, fallback)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    if let Some(n) = req.name.as_deref().filter(|s| !s.trim().is_empty()) {
        bundle.preset.name = n.trim().to_string();
    }
    state.store.upsert_rp_preset(&bundle.preset).await?;
    for cleaner in &bundle.cleaners {
        state.store.upsert_text_cleaner(cleaner).await?;
    }
    state.clear_decision_caches();
    ok_json(ImportPresetResponse {
        preset: bundle.preset,
        imported_cleaner_count: bundle.cleaners.len(),
        warnings: bundle.warnings,
    })
}

pub async fn export_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let presets = list_merged_presets(&state).await?;
    let preset = presets
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| ApiError::not_found("未找到指定预设"))?;
    let all_cleaners = state.store.list_text_cleaners().await?;
    let cids: HashSet<&str> = preset.cleaner_ids.iter().map(String::as_str).collect();
    let cleaners: Vec<TextCleaner> = all_cleaners
        .into_iter()
        .filter(|c| cids.contains(c.id.as_str()))
        .collect();
    let raw = export_sillytavern_preset_json(&preset, &cleaners)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| ApiError::internal(e.to_string()))?;
    ok_json(val)
}

// -----------------------------------------------------------------------------
// 5. Unified Lore Packs (Worldbooks)
// -----------------------------------------------------------------------------

pub async fn list_lore_packs(State(state): State<AppState>) -> ApiResult<Vec<RpLorePackSummary>> {
    ensure_builtin_kurisu_seeded(&state).await?;
    ok_json(list_lore_pack_summaries(&state).await?)
}

#[derive(Debug, Deserialize)]
pub struct UpsertLorePackRequest {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_scan_depth")]
    pub scan_depth: u32,
    #[serde(default = "default_token_budget")]
    pub token_budget: u32,
    #[serde(default)]
    pub recursive_scanning: bool,
    #[serde(default)]
    pub fuzzy_mode: LoreFuzzyMode,
    #[serde(default = "default_fuzzy_top_k")]
    pub fuzzy_top_k: u32,
    #[serde(default = "default_fuzzy_threshold")]
    pub fuzzy_threshold: f32,
}

fn default_scan_depth() -> u32 {
    4
}
fn default_token_budget() -> u32 {
    2048
}
fn default_fuzzy_top_k() -> u32 {
    2
}
fn default_fuzzy_threshold() -> f32 {
    0.35
}

pub async fn create_lore_pack(
    State(state): State<AppState>,
    Json(req): Json<UpsertLorePackRequest>,
) -> ApiResult<RpLorePackMeta> {
    if req.name.trim().is_empty() {
        return Err(ApiError::bad_request("世界书包名称不能为空"));
    }
    let meta = RpLorePackMeta {
        pack_id: format!("pack-{}", Uuid::new_v4().simple()),
        name: req.name.trim().to_string(),
        description: req.description,
        scan_depth: req.scan_depth.max(1),
        token_budget: req.token_budget.max(64),
        recursive_scanning: req.recursive_scanning,
        fuzzy_mode: req.fuzzy_mode,
        fuzzy_top_k: req.fuzzy_top_k.clamp(1, 5),
        fuzzy_threshold: req.fuzzy_threshold.clamp(0.10, 0.95),
        updated_at: Utc::now().timestamp(),
    };
    state.store.upsert_rp_lore_pack(&meta).await?;
    ok_json(meta)
}

pub async fn update_lore_pack(
    State(state): State<AppState>,
    Path(pack_id): Path<String>,
    Json(req): Json<UpsertLorePackRequest>,
) -> ApiResult<RpLorePackMeta> {
    if req.name.trim().is_empty() {
        return Err(ApiError::bad_request("世界书包名称不能为空"));
    }
    let meta = RpLorePackMeta {
        pack_id,
        name: req.name.trim().to_string(),
        description: req.description,
        scan_depth: req.scan_depth.max(1),
        token_budget: req.token_budget.max(64),
        recursive_scanning: req.recursive_scanning,
        fuzzy_mode: req.fuzzy_mode,
        fuzzy_top_k: req.fuzzy_top_k.clamp(1, 5),
        fuzzy_threshold: req.fuzzy_threshold.clamp(0.10, 0.95),
        updated_at: Utc::now().timestamp(),
    };
    state.store.upsert_rp_lore_pack(&meta).await?;
    ok_json(meta)
}

pub async fn delete_lore_pack(
    State(state): State<AppState>,
    Path(pack_id): Path<String>,
) -> ApiResult<Value> {
    if pack_id == BUILTIN_KURISU_LORE_PACK_ID {
        return Err(ApiError::bad_request(
            "内置世界书包「牧濑红莉栖 · 记忆与情境库」不可直接删除；如需定制请先克隆",
        ));
    }
    let deleted_entries = if pack_id == UNGROUPED_LORE_PACK_ID {
        let entries = state.store.list_lore_entries().await?;
        let mut count = 0usize;
        for e in entries {
            if e.pack_id.as_deref().is_none_or(|s| s.trim().is_empty())
                && state.store.delete_lore_entry(&e.id).await?
            {
                count += 1;
            }
        }
        count
    } else {
        state.store.delete_rp_lore_pack(&pack_id).await?;
        state.store.delete_lore_entries_by_pack(&pack_id).await?
    };
    state.clear_decision_caches();
    ok_json(json!({ "deleted": true, "deleted_entries": deleted_entries }))
}

#[derive(Debug, Deserialize)]
pub struct ImportLorePackRequest {
    #[serde(default)]
    pub name: Option<String>,
    pub json: String,
}

#[derive(Debug, Serialize)]
pub struct ImportLorePackResponse {
    pub meta: RpLorePackMeta,
    pub entry_count: usize,
}

pub async fn import_lore_pack(
    State(state): State<AppState>,
    Json(req): Json<ImportLorePackRequest>,
) -> ApiResult<ImportLorePackResponse> {
    let fallback = req
        .name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("导入世界书");
    let mut bundle = import_sillytavern_worldbook_json(&req.json, fallback)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    if let Some(n) = req.name.as_deref().filter(|s| !s.trim().is_empty()) {
        bundle.meta.name = n.trim().to_string();
    }
    save_lore_pack_entries(&state, &bundle.meta, &bundle.entries).await?;
    ok_json(ImportLorePackResponse {
        meta: bundle.meta,
        entry_count: bundle.entries.len(),
    })
}

pub async fn export_lore_pack(
    State(state): State<AppState>,
    Path(pack_id): Path<String>,
) -> ApiResult<Value> {
    let all_lore = state.store.list_lore_entries().await?;
    let entries: Vec<LoreEntry> = if pack_id == UNGROUPED_LORE_PACK_ID {
        all_lore
            .into_iter()
            .filter(|e| e.pack_id.as_deref().is_none_or(|s| s.trim().is_empty()))
            .collect()
    } else {
        all_lore
            .into_iter()
            .filter(|e| e.pack_id.as_deref() == Some(pack_id.as_str()))
            .collect()
    };
    let meta = state
        .store
        .get_rp_lore_pack(&pack_id)
        .await?
        .unwrap_or_else(|| RpLorePackMeta {
            pack_id: pack_id.clone(),
            name: if pack_id == UNGROUPED_LORE_PACK_ID {
                UNGROUPED_LORE_PACK_NAME.to_string()
            } else {
                pack_id.clone()
            },
            description: String::new(),
            scan_depth: 4,
            token_budget: 2048,
            recursive_scanning: false,
            updated_at: Utc::now().timestamp(),
            ..RpLorePackMeta::default()
        });
    let raw = export_sillytavern_worldbook_json(&meta, &entries)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| ApiError::internal(e.to_string()))?;
    ok_json(val)
}

// -----------------------------------------------------------------------------
// 6. Session RP, Prompt Preview, Greeting, Message Edit / Delete / Swipe / Regenerate
// -----------------------------------------------------------------------------

pub async fn get_session_rp(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> ApiResult<AssistantSessionRpState> {
    ok_json(state.store.get_assistant_session_rp(&session_id).await?)
}

pub async fn put_session_rp(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Json(mut rp_state): Json<AssistantSessionRpState>,
) -> ApiResult<AssistantSessionRpState> {
    rp_state.session_id = session_id.clone();
    rp_state.updated_at = Utc::now().timestamp();
    // 计时与轮数由服务端维护，不接受客户端回写
    let stored = state.store.get_assistant_session_rp(&session_id).await?;
    rp_state.lore_timers = stored.lore_timers;
    rp_state.turn_count = stored.turn_count;
    state
        .store
        .save_assistant_session_rp(&session_id, &rp_state)
        .await?;
    ok_json(rp_state)
}

#[derive(Debug, Deserialize)]
pub struct PromptPreviewRequest {
    #[serde(default)]
    pub draft: Option<String>,
    #[serde(default)]
    pub context: Option<Value>,
}

pub async fn prompt_preview(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Json(req): Json<PromptPreviewRequest>,
) -> ApiResult<RpPromptPreview> {
    let cfg = state.store.get_assistant_config().await?;
    let rp = load_rp_chat_bundle(&state, &session_id, &cfg).await?;
    let account_id = active_assistant_account_id(&state).await;
    let history_msgs = if state
        .store
        .assistant_session_belongs_to(&account_id, &session_id)
        .await?
    {
        state.store.list_assistant_messages(&session_id).await?
    } else {
        Vec::new()
    };

    let skipped = history_msgs.len().saturating_sub(CHAT_HISTORY_WINDOW);
    let mut chat_pairs: Vec<(String, String)> = history_msgs
        .into_iter()
        .skip(skipped)
        .map(|m| (m.role, m.content))
        .collect();
    if let Some(draft) = req.draft.as_deref().filter(|s| !s.trim().is_empty()) {
        chat_pairs.push(("user".to_string(), draft.to_string()));
    }

    let tieba_ctx_on = preset_has_enabled_marker(&rp.preset, "tiebaContext");
    let tieba_tools_on = preset_has_enabled_marker(&rp.preset, "tiebaTools");
    let perms = state
        .assistant_permissions
        .read()
        .map(|p| p.clone())
        .unwrap_or_else(|_| cfg.permissions.clone());

    let tieba_ctx_text = if tieba_ctx_on {
        req.context
            .as_ref()
            .and_then(|ctx| sanitize_ui_context(ctx, &perms))
            .map(|sanitized| {
                let ctx_json = serde_json::to_string_pretty(&sanitized)
                    .unwrap_or_else(|_| sanitized.to_string());
                format!(
                    "当前界面参考信息：\n{}",
                    wrap_untrusted_content("ui_context", &ctx_json)
                )
            })
    } else {
        None
    };

    let rp_active = rp
        .character
        .as_ref()
        .is_some_and(|c| c.id != DEFAULT_ASSISTANT_CHARACTER_ID)
        || rp.preset.id != DEFAULT_ASSISTANT_PRESET_ID;
    let web_search_on = rp
        .preset
        .steps
        .iter()
        .any(|s| s.enabled && s.marker.as_deref() == Some("webSearch"));

    let tieba_tools_guidance = if tieba_tools_on {
        if rp_active {
            Some(tieba_prime_engine::RP_TIEBA_TOOLS_GUIDANCE.to_string())
        } else {
            Some(crate::capability_registry::render_dynamic_capability_summary())
        }
    } else {
        None
    };
    let web_search_guidance = if web_search_on {
        Some(
            if rp_active {
                tieba_prime_engine::RP_WEB_SEARCH_GUIDANCE
            } else {
                tieba_prime_engine::WEB_SEARCH_GUIDANCE
            }
            .to_string(),
        )
    } else {
        None
    };

    let scan_depth = rp
        .lore_pack_metas
        .iter()
        .map(|m| m.scan_depth)
        .max()
        .unwrap_or(4);
    let token_budget = rp
        .lore_pack_metas
        .iter()
        .map(|m| m.token_budget)
        .max()
        .unwrap_or(2048);
    let recursive_scanning = rp.lore_pack_metas.iter().any(|m| m.recursive_scanning);

    let reply_length = resolve_effective_reply_length(Some(&rp.preset), &cfg);
    // 与实际对话同一套输出上限与工具占用，保证预览的历史裁剪结果一致
    let effective_max_tokens = match state.resolve_provider_for_role("assistant").await? {
        Some(provider) => {
            let resolved = resolve_rp_effective_provider(&provider, rp.preset.sampling.clone());
            resolved.provider.max_tokens
        }
        None => rp.preset.sampling.max_tokens.unwrap_or(4096),
    };
    let tools = AssistantOrchestrator::enabled_tools_scoped(
        &effective_assistant_permissions(&perms, rp.preset.permissions.as_ref()),
        tieba_tools_on,
        preset_has_enabled_marker(&rp.preset, "rpBuilder"),
        web_search_on,
    );

    let mut assembled = assemble_rp_messages(&RpAssembleInput {
        preset: &rp.preset,
        character: rp.character.as_ref(),
        persona: rp.persona.as_ref(),
        lore_entries: &rp.lore_entries,
        lore_pack_metas: &rp.lore_pack_metas,
        cleaners: &rp.cleaners,
        chat_history: &chat_pairs,
        authors_note: &rp.session_rp.authors_note,
        authors_note_depth: rp.session_rp.authors_note_depth,
        authors_note_role: rp.session_rp.authors_note_role,
        vars: &rp.session_rp.vars,
        scan_depth,
        token_budget,
        recursive_scanning,
        rp_active,
        extra_system_blocks: &[],
        tieba_context_text: tieba_ctx_text.as_deref(),
        tieba_tools_guidance: tieba_tools_guidance.as_deref(),
        web_search_guidance: web_search_guidance.as_deref(),
        now: None,
        current_turn: rp.session_rp.turn_count.saturating_add(1),
        lore_timers: &rp.session_rp.lore_timers,
        lore_rerank: None,
        effective_max_tokens,
        max_context_override: None,
        reserved_input_tokens: rp_reserved_input_tokens(&tools, reply_length, rp_active, None),
    });
    let cue = build_reply_length_cue(reply_length, rp_active);
    let cue_tokens = estimate_tokens(cue);
    assembled.preview.messages.push(RpPromptPreviewMessage {
        role: "system".to_string(),
        source: "reply_length".to_string(),
        content: cue.to_string(),
        estimated_tokens: cue_tokens,
    });
    assembled.preview.total_estimated_tokens = assembled
        .preview
        .total_estimated_tokens
        .saturating_add(cue_tokens);
    ok_json(assembled.preview)
}

#[derive(Debug, Deserialize)]
pub struct InsertGreetingRequest {
    pub character_id: String,
    #[serde(default)]
    pub swipe_index: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct InsertGreetingResponse {
    pub session_id: String,
    pub message: AssistantChatMessage,
}

pub async fn insert_greeting(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Json(req): Json<InsertGreetingRequest>,
) -> ApiResult<InsertGreetingResponse> {
    let cfg = state.store.get_assistant_config().await?;
    let cards = list_merged_characters(&state, &cfg).await?;
    let card = cards
        .into_iter()
        .find(|c| c.id == req.character_id)
        .ok_or_else(|| ApiError::not_found("未找到指定角色卡"))?;
    let session_rp = state.store.get_assistant_session_rp(&session_id).await?;
    let personas = state.store.list_rp_personas().await?;
    let persona = session_rp
        .persona_id
        .as_deref()
        .and_then(|pid| personas.iter().find(|p| p.id == pid))
        .or_else(|| personas.iter().find(|p| p.is_default))
        .cloned();
    let user_name = persona
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "用户".to_string());

    let mut macro_ctx = RpMacroContext::new(&card.name, &user_name, "");
    macro_ctx.vars = session_rp.vars.clone();
    macro_ctx.card = Some(&card);
    macro_ctx.persona_description = persona.as_ref().map_or("", |p| p.description.as_str());

    let mut swipes: Vec<String> = Vec::new();
    if !card.first_mes.trim().is_empty() {
        swipes.push(expand_rp_macros(&card.first_mes, &mut macro_ctx));
    }
    for alt in &card.alternate_greetings {
        if !alt.trim().is_empty() {
            swipes.push(expand_rp_macros(alt, &mut macro_ctx));
        }
    }
    if swipes.is_empty() {
        return Err(ApiError::bad_request("该角色卡没有配置开场白（first_mes）"));
    }

    let idx = req
        .swipe_index
        .unwrap_or(0)
        .min((swipes.len().saturating_sub(1)) as u32);
    let content = swipes[idx as usize].clone();

    let message = AssistantChatMessage {
        id: Uuid::new_v4().to_string(),
        session_id: session_id.clone(),
        role: "assistant".to_string(),
        content,
        thinking: None,
        confirm_cards: Vec::new(),
        deep_links: Vec::new(),
        tool_steps: Vec::new(),
        attachments: Vec::new(),
        swipes,
        swipe_index: idx,
        triggered_lore: Vec::new(),
        created_at: Utc::now(),
    };
    let account_id = active_assistant_account_id(&state).await;
    state
        .store
        .append_assistant_message_for_account(&account_id, &message)
        .await?;
    ok_json(InsertGreetingResponse {
        session_id,
        message,
    })
}

#[derive(Debug, Deserialize)]
pub struct PatchMessageRequest {
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub swipe_index: Option<u32>,
}

pub async fn patch_message(
    State(state): State<AppState>,
    Path((session_id, message_id)): Path<(String, String)>,
    Json(req): Json<PatchMessageRequest>,
) -> ApiResult<AssistantChatMessage> {
    let account_id = active_assistant_account_id(&state).await;
    if !state
        .store
        .assistant_session_belongs_to(&account_id, &session_id)
        .await?
    {
        return Err(ApiError::not_found("未找到指定对话"));
    }
    let messages = state.store.list_assistant_messages(&session_id).await?;
    let mut msg = messages
        .into_iter()
        .find(|m| m.id == message_id)
        .ok_or_else(|| ApiError::not_found("未找到指定消息"))?;

    if msg.swipes.is_empty() {
        msg.swipes = vec![msg.content.clone()];
        msg.swipe_index = 0;
    }

    if let Some(new_idx) = req.swipe_index {
        let idx = (new_idx as usize).min(msg.swipes.len().saturating_sub(1));
        msg.swipe_index = idx as u32;
        msg.content = msg.swipes[idx].clone();
    }
    if let Some(new_content) = req.content {
        let idx = (msg.swipe_index as usize).min(msg.swipes.len().saturating_sub(1));
        msg.swipes[idx] = new_content.clone();
        msg.content = new_content;
    }

    state.store.update_assistant_message(&msg).await?;
    ok_json(msg)
}

#[derive(Debug, Deserialize)]
pub struct DeleteMessageQuery {
    #[serde(default)]
    pub truncate_after: bool,
}

pub async fn delete_message(
    State(state): State<AppState>,
    Path((session_id, message_id)): Path<(String, String)>,
    Query(q): Query<DeleteMessageQuery>,
) -> ApiResult<Value> {
    let account_id = active_assistant_account_id(&state).await;
    if !state
        .store
        .assistant_session_belongs_to(&account_id, &session_id)
        .await?
    {
        return Err(ApiError::not_found("未找到指定对话"));
    }
    let messages = state.store.list_assistant_messages(&session_id).await?;
    let Some(pos) = messages.iter().position(|m| m.id == message_id) else {
        return Err(ApiError::not_found("未找到指定消息"));
    };
    let ids: Vec<String> = if q.truncate_after {
        messages[pos..].iter().map(|m| m.id.clone()).collect()
    } else {
        vec![messages[pos].id.clone()]
    };
    let deleted_count = state
        .store
        .delete_assistant_message_ids(&session_id, &ids)
        .await?;
    ok_json(json!({ "deleted_count": deleted_count }))
}

#[derive(Debug, Deserialize)]
pub struct RegenerateMessageRequest {
    #[serde(default)]
    pub context: Option<Value>,
}

pub async fn regenerate_message(
    State(state): State<AppState>,
    Path((session_id, message_id)): Path<(String, String)>,
    Json(req): Json<RegenerateMessageRequest>,
) -> Result<
    (
        axum::http::HeaderMap,
        axum::response::sse::Sse<
            axum::response::sse::KeepAliveStream<CancelStream<ReceiverStream<Result<Event, Infallible>>>>,
        >,
    ),
    ApiError,
> {
    let account_id = active_assistant_account_id(&state).await;
    if !state
        .store
        .assistant_session_belongs_to(&account_id, &session_id)
        .await?
    {
        return Err(ApiError::not_found("未找到指定对话"));
    }
    let messages = state.store.list_assistant_messages(&session_id).await?;
    let Some(pos) = messages.iter().position(|m| m.id == message_id) else {
        return Err(ApiError::not_found("未找到指定消息"));
    };
    let mut target_msg = messages[pos].clone();
    if target_msg.role != "assistant" {
        return Err(ApiError::bad_request("仅支持重生成助手消息"));
    }

    // 找到紧邻该助手消息之前的用户消息作为 prompt，再之前的消息作为 history
    let prior = &messages[..pos];
    let (user_prompt, history_slice) =
        if let Some(last_user_idx) = prior.iter().rposition(|m| m.role == "user") {
            (prior[last_user_idx].content.clone(), &prior[..last_user_idx])
        } else {
            ("请继续刚才的回复。".to_string(), prior)
        };

    let history: Vec<LlmMessage> = history_slice
        .iter()
        .skip(history_slice.len().saturating_sub(CHAT_HISTORY_WINDOW))
        .map(|m| match m.role.as_str() {
            "assistant" => LlmMessage::assistant(&m.content),
            "system" => LlmMessage::system(&m.content),
            _ => LlmMessage::user(&m.content),
        })
        .collect();

    let (cfg, adapter, provider) = prepare_assistant_chat(&state).await?;
    let lore = state.store.list_lore_entries().await.unwrap_or_default();
    let active_fid = req
        .context
        .as_ref()
        .and_then(|c| c.get("fid"))
        .and_then(Value::as_i64);
    let memory_ctx = load_memory_context(&state, &cfg, active_fid).await;
    let mut rp_bundle = load_rp_chat_bundle(&state, &session_id, &cfg).await?;
    let rp_state_orig = rp_bundle.session_rp.clone();
    // 重生成重放同一轮，不推进轮数
    rp_bundle.session_rp.turn_count = rp_state_orig.turn_count.saturating_sub(1);

    let normalized_req = AssistantChatRequest {
        session_id: Some(session_id.clone()),
        message: user_prompt,
        context: req.context,
        images: Vec::new(),
    };

    let perms_ref = state.assistant_permissions.clone();
    let permissions_provider = move || {
        perms_ref
            .read()
            .map(|p| p.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    };

    let (ev_tx, mut ev_rx) = mpsc::channel::<AssistantStreamEvent>(64);
    let (sse_tx, sse_rx) = mpsc::channel::<Result<Event, Infallible>>(64);
    let _ = sse_tx.try_send(Ok(Event::default().comment("open")));

    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<Result<AssistantChatMessage, String>>();

    let state_bg = state.clone();
    let session_bg = session_id.clone();
    let executor = crate::state::ServerAssistantExecutor::new(state_bg.clone());
    let run_handle = tokio::spawn(async move {
        let res = state_bg
            .orchestrator
            .chat_stream_with_rp(
                &normalized_req,
                &cfg,
                &lore,
                memory_ctx.as_ref(),
                &rp_bundle,
                &history,
                adapter.as_ref(),
                &provider,
                &executor,
                permissions_provider,
                ev_tx,
            )
            .await;
        match res {
            Ok(outcome) => {
                persist_rp_turn(&state_bg, &session_bg, &rp_state_orig, &outcome).await;
                for card in &outcome.message.confirm_cards {
                    let _ = state_bg.store.upsert_confirm_card(card).await;
                }
                if target_msg.swipes.is_empty() {
                    target_msg.swipes = vec![target_msg.content.clone()];
                }
                target_msg.swipes.push(outcome.message.content.clone());
                target_msg.swipe_index = (target_msg.swipes.len().saturating_sub(1)) as u32;
                target_msg.content = outcome.message.content;
                target_msg.thinking = outcome.message.thinking;
                target_msg.tool_steps = outcome.message.tool_steps;
                target_msg.confirm_cards = outcome.message.confirm_cards;
                target_msg.deep_links = outcome.message.deep_links;
                target_msg.triggered_lore = outcome.message.triggered_lore;
                if let Err(err) = state_bg.store.update_assistant_message(&target_msg).await {
                    tracing::warn!("更新重生成消息失败：{err}");
                }
                let _ = done_tx.send(Ok(target_msg));
            }
            Err(err) => {
                tracing::warn!("助手重生成失败：{err}");
                let _ = done_tx.send(Err(err.to_string()));
            }
        }
    });

    let state_fwd = state.clone();
    let sid_fwd = session_id.clone();
    let fwd_handle = tokio::spawn(async move {
        while let Some(ev) = ev_rx.recv().await {
            if let AssistantStreamEvent::ConfirmCard { card } = &ev {
                let _ = state_fwd.store.upsert_confirm_card(card).await;
            }
            // Done 与 Error 由下方 oneshot 等待写库完毕后统一发出
            if matches!(
                ev,
                AssistantStreamEvent::Done { .. } | AssistantStreamEvent::Error { .. }
            ) {
                continue;
            }
            let payload = serde_json::to_string(&ev).unwrap_or_default();
            if sse_tx.send(Ok(Event::default().data(payload))).await.is_err() {
                return;
            }
        }
        match done_rx.await {
            Ok(Ok(final_target)) => {
                let payload = json!({
                    "type": "done",
                    "session_id": sid_fwd,
                    "message": final_target,
                    "message_id": final_target.id,
                    "swipes": final_target.swipes,
                    "swipe_index": final_target.swipe_index,
                    "triggered_lore": final_target.triggered_lore,
                })
                .to_string();
                let _ = sse_tx.send(Ok(Event::default().data(payload))).await;
            }
            Ok(Err(msg)) => {
                let payload = json!({ "type": "error", "message": msg }).to_string();
                let _ = sse_tx.send(Ok(Event::default().data(payload))).await;
            }
            Err(_) => {}
        }
    });

    let body_stream = CancelStream {
        inner: Box::pin(ReceiverStream::new(sse_rx)),
        _guards: (AbortOnDrop(Some(run_handle)), AbortOnDrop(Some(fwd_handle))),
    };
    let mut sse_headers = axum::http::HeaderMap::new();
    sse_headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache, no-transform"),
    );
    sse_headers.insert(
        axum::http::header::HeaderName::from_static("x-accel-buffering"),
        axum::http::HeaderValue::from_static("no"),
    );
    Ok((
        sse_headers,
        Sse::new(body_stream).keep_alive(KeepAlive::default()),
    ))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
    use serde_json::{Value, json};
    use tieba_prime_domain::{
        AssistantChatMessage, LoreEntry, LorePosition, LoreRole, LoreSecondaryLogic, TextCleaner,
        TextCleanerStage,
    };
    use tieba_prime_domain::{ModelProtocol, ModelProvider};
    use tieba_prime_engine::llm::{LlmResponse, LlmStreamChunk, LlmToolDef};
    use tieba_prime_engine::{EngineError, LlmClient, LlmMessage, ResolvedProvider};
    use tower::ServiceExt;

    use super::{list_merged_characters, load_rp_chat_bundle};
    use crate::routes::build_router;
    use crate::state::AppState;

    async fn test_state() -> AppState {
        AppState::init(crate::ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            mode: "local".to_string(),
            fixture_mode: true,
            database_url: "sqlite::memory:".to_string(),
            ..Default::default()
        })
        .await
        .unwrap()
    }

    async fn call_json(
        app: &axum::Router,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        let req = if let Some(v) = body {
            builder = builder.header("content-type", "application/json");
            builder.body(Body::from(v.to_string())).unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024)
            .await
            .unwrap();
        let val: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, val)
    }

    fn build_minimal_png_with_chara(chara_json: &str) -> Vec<u8> {
        let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let push_chunk = |out: &mut Vec<u8>, ctype: &[u8; 4], data: &[u8]| {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(ctype);
            out.extend_from_slice(data);
            // CRC32 IEEE
            let mut crc: u32 = 0xFFFF_FFFF;
            for &b in ctype.iter().chain(data.iter()) {
                crc ^= b as u32;
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                }
            }
            out.extend_from_slice(&(!crc).to_be_bytes());
        };
        let ihdr = [0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0];
        push_chunk(&mut png, b"IHDR", &ihdr);
        let mut text_data = b"chara\0".to_vec();
        text_data.extend_from_slice(BASE64_STANDARD.encode(chara_json.as_bytes()).as_bytes());
        push_chunk(&mut png, b"tEXt", &text_data);
        push_chunk(&mut png, b"IEND", &[]);
        png
    }

    #[tokio::test]
    async fn rp_overview_and_builtin_persona_sync() {
        let state = test_state().await;
        // 插入一条未分组世界书词条 + 一条含全量新字段的 LoreEntry + 一条含全部阶段字段的 TextCleaner
        let lore = LoreEntry {
            id: "ungrouped-1".to_string(),
            title: "贴吧梗词典".to_string(),
            primary_keywords: vec!["典".to_string()],
            secondary_keywords: vec!["急".to_string()],
            secondary_logic: LoreSecondaryLogic::NotAll,
            position: LorePosition::AtDepth,
            depth: 3,
            role: LoreRole::Assistant,
            case_sensitive: true,
            match_whole_words: false,
            probability: 80,
            content: "测试词条内容".to_string(),
            ..Default::default()
        };
        state.store.upsert_lore_entry(&lore).await.unwrap();

        let cleaner = TextCleaner {
            id: "cl-1".to_string(),
            name: "测试清洗".to_string(),
            enabled: true,
            stage: TextCleanerStage::AiDisplay,
            pattern: "foo".to_string(),
            replacement: "bar".to_string(),
            is_regex: false,
            order: 0,
            trim_strings: vec!["<trim>".to_string()],
            min_depth: Some(1),
            max_depth: Some(5),
            pack_id: Some("pack-test".to_string()),
        };
        state.store.upsert_text_cleaner(&cleaner).await.unwrap();

        let app = build_router(state.clone());
        let (st, val) = call_json(&app, Method::GET, "/api/assistant/rp/overview", None).await;
        assert_eq!(st, StatusCode::OK);
        let data = &val["data"];
        assert_eq!(data["default_character_id"], "builtin-assistant");
        assert_eq!(data["default_preset_id"], "builtin-default");
        assert_eq!(data["characters"][0]["id"], "builtin-assistant");
        assert_eq!(data["presets"].as_array().unwrap().len(), 5);

        // 验证 __ungrouped__ 聚合与全量字段持久化
        let packs = data["lore_packs"].as_array().unwrap();
        assert!(packs.iter().any(|p| p["pack_id"] == "__ungrouped__" && p["entry_count"] == 1));
        let reloaded_lore = state
            .store
            .list_lore_entries()
            .await
            .unwrap()
            .into_iter()
            .find(|e| e.id == "ungrouped-1")
            .unwrap();
        assert_eq!(reloaded_lore.position, LorePosition::AtDepth);
        assert_eq!(reloaded_lore.depth, 3);
        assert_eq!(reloaded_lore.role, LoreRole::Assistant);
        assert!(reloaded_lore.case_sensitive);
        assert!(!reloaded_lore.match_whole_words);
        assert_eq!(reloaded_lore.probability, 80);
        assert_eq!(reloaded_lore.secondary_logic, LoreSecondaryLogic::NotAll);

        let reloaded_cleaner = state
            .store
            .list_text_cleaners()
            .await
            .unwrap()
            .into_iter()
            .find(|c| c.id == "cl-1")
            .unwrap();
        assert_eq!(reloaded_cleaner.stage, TextCleanerStage::AiDisplay);
        assert_eq!(reloaded_cleaner.trim_strings, vec!["<trim>"]);
        assert_eq!(reloaded_cleaner.min_depth, Some(1));
        assert_eq!(reloaded_cleaner.max_depth, Some(5));
        assert_eq!(reloaded_cleaner.pack_id.as_deref(), Some("pack-test"));

        // 更新 builtin-assistant 角色卡 -> 同步到 AssistantConfig.persona_instruction
        let mut builtin = serde_json::from_value::<tieba_prime_domain::RpCharacterCard>(
            data["characters"][0].clone(),
        )
        .unwrap();
        builtin.description = "定制的默认助手人设".to_string();
        let (st, _) = call_json(
            &app,
            Method::PUT,
            "/api/assistant/rp/characters/builtin-assistant",
            Some(serde_json::to_value(&builtin).unwrap()),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let cfg = state.store.get_assistant_config().await.unwrap();
        assert_eq!(cfg.persona_instruction, "定制的默认助手人设");

        // 删除 builtin-assistant 仅重置覆盖
        let (st, del_val) = call_json(
            &app,
            Method::DELETE,
            "/api/assistant/rp/characters/builtin-assistant",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(del_val["data"]["reset_builtin"], true);
    }

    #[tokio::test]
    async fn rp_imports_prompt_preview_greeting_swipe_and_truncate() {
        let state = test_state().await;
        let app = build_router(state.clone());

        // 1. 导入 PNG 角色卡（含内嵌世界书与开场白）
        let chara_json = json!({
            "spec": "chara_card_v2",
            "spec_version": "2.0",
            "data": {
                "name": "旧书店掌柜",
                "description": "守着旧书店的 {{char}}",
                "personality": "安静温和",
                "scenario": "雨夜旧书店",
                "first_mes": "你好，{{user}}，要喝杯热茶吗？",
                "alternate_greetings": ["{{user}}，你终于来了。"],
                "character_book": {
                    "name": "书店设定集",
                    "entries": [
                        {
                            "keys": ["古书"],
                            "content": "柜台后锁着一本蓝皮古书。",
                            "enabled": true,
                            "position": "before_char"
                        }
                    ]
                }
            }
        })
        .to_string();
        let png_bytes = build_minimal_png_with_chara(&chara_json);
        let (st, imp_char) = call_json(
            &app,
            Method::POST,
            "/api/assistant/rp/characters/import",
            Some(json!({
                "filename": "bookshop.png",
                "png_base64": format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&png_bytes))
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(imp_char["data"]["card"]["name"], "旧书店掌柜");
        assert_eq!(imp_char["data"]["imported_lore_count"], 1);
        let char_id = imp_char["data"]["card"]["id"].as_str().unwrap().to_string();

        // 导出角色卡 V2 JSON
        let (st, exp_char) = call_json(
            &app,
            Method::GET,
            &format!("/api/assistant/rp/characters/{char_id}/export?format=json"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(exp_char["data"]["spec"], "chara_card_v2");

        // 2. 导入独立世界书 -> 写入统一 LoreEntry
        let wb_json = json!({
            "name": "都市传闻录",
            "entries": {
                "0": {
                    "key": ["灯塔"],
                    "content": "夜里十二点灯塔会闪三次红光。",
                    "enabled": true,
                    "position": 4,
                    "depth": 2
                }
            }
        })
        .to_string();
        let (st, imp_wb) = call_json(
            &app,
            Method::POST,
            "/api/assistant/rp/lore-packs/import",
            Some(json!({ "name": "都市传闻录", "json": wb_json })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(imp_wb["data"]["entry_count"], 1);
        let wb_pack_id = imp_wb["data"]["meta"]["pack_id"].as_str().unwrap().to_string();

        // 3. 导入 SillyTavern 预设 -> 自动追加默认关闭的 tiebaContext & tiebaTools
        let preset_json = json!({
            "temperature": 0.9,
            "prompts": [
                { "identifier": "main", "name": "主提示词", "role": "system", "content": "沉浸写作模式", "enabled": true },
                { "identifier": "chatHistory", "name": "聊天记录", "marker": true, "enabled": true }
            ]
        })
        .to_string();
        let (st, imp_preset) = call_json(
            &app,
            Method::POST,
            "/api/assistant/rp/presets/import",
            Some(json!({ "name": "纯写作预设", "json": preset_json })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let preset_id = imp_preset["data"]["preset"]["id"].as_str().unwrap().to_string();
        let steps = imp_preset["data"]["preset"]["steps"].as_array().unwrap();
        assert!(steps.iter().any(|s| s["marker"] == "tiebaTools" && s["enabled"] == false));
        assert!(steps.iter().any(|s| s["marker"] == "tiebaContext" && s["enabled"] == false));

        // 4. 创建会话并测试 /prompt-preview：默认 builtin-default 工具开启，切到导入预设工具关闭
        let sid = "sess-rp-test";
        let (st, p1) = call_json(
            &app,
            Method::POST,
            &format!("/api/assistant/sessions/{sid}/prompt-preview"),
            Some(json!({ "draft": "你好", "context": { "page": "forum", "forum_name": "测试吧" } })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(p1["data"]["tieba_tools_enabled"], true);
        assert_eq!(p1["data"]["tieba_context_enabled"], true);

        let (st, _) = call_json(
            &app,
            Method::PUT,
            &format!("/api/assistant/sessions/{sid}/rp"),
            Some(json!({
                "character_id": char_id,
                "preset_id": preset_id,
                "active_lore_pack_ids": [wb_pack_id],
                "authors_note": "",
                "authors_note_depth": 4,
                "authors_note_role": "system",
                "vars": {}
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, p2) = call_json(
            &app,
            Method::POST,
            &format!("/api/assistant/sessions/{sid}/prompt-preview"),
            Some(json!({ "draft": "昨晚灯塔亮了吗？古书在哪？" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(p2["data"]["tieba_tools_enabled"], false);
        assert_eq!(p2["data"]["tieba_context_enabled"], false);
        assert!(p2["data"]["triggered_lore"].as_array().unwrap().len() >= 2);

        // 5. 插入角色开场白 -> 验证 swipes 切换与内容编辑 -> 插入后续消息并 truncate_after 删除
        let (st, greet) = call_json(
            &app,
            Method::POST,
            &format!("/api/assistant/sessions/{sid}/greeting"),
            Some(json!({ "character_id": char_id, "swipe_index": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let msg_id = greet["data"]["message"]["id"].as_str().unwrap().to_string();
        assert_eq!(greet["data"]["message"]["swipes"].as_array().unwrap().len(), 2);

        let (st, swiped) = call_json(
            &app,
            Method::PATCH,
            &format!("/api/assistant/sessions/{sid}/messages/{msg_id}"),
            Some(json!({ "swipe_index": 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(swiped["data"]["swipe_index"], 1);
        assert!(swiped["data"]["content"].as_str().unwrap().contains("终于来了"));

        let (st, edited) = call_json(
            &app,
            Method::PATCH,
            &format!("/api/assistant/sessions/{sid}/messages/{msg_id}"),
            Some(json!({ "content": "手工修订后的开场白" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(edited["data"]["content"], "手工修订后的开场白");
        assert_eq!(edited["data"]["swipes"][1], "手工修订后的开场白");

        let acct_id = crate::routes::assistant::active_assistant_account_id(&state).await;
        let follow = AssistantChatMessage {
            id: "msg-follow".to_string(),
            session_id: sid.to_string(),
            role: "user".to_string(),
            content: "我坐下了".to_string(),
            thinking: None,
            confirm_cards: Vec::new(),
            deep_links: Vec::new(),
            tool_steps: Vec::new(),
            attachments: Vec::new(),
            swipes: Vec::new(),
            swipe_index: 0,
            triggered_lore: Vec::new(),
            created_at: chrono::Utc::now(),
        };
        state
            .store
            .append_assistant_message_for_account(&acct_id, &follow)
            .await
            .unwrap();

        let (st, del) = call_json(
            &app,
            Method::DELETE,
            &format!("/api/assistant/sessions/{sid}/messages/{msg_id}?truncate_after=true"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(del["data"]["deleted_count"], 2);
        assert!(state.store.list_assistant_messages(sid).await.unwrap().is_empty());
    }

    struct EchoLlm;

    #[async_trait::async_trait]
    impl LlmClient for EchoLlm {
        async fn complete(
            &self,
            _provider: &ResolvedProvider,
            _messages: &[LlmMessage],
            _tools: &[LlmToolDef],
        ) -> Result<LlmResponse, EngineError> {
            Ok(LlmResponse {
                content: "好的".to_string(),
                ..Default::default()
            })
        }

        async fn stream_complete(
            &self,
            _provider: &ResolvedProvider,
            _messages: &[LlmMessage],
            _tools: &[LlmToolDef],
        ) -> Result<
            std::pin::Pin<
                Box<dyn futures_util::Stream<Item = Result<LlmStreamChunk, EngineError>> + Send>,
            >,
            EngineError,
        > {
            unreachable!("non-stream path expected")
        }
    }

    async fn chat_ready_state() -> AppState {
        let mut state = test_state().await;
        state.llm = std::sync::Arc::new(EchoLlm);
        let provider = ModelProvider {
            id: "mock-llm".to_string(),
            name: "测试模型".to_string(),
            protocol: ModelProtocol::OpenAiCompat,
            base_url: "http://127.0.0.1:9/v1".to_string(),
            model_name: "mock-1".to_string(),
            has_api_key: true,
            extra_headers: Vec::new(),
            supports_vision: false,
            supports_tools: true,
            thinking_effort: Default::default(),
            max_tokens: 2048,
            temperature: 0.2,
            timeout_secs: 30,
            enabled: true,
            updated_at: chrono::Utc::now(),
        };
        state
            .store
            .upsert_model_provider(&provider, Some("sk-mock"))
            .await
            .unwrap();
        state
    }

    fn triggered(val: &Value) -> Vec<(String, String)> {
        val["data"]["triggered_lore"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|t| {
                        (
                            t["entry_id"].as_str().unwrap_or_default().to_string(),
                            t["mode"].as_str().unwrap_or_default().to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn rp_prompt_preview_trims_by_max_context_and_appends_reply_length() {
        let state = test_state().await;
        let app = build_router(state.clone());
        let sid = "s-context";
        for i in 0..30 {
            let mut msg = AssistantChatMessage {
                id: format!("ctx-{i}"),
                session_id: sid.to_string(),
                role: if i % 2 == 0 { "user" } else { "assistant" }.to_string(),
                content: format!("第{i}条{}", "字".repeat(400)),
                thinking: None,
                confirm_cards: Vec::new(),
                deep_links: Vec::new(),
                tool_steps: Vec::new(),
                attachments: Vec::new(),
                swipes: Vec::new(),
                swipe_index: 0,
                triggered_lore: Vec::new(),
                created_at: chrono::Utc::now(),
            };
            msg.created_at += chrono::Duration::milliseconds(i);
            let account = super::super::assistant::active_assistant_account_id(&state).await;
            state
                .store
                .append_assistant_message_for_account(&account, &msg)
                .await
                .unwrap();
        }
        let (st, preset) = call_json(
            &app,
            Method::POST,
            "/api/assistant/rp/presets",
            Some(json!({
                "name": "紧上下文",
                "sampling": { "max_context": 3000, "max_tokens": 500 },
                "reply_length": "detailed",
                "steps": []
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{preset}");
        assert_eq!(preset["data"]["sampling"]["max_context"], 3000);
        let (st, _) = call_json(
            &app,
            Method::PUT,
            &format!("/api/assistant/sessions/{sid}/rp"),
            Some(json!({ "preset_id": preset["data"]["id"] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, val) = call_json(
            &app,
            Method::POST,
            &format!("/api/assistant/sessions/{sid}/prompt-preview"),
            Some(json!({ "draft": "最新问题" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{val}");
        let data = &val["data"];
        assert_eq!(data["max_context"], 3000);
        let messages = data["messages"].as_array().unwrap();
        let last = messages.last().unwrap();
        assert_eq!(last["source"], "reply_length");
        assert_eq!(last["role"], "system");
        assert!(last["content"].as_str().unwrap().contains("详聊"));
        let total: u64 = messages
            .iter()
            .map(|m| m["estimated_tokens"].as_u64().unwrap())
            .sum();
        assert_eq!(data["total_estimated_tokens"].as_u64().unwrap(), total);
        let history: Vec<&str> = messages
            .iter()
            .filter_map(|m| m["content"].as_str())
            .filter(|c| c.starts_with('第'))
            .collect();
        assert!(!history.is_empty() && history.len() < 30, "{val}");
        assert!(history.last().unwrap().starts_with("第29条"));
        assert!(messages.iter().any(|m| m["content"] == "最新问题"));
    }

    #[tokio::test]
    async fn rp_default_character_inheritance_and_private_lore_isolation() {
        let state = test_state().await;
        let app = build_router(state.clone());
        let preview = |sid: &'static str, draft: &'static str| {
            let app = app.clone();
            async move {
                call_json(
                    &app,
                    Method::POST,
                    &format!("/api/assistant/sessions/{sid}/prompt-preview"),
                    Some(json!({ "draft": draft })),
                )
                .await
                .1
            }
        };
        let kurisu_hits = |val: &Value| {
            triggered(val)
                .into_iter()
                .filter(|(id, _)| id.starts_with("kurisu-"))
                .count()
        };

        // 默认助手：即使全局挂载了红莉栖世界书也不会触发
        let (st, overview) = call_json(&app, Method::GET, "/api/assistant/rp/overview", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(overview["data"]["default_character_id"], "builtin-assistant");
        let mut cfg = state.store.get_assistant_config().await.unwrap();
        cfg.mounted_lore_ids = vec!["builtin-kurisu-worldbook".to_string()];
        state.store.save_assistant_config(&cfg).await.unwrap();
        let val = preview("s-default", "Amadeus 今天生日想吃蛋糕吗").await;
        assert_eq!(kurisu_hits(&val), 0, "{val}");

        // 全局默认角色改为红莉栖：新会话继承角色、预设与世界书
        cfg.mounted_lore_ids.clear();
        cfg.default_character_id = "builtin-kurisu".to_string();
        state.store.save_assistant_config(&cfg).await.unwrap();
        let (_, overview) = call_json(&app, Method::GET, "/api/assistant/rp/overview", None).await;
        assert_eq!(overview["data"]["default_character_id"], "builtin-kurisu");
        assert_eq!(overview["data"]["default_preset_id"], "builtin-kurisu-preset");
        let val = preview("s-inherit", "今天是你的生日，想吃蛋糕吗").await;
        assert!(kurisu_hits(&val) > 0, "{val}");
        let bundle = load_rp_chat_bundle(&state, "s-inherit", &cfg).await.unwrap();
        assert_eq!(bundle.preset.id, "builtin-kurisu-preset");

        // 会话显式选择优先于全局默认
        let (st, _) = call_json(
            &app,
            Method::PUT,
            "/api/assistant/sessions/s-explicit/rp",
            Some(json!({ "character_id": "builtin-assistant" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let bundle = load_rp_chat_bundle(&state, "s-explicit", &cfg).await.unwrap();
        assert_eq!(bundle.preset.id, "builtin-default");
    }

    #[tokio::test]
    async fn rp_lore_timers_and_turn_count_persist_across_chat_turns() {
        let state = chat_ready_state().await;
        state
            .store
            .upsert_lore_entry(&LoreEntry {
                id: "timed".to_string(),
                title: "拉面记忆".to_string(),
                primary_keywords: vec!["拉面".to_string()],
                content: "深夜的拉面摊".to_string(),
                pack_id: Some("wb-timed".to_string()),
                sticky: 2,
                ..Default::default()
            })
            .await
            .unwrap();
        let app = build_router(state.clone());
        let sid = "s-timers";
        let settings = json!({ "active_lore_pack_ids": ["wb-timed"] });
        let uri = format!("/api/assistant/sessions/{sid}/rp");
        let (st, _) = call_json(&app, Method::PUT, &uri, Some(settings.clone())).await;
        assert_eq!(st, StatusCode::OK);

        let chat = |message: &'static str| {
            let app = app.clone();
            async move {
                let (st, val) = call_json(
                    &app,
                    Method::POST,
                    "/api/assistant/chat",
                    Some(json!({ "session_id": "s-timers", "message": message })),
                )
                .await;
                assert_eq!(st, StatusCode::OK, "{val}");
                val
            }
        };
        chat("去吃拉面").await;
        let stored = state.store.get_assistant_session_rp(sid).await.unwrap();
        assert_eq!(stored.turn_count, 1);
        assert_eq!(stored.lore_timers["timed"].sticky_until_turn, 3);

        // 客户端保存设置时不带计时字段，服务端保留
        let (_, saved) = call_json(&app, Method::PUT, &uri, Some(settings)).await;
        assert_eq!(saved["data"]["turn_count"], 1);

        let second = chat("换个话题").await;
        assert_eq!(triggered(&second), [("timed".to_string(), "sticky".to_string())]);
        assert_eq!(state.store.get_assistant_session_rp(sid).await.unwrap().turn_count, 2);

        let (st, _) = call_json(
            &app,
            Method::DELETE,
            &format!("/api/assistant/sessions/{sid}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(state.store.get_assistant_session_rp(sid).await.unwrap().turn_count, 0);
    }

    #[tokio::test]
    async fn rp_whole_card_png_export_import_and_stored_image() {
        let dir = std::env::temp_dir().join(format!("tp-rp-cards-{}", uuid::Uuid::new_v4()));
        let mut state = test_state().await;
        state.data_dir = Some(dir.clone());
        let app = build_router(state.clone());

        let fetch = |uri: &'static str, accept: Option<&'static str>| {
            let app = app.clone();
            async move {
                let mut req = Request::builder().method(Method::GET).uri(uri);
                if let Some(accept) = accept {
                    req = req.header("accept", accept);
                }
                let resp = app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
                assert_eq!(resp.status(), StatusCode::OK);
                let header = |name: &str| {
                    resp.headers()
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string()
                };
                let (kind, disposition) =
                    (header("content-type"), header("content-disposition"));
                let body = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024)
                    .await
                    .unwrap();
                (kind, disposition, body)
            }
        };

        let uri = "/api/assistant/rp/characters/builtin-kurisu/export?format=png";
        let (kind, disposition, png) = fetch(uri, None).await;
        assert_eq!(kind, "image/png");
        assert!(disposition.starts_with("attachment;"), "{disposition}");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let bare = "/api/assistant/rp/characters/builtin-kurisu/export";
        assert_eq!(fetch(bare, None).await.0, "image/png");
        assert!(fetch(bare, Some("application/json")).await.0.starts_with("application/json"));

        let (st, imported) = call_json(
            &app,
            Method::POST,
            "/api/assistant/rp/characters/import",
            Some(json!({ "png_base64": BASE64_STANDARD.encode(&png) })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{imported}");
        let data = &imported["data"];
        assert_eq!(data["imported_lore_count"], 332);
        assert_eq!(data["imported_lore_pack"]["fuzzy_mode"], "local_bm25");
        assert_eq!(data["card"]["default_preset_id"], data["imported_preset"]["id"]);
        assert!(
            data["card"]["avatar_data_url"]
                .as_str()
                .is_some_and(|a| a.starts_with("data:image/png;base64,"))
        );
        let id = data["card"]["id"].as_str().unwrap().to_string();
        let file = dir.join("rp_cards").join(format!("{id}.png"));
        assert!(file.is_file());

        // 前端不回传头像与默认预设时保持原值
        let mut card = data["card"].clone();
        let map = card.as_object_mut().unwrap();
        map.remove("avatar_data_url");
        map.remove("default_preset_id");
        let card_uri = format!("/api/assistant/rp/characters/{id}");
        let (st, updated) = call_json(&app, Method::PUT, &card_uri, Some(card)).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(updated["data"]["avatar_data_url"], data["card"]["avatar_data_url"]);
        assert_eq!(updated["data"]["default_preset_id"], data["card"]["default_preset_id"]);

        let (st, _) = call_json(&app, Method::DELETE, &card_uri, None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!file.exists());

        // 内置卡带封面下发，但种子记录不在库内重复存图
        let cards = list_merged_characters(&state, &state.store.get_assistant_config().await.unwrap())
            .await
            .unwrap();
        assert!(cards[0].avatar_data_url.is_some() && cards[1].avatar_data_url.is_some());
        let seeded = state.store.get_rp_character("builtin-kurisu").await.unwrap().unwrap();
        assert!(seeded.avatar_data_url.is_none());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn rp_preset_import_accepts_bodies_over_the_default_limit() {
        let state = test_state().await;
        let app = build_router(state);
        let preset = json!({
            "prompts": [{ "identifier": "a", "content": "x".repeat(3 * 1024 * 1024) }]
        })
        .to_string();
        let (st, _) = call_json(
            &app,
            Method::POST,
            "/api/assistant/rp/presets/import",
            Some(json!({ "json": preset })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }

    #[tokio::test]
    async fn rp_binary_card_upload_scopes_imported_regex() {
        let state = test_state().await;
        let app = build_router(state.clone());
        let card = json!({"spec": "chara_card_v2", "data": {
            "name": "二进制卡", "first_mes": "hi", "extensions": {"regex_scripts": [
                {"scriptName": "显示", "findRegex": "a", "replaceString": "b", "placement": [2]}
            ]}
        }});
        let png = build_minimal_png_with_chara(&card.to_string());
        let upload = |content_type: &'static str, body: Vec<u8>| {
            let app = app.clone();
            async move {
                let req = Request::builder()
                    .method(Method::POST)
                    .uri("/api/assistant/rp/characters/import?filename=card.png")
                    .header("content-type", content_type)
                    .body(Body::from(body))
                    .unwrap();
                let resp = app.oneshot(req).await.unwrap();
                let status = resp.status();
                let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
                (status, serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))
            }
        };
        // 浏览器简单请求类型一律拒绝
        for simple in ["text/plain", "multipart/form-data"] {
            let (st, _) = upload(simple, png.clone()).await;
            assert_eq!(st, StatusCode::BAD_REQUEST);
        }
        let (st, val) = upload("application/octet-stream", png.clone()).await;
        assert_eq!(st, StatusCode::OK, "{val}");
        let card_id = val["data"]["card"]["id"].as_str().unwrap().to_string();
        assert!(val["data"]["card"]["avatar_data_url"].as_str().unwrap().starts_with("data:image/png;"));
        assert_eq!(val["data"]["imported_cleaner_count"], 2);

        let cfg = state.store.get_assistant_config().await.unwrap();
        let imported_in = |bundle: &tieba_prime_engine::RpChatBundle| {
            bundle
                .cleaners
                .iter()
                .filter(|c| c.pack_id.as_deref() == Some(card_id.as_str()))
                .count()
        };
        let default = load_rp_chat_bundle(&state, "s-plain", &cfg).await.unwrap();
        assert_eq!(imported_in(&default), 0);
        for (sid, character, expected) in
            [("s-card", card_id.as_str(), 2), ("s-kurisu", "builtin-kurisu", 0)]
        {
            let (st, _) = call_json(
                &app,
                Method::PUT,
                &format!("/api/assistant/sessions/{sid}/rp"),
                Some(json!({ "character_id": character })),
            )
            .await;
            assert_eq!(st, StatusCode::OK);
            let bundle = load_rp_chat_bundle(&state, sid, &cfg).await.unwrap();
            assert_eq!(imported_in(&bundle), expected, "{character}");
        }
    }

    #[tokio::test]
    async fn rp_builtin_kurisu_worldbook_upgrades_old_databases_once() {
        let state = test_state().await;
        let builtin = tieba_prime_engine::builtin_kurisu_lore_entries();
        // 模拟旧库：仅前 330 条，且缺少递归控制；另有一条用户改过的内置词条与一条自建词条
        let mut old: Vec<LoreEntry> = builtin[..330].to_vec();
        old[0].prevent_recursion = false;
        old[1].content = "旧版正文".to_string();
        old[2].content = "用户改过".to_string();
        old[2].user_modified = true;
        old.push(LoreEntry {
            id: "my-custom".to_string(),
            content: "自建词条".to_string(),
            pack_id: Some(super::BUILTIN_KURISU_LORE_PACK_ID.to_string()),
            ..Default::default()
        });
        state.store.import_rules_atomic(&[], &old, &[]).await.unwrap();
        state
            .store
            .upsert_rp_lore_pack(&tieba_prime_engine::builtin_kurisu_lore_pack_meta())
            .await
            .unwrap();

        super::ensure_builtin_kurisu_seeded(&state).await.unwrap();
        let load = || async {
            state
                .store
                .list_lore_entries()
                .await
                .unwrap()
                .into_iter()
                .filter(|e| e.pack_id.as_deref() == Some(super::BUILTIN_KURISU_LORE_PACK_ID))
                .map(|e| (e.id.clone(), e))
                .collect::<std::collections::HashMap<_, _>>()
        };
        let after = load().await;
        assert_eq!(after.len(), 333);
        assert!(after.contains_key("kurisu-331") && after.contains_key("kurisu-332"));
        assert!(after["kurisu-001"].prevent_recursion);
        assert_eq!(after["kurisu-002"].content, builtin[1].content);
        assert_eq!(after["kurisu-003"].content, "用户改过");
        assert_eq!(after["my-custom"].content, "自建词条");

        // 同一进程内不再重复核对
        assert!(state.store.delete_lore_entry("kurisu-332").await.unwrap());
        super::ensure_builtin_kurisu_seeded(&state).await.unwrap();
        assert_eq!(load().await.len(), 332);
        // 再次启动（标记复位）时补齐，且结果稳定
        state
            .kurisu_upgrade_checked
            .store(false, std::sync::atomic::Ordering::Release);
        super::ensure_builtin_kurisu_seeded(&state).await.unwrap();
        let again = load().await;
        assert_eq!(again.len(), 333);
        assert_eq!(again["kurisu-003"].content, "用户改过");
    }
}
