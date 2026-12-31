//! 角色卡工坊（`rpBuilder`）4 个原生助手工具的服务器端执行器

use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use chrono::Utc;
use serde_json::{Value, json};
use tieba_prime_domain::{
    LoreEntry, LorePosition, LoreRole, LoreScope, LoreSecondaryLogic, RpCharacterCard,
    RpLorePackMeta, is_rp_private_lore_pack,
};
use uuid::Uuid;

use super::AppState;

fn parse_str_array(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub(super) async fn dispatch_rp_builder_tool(
    state: &AppState,
    tool_name: &str,
    args: &Value,
) -> Result<(String, Value)> {
    match tool_name {
        "rp_list_assets" => {
            // 确保内置牧濑红莉栖 332 条世界书已幂等初始化
            let _ = crate::routes::assistant_rp::ensure_builtin_kurisu_seeded(state).await;

            let filter_pack = args
                .get("pack_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let sample_limit = args
                .get("sample_limit")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .clamp(1, 30) as usize;

            let cfg = state.store.get_assistant_config().await?;
            let characters = crate::routes::assistant_rp::list_merged_characters(state, &cfg)
                .await
                .map_err(|_| anyhow!("读取角色卡列表失败"))?;
            let personas = state.store.list_rp_personas().await?;
            let pack_metas = state.store.list_rp_lore_packs().await?;
            let all_entries = state.store.list_lore_entries().await?;

            let mut by_pack: BTreeMap<String, Vec<&LoreEntry>> = BTreeMap::new();
            for e in &all_entries {
                if let Some(pid) = e.pack_id.as_deref() {
                    by_pack.entry(pid.to_string()).or_default().push(e);
                }
            }

            let packs_json: Vec<Value> = pack_metas
                .iter()
                .filter(|m| filter_pack.map(|fp| m.pack_id == fp).unwrap_or(true))
                .map(|m| {
                    let entries = by_pack.get(&m.pack_id).map(Vec::as_slice).unwrap_or(&[]);
                    let enabled_count = entries.iter().filter(|e| e.enabled).count();
                    let constant_count = entries.iter().filter(|e| e.always_active).count();
                    let samples: Vec<Value> = entries
                        .iter()
                        .take(sample_limit)
                        .map(|e| {
                            json!({
                                "id": e.id,
                                "title": e.title,
                                "always_active": e.always_active,
                                "position": e.position,
                                "depth": e.depth,
                                "role": e.role,
                                "priority": e.priority,
                                "primary_keywords": e.primary_keywords,
                                "exclude_recursion": e.exclude_recursion,
                                "prevent_recursion": e.prevent_recursion,
                                "sticky": e.sticky,
                                "cooldown": e.cooldown,
                                "delay": e.delay,
                                "content_preview": e.content.chars().take(120).collect::<String>(),
                            })
                        })
                        .collect();
                    json!({
                        "pack_id": m.pack_id,
                        "name": m.name,
                        "description": m.description,
                        "fuzzy_mode": m.fuzzy_mode,
                        "fuzzy_top_k": m.fuzzy_top_k,
                        "fuzzy_threshold": m.fuzzy_threshold,
                        "token_budget": m.token_budget,
                        "scan_depth": m.scan_depth,
                        "recursive_scanning": m.recursive_scanning,
                        "entry_count": entries.len(),
                        "enabled_count": enabled_count,
                        "constant_count": constant_count,
                        "sample_entries": samples,
                    })
                })
                .collect();

            let chars_json: Vec<Value> = characters
                .into_iter()
                .map(|c| {
                    json!({
                        "id": c.id,
                        "name": c.name,
                        "is_builtin": c.id.starts_with("builtin-"),
                        "tags": c.tags,
                        "bound_lore_pack_ids": c.bound_lore_pack_ids,
                        "description_preview": c.description.chars().take(120).collect::<String>(),
                    })
                })
                .collect();

            let personas_json: Vec<Value> = personas
                .into_iter()
                .map(|p| {
                    json!({
                        "id": p.id,
                        "name": p.name,
                        "is_default": p.is_default,
                    })
                })
                .collect();

            let summary = format!(
                "已盘点 {} 张角色卡、{} 个用户人设、{} 个世界书包",
                chars_json.len(),
                personas_json.len(),
                packs_json.len()
            );
            Ok((
                summary,
                json!({
                    "ok": true,
                    "characters": chars_json,
                    "personas": personas_json,
                    "lore_packs": packs_json,
                }),
            ))
        }

        "rp_save_character" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let description = args
                .get("description")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if name.is_empty() || description.is_empty() {
                return Err(anyhow!("角色卡 name 与 description 均不能为空"));
            }

            let provided_id = args
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());

            if let Some(id) = provided_id
                && id.starts_with("builtin-")
            {
                return Err(anyhow!(
                    "禁止直接覆盖内置角色卡 `{id}`；请使用自定义 ID（如 `custom-xxx`）或先克隆后再修改"
                ));
            }

            let card_id = provided_id
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("char-{}", Uuid::new_v4().simple()));

            let existing = state.store.get_rp_character(&card_id).await?;
            let opt_str = |k: &str, fallback: String| -> String {
                args.get(k)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or(fallback)
            };

            let card = RpCharacterCard {
                id: card_id.clone(),
                name: name.to_string(),
                avatar_data_url: existing
                    .as_ref()
                    .and_then(|c| c.avatar_data_url.clone()),
                description: description.to_string(),
                personality: opt_str(
                    "personality",
                    existing.as_ref().map(|c| c.personality.clone()).unwrap_or_default(),
                ),
                scenario: opt_str(
                    "scenario",
                    existing.as_ref().map(|c| c.scenario.clone()).unwrap_or_default(),
                ),
                first_mes: opt_str(
                    "first_mes",
                    existing.as_ref().map(|c| c.first_mes.clone()).unwrap_or_default(),
                ),
                mes_example: opt_str(
                    "mes_example",
                    existing.as_ref().map(|c| c.mes_example.clone()).unwrap_or_default(),
                ),
                system_prompt: opt_str(
                    "system_prompt",
                    existing.as_ref().map(|c| c.system_prompt.clone()).unwrap_or_default(),
                ),
                post_history_instructions: opt_str(
                    "post_history_instructions",
                    existing
                        .as_ref()
                        .map(|c| c.post_history_instructions.clone())
                        .unwrap_or_default(),
                ),
                creator_notes: opt_str(
                    "creator_notes",
                    existing.as_ref().map(|c| c.creator_notes.clone()).unwrap_or_default(),
                ),
                creator: existing
                    .as_ref()
                    .map(|c| c.creator.clone())
                    .unwrap_or_else(|| "rp-workshop".to_string()),
                created_at: existing
                    .as_ref()
                    .map(|c| c.created_at)
                    .unwrap_or_else(|| Utc::now().timestamp()),
                tags: if args.get("tags").is_some() {
                    parse_str_array(args, "tags")
                } else {
                    existing.as_ref().map(|c| c.tags.clone()).unwrap_or_default()
                },
                alternate_greetings: if args.get("alternate_greetings").is_some() {
                    parse_str_array(args, "alternate_greetings")
                } else {
                    existing
                        .as_ref()
                        .map(|c| c.alternate_greetings.clone())
                        .unwrap_or_default()
                },
                bound_lore_pack_ids: if args.get("bound_lore_pack_ids").is_some() {
                    parse_str_array(args, "bound_lore_pack_ids")
                } else {
                    existing
                        .as_ref()
                        .map(|c| c.bound_lore_pack_ids.clone())
                        .unwrap_or_default()
                },
                cleaner_ids: existing
                    .as_ref()
                    .map(|c| c.cleaner_ids.clone())
                    .unwrap_or_default(),
                default_preset_id: existing
                    .as_ref()
                    .and_then(|c| c.default_preset_id.clone()),
                updated_at: Utc::now().timestamp(),
            };
            state.store.upsert_rp_character(&card).await?;
            let action = if existing.is_some() {
                "updated"
            } else {
                "created"
            };
            Ok((
                format!(
                    "已{}角色卡「{}」（{}）",
                    if existing.is_some() { "更新" } else { "创建" },
                    card.name,
                    card.id
                ),
                json!({
                    "ok": true,
                    "action": action,
                    "character_id": card.id,
                    "name": card.name,
                    "bound_lore_pack_ids": card.bound_lore_pack_ids,
                }),
            ))
        }

        "rp_save_lore_entry" => {
            let pack_id = args
                .get("pack_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if pack_id.is_empty() {
                return Err(anyhow!("pack_id 不能为空"));
            }
            if pack_id.starts_with("builtin-") {
                return Err(anyhow!(
                    "禁止直接写入内置世界书包 `{pack_id}`；请使用自定义 pack_id（如 `custom-xxx`）或先克隆后再编辑"
                ));
            }
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let content = args
                .get("content")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if title.is_empty() || content.is_empty() {
                return Err(anyhow!("世界书条目 title 与 content 均不能为空"));
            }

            let provided_id = args
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(id) = provided_id
                && (id.starts_with("builtin-") || id.starts_with("kurisu-"))
            {
                return Err(anyhow!("禁止直接覆盖内置世界书条目 `{id}`，请使用新 ID"));
            }

            let now = Utc::now();
            // 若目标世界书包元信息不存在，自动创建
            if state.store.get_rp_lore_pack(pack_id).await?.is_none() {
                let pack_name = args
                    .get("pack_name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(pack_id);
                state
                    .store
                    .upsert_rp_lore_pack(&RpLorePackMeta {
                        pack_id: pack_id.to_string(),
                        name: pack_name.to_string(),
                        updated_at: now.timestamp(),
                        ..RpLorePackMeta::default()
                    })
                    .await?;
            }

            let entry_id = provided_id
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("lore-{}", Uuid::new_v4().simple()));
            let existing = state
                .store
                .list_lore_entries()
                .await?
                .into_iter()
                .find(|e| e.id == entry_id);
            if let Some(ex) = existing.as_ref()
                && ex.pack_id.as_deref().is_some_and(|p| p.starts_with("builtin-"))
            {
                return Err(anyhow!("禁止通过已有 ID 覆盖内置世界书包条目"));
            }

            let position = match args
                .get("position")
                .and_then(Value::as_str)
                .unwrap_or("before_char")
            {
                "after_char" => LorePosition::AfterChar,
                "at_depth" => LorePosition::AtDepth,
                _ => LorePosition::BeforeChar,
            };
            let role = match args.get("role").and_then(Value::as_str).unwrap_or("system") {
                "user" => LoreRole::User,
                "assistant" => LoreRole::Assistant,
                _ => LoreRole::System,
            };
            let secondary_logic = match args
                .get("secondary_logic")
                .and_then(Value::as_str)
                .unwrap_or("and_any")
            {
                "and_all" => LoreSecondaryLogic::AndAll,
                "not_any" => LoreSecondaryLogic::NotAny,
                "not_all" => LoreSecondaryLogic::NotAll,
                _ => LoreSecondaryLogic::AndAny,
            };
            let depth = args
                .get("depth")
                .and_then(Value::as_u64)
                .unwrap_or(4)
                .min(20) as u32;
            let priority = args
                .get("priority")
                .and_then(Value::as_i64)
                .unwrap_or(100)
                .clamp(-1000, 10000) as i32;
            let always_active = args
                .get("always_active")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let category = args
                .get("category")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("worldbuilding")
                .to_string();

            let primary_keywords: Vec<String> = parse_str_array(args, "primary_keywords")
                .into_iter()
                .filter(|kw| kw.chars().count() >= 2)
                .collect();
            let secondary_keywords = parse_str_array(args, "secondary_keywords");

            // 轮次计时：未传入时沿用原条目
            let turns = |key: &str, previous: Option<u32>| {
                args.get(key)
                    .and_then(Value::as_u64)
                    .map(|n| n.min(1000) as u32)
                    .or(previous)
                    .unwrap_or(0)
            };
            let sticky = turns("sticky", existing.as_ref().map(|e| e.sticky));
            let cooldown = turns("cooldown", existing.as_ref().map(|e| e.cooldown));
            let delay = turns("delay", existing.as_ref().map(|e| e.delay));

            let entry = LoreEntry {
                id: entry_id.clone(),
                title: title.to_string(),
                category,
                enabled: true,
                always_active,
                primary_keywords,
                secondary_keywords,
                secondary_logic,
                is_regex: false,
                priority,
                content: content.to_string(),
                shared_with_assistant: !is_rp_private_lore_pack(pack_id),
                // 角色扮演设定不进入巡逻审核知识
                shared_with_analysis: false,
                sticky,
                cooldown,
                delay,
                updated_at: now,
                scope: LoreScope::Global,
                fid: None,
                pack_id: Some(pack_id.to_string()),
                position,
                depth,
                role,
                case_sensitive: false,
                match_whole_words: false,
                probability: 100,
                exclude_recursion: args
                    .get("exclude_recursion")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                prevent_recursion: args
                    .get("prevent_recursion")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                ..LoreEntry::default()
            };
            state.store.upsert_lore_entry(&entry).await?;
            state.clear_decision_caches();

            let action = if existing.is_some() {
                "updated"
            } else {
                "created"
            };
            Ok((
                format!(
                    "已{}世界书条目「{}」（包 {}）",
                    if existing.is_some() { "更新" } else { "创建" },
                    entry.title,
                    pack_id
                ),
                json!({
                    "ok": true,
                    "action": action,
                    "entry_id": entry.id,
                    "pack_id": pack_id,
                    "title": entry.title,
                    "position": entry.position,
                    "depth": entry.depth,
                    "primary_keywords": entry.primary_keywords,
                }),
            ))
        }

        "rp_delete_lore_entry" => {
            let entry_id = args
                .get("entry_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if entry_id.is_empty() {
                return Err(anyhow!("entry_id 不能为空"));
            }
            if entry_id.starts_with("builtin-") || entry_id.starts_with("kurisu-") {
                return Err(anyhow!(
                    "禁止直接删除内置世界书条目 `{entry_id}`；如需定制请先克隆为自定义世界书包"
                ));
            }
            let Some(existing) = state
                .store
                .list_lore_entries()
                .await?
                .into_iter()
                .find(|e| e.id == entry_id)
            else {
                return Err(anyhow!("未找到世界书条目 `{entry_id}`"));
            };
            if let Some(pid) = existing.pack_id.as_deref()
                && pid.starts_with("builtin-")
            {
                return Err(anyhow!(
                    "禁止删除内置世界书包 `{pid}` 内的条目 `{entry_id}`；请先克隆该词库"
                ));
            }
            state.store.delete_lore_entry(entry_id).await?;
            state.clear_decision_caches();
            Ok((
                format!("已删除世界书条目 `{entry_id}`"),
                json!({
                    "ok": true,
                    "deleted": true,
                    "entry_id": entry_id,
                }),
            ))
        }

        other => Err(anyhow!("未识别的角色卡工坊工具：{other}")),
    }
}
