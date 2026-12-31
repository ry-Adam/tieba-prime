//! 内置分层黑话词库包加载、幂等升级同步与统一三端同源 `KnowledgeResolver`。

use std::collections::{HashMap, HashSet};
use std::sync::{OnceLock, RwLock};

use chrono::Utc;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tieba_prime_domain::{
    ForumAnalysisProfile, KnowledgePackCategory, KnowledgePackSummary, LoreEntry,
    LoreSecondaryLogic, LoreScope, MatchedSlangNote, RemoteKnowledgePackSpec, TextCleaner,
    TextCleanerStage, is_rp_private_lore_pack,
};

use crate::cleaner::apply_cleaners;
use crate::guardrails::{escape_boundary_tags, wrap_untrusted_content};
use crate::lore::LoreMatcher;
use crate::rules::estimate_tokens;

const PACK_CORE_TIEBA_SLANG_JSON: &str =
    include_str!("knowledge/packs/core_tieba_slang.json");
const PACK_CORE_SPAM_GRAY_JSON: &str = include_str!("knowledge/packs/core_spam_gray.json");
const PACK_CIRCLE_ACGN_JSON: &str = include_str!("knowledge/packs/circle_acgn.json");
const PACK_CIRCLE_GAMING_JSON: &str = include_str!("knowledge/packs/circle_gaming.json");
const PACK_CIRCLE_SOCIETY_JSON: &str = include_str!("knowledge/packs/circle_society.json");
const PACK_CIRCLE_ESPORTS_SPORTS_JSON: &str =
    include_str!("knowledge/packs/circle_esports_sports.json");

pub const PATROL_KNOWLEDGE_TOKEN_BUDGET: usize = 1200;
pub const ANALYSIS_KNOWLEDGE_TOKEN_BUDGET: usize = 1000;
pub const ASSISTANT_KNOWLEDGE_TOKEN_BUDGET: usize = 1500;

#[derive(Debug, Clone, Deserialize)]
struct RawPackEntry {
    id: String,
    title: String,
    category: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    always_active: bool,
    #[serde(default)]
    primary_keywords: Vec<String>,
    #[serde(default)]
    secondary_keywords: Vec<String>,
    #[serde(default)]
    secondary_logic: LoreSecondaryLogic,
    #[serde(default)]
    is_regex: bool,
    #[serde(default = "default_priority")]
    priority: i32,
    content: String,
    #[serde(default = "default_true")]
    shared_with_assistant: bool,
    #[serde(default = "default_true")]
    shared_with_analysis: bool,
    #[serde(default)]
    positive_examples: Vec<String>,
    #[serde(default)]
    negative_examples: Vec<String>,
}

fn default_true() -> bool {
    true
}

fn default_priority() -> i32 {
    70
}

#[derive(Debug, Clone, Deserialize)]
struct RawKnowledgePack {
    id: String,
    name: String,
    description: String,
    category: KnowledgePackCategory,
    default_enabled: bool,
    version: u32,
    entries: Vec<RawPackEntry>,
}

/// 编译期内置的知识词库包定义
#[derive(Debug, Clone)]
pub struct BuiltinKnowledgePack {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: KnowledgePackCategory,
    pub default_enabled: bool,
    pub version: u32,
    pub entries: Vec<LoreEntry>,
}

fn parse_builtin_pack(raw_json: &str) -> BuiltinKnowledgePack {
    let raw: RawKnowledgePack =
        serde_json::from_str(raw_json).expect("内置黑话词库包 JSON 必须合法");
    let now = Utc::now();
    let entries = raw
        .entries
        .into_iter()
        .map(|e| LoreEntry {
            id: e.id,
            title: e.title,
            category: e.category,
            enabled: raw.default_enabled && e.enabled,
            always_active: e.always_active,
            primary_keywords: e.primary_keywords,
            secondary_keywords: e.secondary_keywords,
            secondary_logic: e.secondary_logic,
            is_regex: e.is_regex,
            priority: e.priority,
            content: e.content,
            shared_with_assistant: e.shared_with_assistant,
            updated_at: now,
            scope: LoreScope::Global,
            fid: None,
            pack_id: Some(raw.id.clone()),
            builtin_version: raw.version,
            user_modified: false,
            shared_with_analysis: e.shared_with_analysis,
            positive_examples: e.positive_examples,
            negative_examples: e.negative_examples,
            ..Default::default()
        })
        .collect();
    BuiltinKnowledgePack {
        id: raw.id,
        name: raw.name,
        description: raw.description,
        category: raw.category,
        default_enabled: raw.default_enabled,
        version: raw.version,
        entries,
    }
}

/// 返回全部 6 个内置分层黑话词库包（编译期缓存）
pub fn builtin_knowledge_packs() -> &'static [BuiltinKnowledgePack] {
    static PACKS: OnceLock<Vec<BuiltinKnowledgePack>> = OnceLock::new();
    PACKS.get_or_init(|| {
        vec![
            parse_builtin_pack(PACK_CORE_TIEBA_SLANG_JSON),
            parse_builtin_pack(PACK_CORE_SPAM_GRAY_JSON),
            parse_builtin_pack(PACK_CIRCLE_ACGN_JSON),
            parse_builtin_pack(PACK_CIRCLE_GAMING_JSON),
            parse_builtin_pack(PACK_CIRCLE_SOCIETY_JSON),
            parse_builtin_pack(PACK_CIRCLE_ESPORTS_SPORTS_JSON),
        ]
    })
}

/// 按 ID 查找内置知识词库包
pub fn find_builtin_pack(pack_id: &str) -> Option<&'static BuiltinKnowledgePack> {
    builtin_knowledge_packs()
        .iter()
        .find(|p| p.id == pack_id)
}

static REMOTE_PACKS_OVERLAY: OnceLock<RwLock<Vec<BuiltinKnowledgePack>>> = OnceLock::new();

fn remote_packs_lock() -> &'static RwLock<Vec<BuiltinKnowledgePack>> {
    REMOTE_PACKS_OVERLAY.get_or_init(|| RwLock::new(Vec::new()))
}

fn convert_remote_pack(spec: &RemoteKnowledgePackSpec) -> BuiltinKnowledgePack {
    let now = Utc::now();
    let category_label = match spec.category {
        KnowledgePackCategory::Core => "贴吧核心词库",
        KnowledgePackCategory::Circle => "贴吧圈层词库",
    };
    let entries = spec
        .entries
        .iter()
        .map(|e| LoreEntry {
            id: e.id.clone(),
            title: e.title.clone(),
            category: category_label.to_string(),
            enabled: spec.default_enabled,
            always_active: e.constant,
            primary_keywords: e.keywords.clone(),
            secondary_keywords: e.secondary_keywords.clone(),
            secondary_logic: LoreSecondaryLogic::default(),
            is_regex: false,
            priority: e.priority,
            content: e.content.clone(),
            shared_with_assistant: e.expose_to_assistant,
            updated_at: now,
            scope: LoreScope::Global,
            fid: None,
            pack_id: Some(spec.id.clone()),
            builtin_version: spec.version,
            user_modified: false,
            shared_with_analysis: e.shared_with_analysis,
            positive_examples: e.positive_examples.clone(),
            negative_examples: e.negative_examples.clone(),
            ..Default::default()
        })
        .collect();
    BuiltinKnowledgePack {
        id: spec.id.clone(),
        name: spec.name.clone(),
        description: spec.description.clone(),
        category: spec.category,
        default_enabled: spec.default_enabled,
        version: spec.version,
        entries,
    }
}

/// 将已校验的远端词库包叠加到进程内运行时层（按 pack_id 覆盖或新增，不修改内置只读基线）
pub fn apply_remote_knowledge_packs(specs: &[RemoteKnowledgePackSpec]) {
    let converted: Vec<BuiltinKnowledgePack> = specs.iter().map(convert_remote_pack).collect();
    if let Ok(mut guard) = remote_packs_lock().write() {
        *guard = converted;
    }
}

/// 清空远端词库包叠加层，一键回退到纯内置 6 套基线
pub fn clear_remote_knowledge_packs() {
    if let Ok(mut guard) = remote_packs_lock().write() {
        guard.clear();
    }
}

/// 返回当前生效的全部知识词库包（6 套内置基线 + 远端热更新叠加层，按 `id` 覆盖或追加）
pub fn active_knowledge_packs() -> Vec<BuiltinKnowledgePack> {
    let mut merged: Vec<BuiltinKnowledgePack> = builtin_knowledge_packs().to_vec();
    if let Ok(guard) = remote_packs_lock().read() {
        for remote in guard.iter() {
            if let Some(slot) = merged.iter_mut().find(|p| p.id == remote.id) {
                *slot = remote.clone();
            } else {
                merged.push(remote.clone());
            }
        }
    }
    merged
}

/// 按 ID 查找当前生效的知识词库包（优先命中远端热更新层，否则回退内置基线）
pub fn find_active_pack(pack_id: &str) -> Option<BuiltinKnowledgePack> {
    active_knowledge_packs()
        .into_iter()
        .find(|p| p.id == pack_id)
}

/// 基于当前生效词库包（内置 + 远端叠加）执行幂等词条同步计划：
/// - 严格遵守 `user_modified == true` 永不覆盖；
/// - 绝不删除用户自定义词条。
pub fn sync_active_knowledge_packs_to_entries(existing: &[LoreEntry]) -> Vec<LoreEntry> {
    let packs = active_knowledge_packs();
    plan_builtin_knowledge_pack_sync(existing, &packs)
}

/// 幂等同步内置黑话词库包，返回需要 upsert 落库的词条列表：
/// - 缺失内置词条：插入；
/// - 已存在且 `user_modified == false && builtin_version < latest`：静默升级内容与关键词，保留用户全局启用态；
/// - `user_modified == true`：永不覆盖！
pub fn plan_builtin_knowledge_pack_sync(
    existing: &[LoreEntry],
    packs: &[BuiltinKnowledgePack],
) -> Vec<LoreEntry> {
    let by_id: HashMap<&str, &LoreEntry> = existing.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut to_upsert = Vec::new();
    let now = Utc::now();

    for pack in packs {
        for builtin in &pack.entries {
            match by_id.get(builtin.id.as_str()) {
                None => {
                    let mut fresh = builtin.clone();
                    fresh.updated_at = now;
                    to_upsert.push(fresh);
                }
                Some(curr) => {
                    if !curr.user_modified && curr.builtin_version < pack.version {
                        let mut upgraded = builtin.clone();
                        // 保留用户此前在全局层对该词条的开关态
                        upgraded.enabled = curr.enabled;
                        upgraded.updated_at = now;
                        to_upsert.push(upgraded);
                    }
                }
            }
        }
    }

    to_upsert
}

/// 计算指定包在全局或某个贴吧画像下是否生效。
/// 优先级：单吧 `disabled_pack_ids`（显式关闭） > 单吧 `enabled_pack_ids`（显式开启） > 全局词条启用态 / 包默认态。
pub fn is_pack_enabled_for_forum(
    pack: &BuiltinKnowledgePack,
    all_entries: &[LoreEntry],
    profile: Option<&ForumAnalysisProfile>,
) -> bool {
    if let Some(p) = profile {
        if p.disabled_pack_ids.iter().any(|id| id == &pack.id) {
            return false;
        }
        if p.enabled_pack_ids.iter().any(|id| id == &pack.id) {
            return true;
        }
    }
    let pack_entries: Vec<&LoreEntry> = all_entries
        .iter()
        .filter(|e| e.pack_id.as_deref() == Some(pack.id.as_str()))
        .collect();
    if pack_entries.is_empty() {
        pack.default_enabled
    } else {
        pack_entries.iter().any(|e| e.enabled)
    }
}

/// 构建面向前端展示的词库包摘要列表（内置 6 套 + 远端热更新叠加）
pub fn summarize_knowledge_packs(
    all_entries: &[LoreEntry],
    profile: Option<&ForumAnalysisProfile>,
) -> Vec<KnowledgePackSummary> {
    active_knowledge_packs()
        .iter()
        .map(|pack| {
            let pack_entries: Vec<&LoreEntry> = all_entries
                .iter()
                .filter(|e| e.pack_id.as_deref() == Some(pack.id.as_str()))
                .collect();
            let entry_count = if pack_entries.is_empty() {
                pack.entries.len()
            } else {
                pack_entries.len()
            };
            let modified_count = pack_entries.iter().filter(|e| e.user_modified).count();
            KnowledgePackSummary {
                id: pack.id.clone(),
                name: pack.name.clone(),
                description: pack.description.clone(),
                category: pack.category,
                default_enabled: pack.default_enabled,
                enabled: is_pack_enabled_for_forum(pack, all_entries, profile),
                entry_count,
                modified_count,
                version: pack.version,
            }
        })
        .collect()
}

/// 知识消费者类型（三端同源）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnowledgeConsumer {
    Patrol,
    HistoryAnalysis,
    Assistant,
}

impl KnowledgeConsumer {
    pub fn default_token_budget(self) -> usize {
        match self {
            Self::Patrol => PATROL_KNOWLEDGE_TOKEN_BUDGET,
            Self::HistoryAnalysis => ANALYSIS_KNOWLEDGE_TOKEN_BUDGET,
            Self::Assistant => ASSISTANT_KNOWLEDGE_TOKEN_BUDGET,
        }
    }
}

pub struct KnowledgeResolveInput<'a> {
    pub fid: Option<i64>,
    pub texts: &'a [&'a str],
    pub consumer: KnowledgeConsumer,
    pub max_tokens: usize,
    pub cleaners: &'a [TextCleaner],
    pub profile: Option<&'a ForumAnalysisProfile>,
    /// 仅当助手显式指定 `mounted_lore_ids` 且非空时用于附加过滤
    pub mounted_lore_ids: Option<&'a [String]>,
}

#[derive(Debug, Clone)]
pub struct ResolvedKnowledge {
    pub forum_summary: Option<String>,
    pub matched_entries: Vec<LoreEntry>,
    pub matched_slang_notes: Vec<MatchedSlangNote>,
    /// 已通过 `wrap_untrusted_content("lore_reference", ...)` 防注入隔离的渲染块
    pub rendered_block: String,
    /// 不含外层 `<untrusted_data>` 标签的纯转义内容（供已有外层包裹的 PromptVars 使用）
    pub rendered_plain_escaped: String,
    pub estimated_tokens: usize,
    /// 16 位十六进制内容指纹（供查成分与巡检缓存键联动）
    pub fingerprint: String,
}

pub struct KnowledgeResolver;

impl KnowledgeResolver {
    /// 统一五步确定性解析流水线：
    /// 1. 作用域与消费端过滤（本吧词条 + 全局自定义 + 当前吧已启用内置包）
    /// 2. 本吧词条优先覆盖同名全局/内置词条
    /// 3. PreMatch 清洗 + `LoreMatcher` 按待分析文本动态按需触发
    /// 4. 分层排序（本吧 > 全局自定义 > 核心内置包 > 圈层内置包）+ Token 预算封顶
    /// 5. 防注入隔离渲染 + 稳定指纹计算
    pub fn resolve(all_entries: &[LoreEntry], input: &KnowledgeResolveInput<'_>) -> ResolvedKnowledge {
        let active_packs = active_knowledge_packs();
        let enabled_packs: HashSet<&str> = active_packs
            .iter()
            .filter(|pack| is_pack_enabled_for_forum(pack, all_entries, input.profile))
            .map(|pack| pack.id.as_str())
            .collect();

        let mounted_filter = input
            .mounted_lore_ids
            .filter(|ids| !ids.is_empty());

        let mut scoped_candidates: Vec<LoreEntry> = Vec::new();
        for entry in all_entries {
            // 对显式在单吧启用的圈层包，即使全局词条 enabled=false（默认关闭），在该吧也应生效
            let pack_enabled_in_forum = entry
                .pack_id
                .as_deref()
                .is_some_and(|pid| enabled_packs.contains(pid));

            let active_in_scope = match entry.scope {
                LoreScope::Forum => {
                    entry.enabled && input.fid.is_some() && entry.fid == input.fid
                }
                LoreScope::Global => match entry.pack_id.as_deref() {
                    Some(_) => {
                        if let Some(p) = input.profile {
                            if p.enabled_pack_ids
                                .iter()
                                .any(|id| Some(id.as_str()) == entry.pack_id.as_deref())
                            {
                                // 单吧显式开启该包：只要词条未被用户显式修改关闭就允许生效
                                pack_enabled_in_forum && (!entry.user_modified || entry.enabled)
                            } else {
                                entry.enabled && pack_enabled_in_forum
                            }
                        } else {
                            entry.enabled && pack_enabled_in_forum
                        }
                    }
                    None => entry.enabled,
                },
            };
            if !active_in_scope {
                continue;
            }

            // 角色私有世界书只服务挂载它的角色对话（除非被全局助手逐条显式挂载）
            if entry.pack_id.as_deref().is_some_and(is_rp_private_lore_pack)
                && !(input.consumer == KnowledgeConsumer::Assistant
                    && mounted_filter.is_some_and(|ids| ids.contains(&entry.id)))
            {
                continue;
            }

            // 消费端过滤
            match input.consumer {
                // 巡检与历史分析同源：只使用显式开放给分析的词条，
                // 导入的角色卡 / 酒馆世界书（`shared_with_analysis = false`）绝不参与审核
                KnowledgeConsumer::Patrol | KnowledgeConsumer::HistoryAnalysis => {
                    if !entry.shared_with_analysis {
                        continue;
                    }
                }
                KnowledgeConsumer::Assistant => {
                    if let Some(ids) = mounted_filter {
                        if !ids.iter().any(|id| id == &entry.id) {
                            continue;
                        }
                    } else if !entry.shared_with_assistant {
                        continue;
                    }
                }
            }

            let mut candidate = entry.clone();
            // 确保进入 LoreMatcher 时 enabled=true（针对单吧显式开启的默认关闭圈层包）
            candidate.enabled = true;
            scoped_candidates.push(candidate);
        }

        // 2. 本吧词条覆盖同名全局/内置词条
        let forum_titles: HashSet<String> = scoped_candidates
            .iter()
            .filter(|e| e.scope == LoreScope::Forum)
            .map(|e| normalize_title_key(&e.title))
            .filter(|k| !k.is_empty())
            .collect();

        let deduped_candidates: Vec<LoreEntry> = scoped_candidates
            .into_iter()
            .filter(|e| {
                if e.scope == LoreScope::Global {
                    let key = normalize_title_key(&e.title);
                    key.is_empty() || !forum_titles.contains(&key)
                } else {
                    true
                }
            })
            .collect();

        // 3. 合并文本并应用 PreMatch 清洗，复用 LoreMatcher 动态按需触发
        let combined_raw = input
            .texts
            .iter()
            .copied()
            .filter(|t| !t.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let combined_text = if input.cleaners.is_empty() || combined_raw.is_empty() {
            combined_raw
        } else {
            apply_cleaners(&combined_raw, input.cleaners, TextCleanerStage::PreMatch)
        };

        let mut matched = LoreMatcher::match_entries(&combined_text, &deduped_candidates);

        // 4. 分层排序（本吧 > 全局自定义 > 核心包 > 圈层包）+ priority 降序 + id 升序
        matched.sort_by(|a, b| {
            tier_rank(a)
                .cmp(&tier_rank(b))
                .then_with(|| b.priority.cmp(&a.priority))
                .then_with(|| a.id.cmp(&b.id))
        });

        let forum_summary = input
            .profile
            .map(|p| p.forum_summary.trim())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let budget = if input.max_tokens == 0 {
            input.consumer.default_token_budget()
        } else {
            input.max_tokens
        };

        let mut used_tokens = 0usize;
        let mut rendered_sections: Vec<String> = Vec::new();
        if let Some(summary) = &forum_summary {
            let section = format!("【本吧理解】\n{}", escape_boundary_tags(summary));
            let cost = estimate_tokens(&section) as usize;
            if cost <= budget {
                used_tokens += cost;
                rendered_sections.push(section);
            }
        }

        let mut budgeted_entries = Vec::new();
        let mut slang_notes = Vec::new();
        for entry in matched {
            let section = format_lore_section(&entry);
            let cost = estimate_tokens(&section) as usize;
            if used_tokens + cost > budget && !budgeted_entries.is_empty() {
                break;
            }
            if used_tokens + cost > budget && !rendered_sections.is_empty() {
                break;
            }
            used_tokens += cost;
            rendered_sections.push(section);
            slang_notes.push(MatchedSlangNote {
                title: entry.title.clone(),
                content: entry.content.clone(),
                pack_id: entry.pack_id.clone(),
                scope: entry.scope,
            });
            budgeted_entries.push(entry);
        }

        let rendered_plain_escaped = rendered_sections.join("\n\n");
        let rendered_block = if rendered_plain_escaped.is_empty() {
            String::new()
        } else {
            wrap_untrusted_content("lore_reference", &rendered_plain_escaped)
        };

        let fingerprint = compute_knowledge_fingerprint(
            forum_summary.as_deref(),
            &deduped_candidates,
        );

        ResolvedKnowledge {
            forum_summary,
            matched_entries: budgeted_entries,
            matched_slang_notes: slang_notes,
            rendered_block,
            rendered_plain_escaped,
            estimated_tokens: used_tokens,
            fingerprint,
        }
    }
}

fn normalize_title_key(title: &str) -> String {
    title.trim().to_lowercase()
}

fn tier_rank(entry: &LoreEntry) -> u8 {
    if entry.scope == LoreScope::Forum {
        return 0;
    }
    match entry.pack_id.as_deref() {
        None => 1,
        Some(pack_id) => match find_active_pack(pack_id).map(|p| p.category) {
            Some(KnowledgePackCategory::Core) => 2,
            Some(KnowledgePackCategory::Circle) => 3,
            None => 2,
        },
    }
}

fn format_lore_section(entry: &LoreEntry) -> String {
    let owned_pack_name = entry
        .pack_id
        .as_deref()
        .and_then(find_active_pack)
        .map(|p| p.name);
    let scope_tag = if entry.scope == LoreScope::Forum {
        "本吧词条"
    } else if let Some(name) = owned_pack_name.as_deref() {
        name
    } else {
        entry.category.as_str()
    };
    let mut lines = vec![format!(
        "【{} · {}】\n{}",
        escape_boundary_tags(&entry.title),
        escape_boundary_tags(scope_tag),
        escape_boundary_tags(&entry.content)
    )];
    if !entry.positive_examples.is_empty() {
        let ex = entry
            .positive_examples
            .iter()
            .take(2)
            .map(|s| escape_boundary_tags(s))
            .collect::<Vec<_>>()
            .join(" / ");
        lines.push(format!("典型违规或命中示例：{ex}"));
    }
    if !entry.negative_examples.is_empty() {
        let ex = entry
            .negative_examples
            .iter()
            .take(2)
            .map(|s| escape_boundary_tags(s))
            .collect::<Vec<_>>()
            .join(" / ");
        lines.push(format!("正常语境豁免示例：{ex}"));
    }
    lines.join("\n")
}

/// 基于当前作用域下所有有效候选词条与本吧简介计算稳定 16 位十六进制指纹，
/// 确保用户修改词条、切换词库包或更新本吧简介后缓存立刻失效。
pub fn compute_knowledge_fingerprint(
    forum_summary: Option<&str>,
    scoped_entries: &[LoreEntry],
) -> String {
    let mut sorted: Vec<&LoreEntry> = scoped_entries.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let mut hasher = Sha256::new();
    hasher.update(forum_summary.unwrap_or("").trim().as_bytes());
    hasher.update(b"\n");
    for e in sorted {
        hasher.update(e.id.as_bytes());
        hasher.update(b"|");
        hasher.update(e.pack_id.as_deref().unwrap_or("").as_bytes());
        hasher.update(b"|");
        hasher.update(e.category.as_bytes());
        hasher.update(b"|");
        hasher.update(e.title.as_bytes());
        hasher.update(b"|");
        hasher.update(e.content.as_bytes());
        hasher.update(b"|");
        hasher.update(e.priority.to_le_bytes());
        hasher.update(b"|");
        let logic_tag: u8 = match e.secondary_logic {
            LoreSecondaryLogic::AndAny => 0,
            LoreSecondaryLogic::AndAll => 1,
            LoreSecondaryLogic::NotAny => 2,
            LoreSecondaryLogic::NotAll => 3,
        };
        hasher.update([
            u8::from(e.always_active),
            u8::from(e.is_regex),
            logic_tag,
        ]);
        for k in &e.primary_keywords {
            hasher.update(k.as_bytes());
            hasher.update(b"\x1f");
        }
        hasher.update(b"\x1e");
        for k in &e.secondary_keywords {
            hasher.update(k.as_bytes());
            hasher.update(b"\x1f");
        }
        hasher.update(b"\x1e");
        for ex in &e.positive_examples {
            hasher.update(ex.as_bytes());
            hasher.update(b"\x1f");
        }
        hasher.update(b"\x1e");
        for ex in &e.negative_examples {
            hasher.update(ex.as_bytes());
            hasher.update(b"\x1f");
        }
        hasher.update(b"\n");
    }
    let digest = hasher.finalize();
    hex::encode(&digest[..8])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_packs_have_six_valid_packs_with_entries() {
        let packs = builtin_knowledge_packs();
        assert_eq!(packs.len(), 6);
        let core_count = packs
            .iter()
            .filter(|p| p.category == KnowledgePackCategory::Core)
            .count();
        let circle_count = packs
            .iter()
            .filter(|p| p.category == KnowledgePackCategory::Circle)
            .count();
        assert_eq!(core_count, 2);
        assert_eq!(circle_count, 4);
        for p in packs {
            assert!(!p.entries.is_empty(), "pack {} should have entries", p.id);
            for e in &p.entries {
                assert_eq!(e.pack_id.as_deref(), Some(p.id.as_str()));
                assert!(!e.primary_keywords.is_empty());
                assert!(!e.content.trim().is_empty());
                assert!(!e.positive_examples.is_empty());
                assert!(!e.negative_examples.is_empty());
            }
        }
    }

    #[test]
    fn sync_upgrades_unmodified_and_never_overwrites_user_modified() {
        let packs = builtin_knowledge_packs();
        let first_pack = &packs[0];
        let mut upgraded_pack = first_pack.clone();
        upgraded_pack.version = first_pack.version + 1;
        for e in &mut upgraded_pack.entries {
            e.builtin_version = upgraded_pack.version;
            e.content = format!("新版解释：{}", e.content);
        }

        let mut existing = first_pack.entries.clone();
        // 第一条用户改过
        existing[0].user_modified = true;
        existing[0].content = "吧务自定义解释".to_string();
        // 删除最后一条模拟新版本新增词条
        let missing_id = existing.pop().unwrap().id;

        let plan = plan_builtin_knowledge_pack_sync(&existing, &[upgraded_pack]);
        assert!(
            !plan.iter().any(|e| e.id == existing[0].id),
            "user_modified 词条绝不能被升级覆盖"
        );
        assert!(
            plan.iter().any(|e| e.id == existing[1].id && e.content.starts_with("新版解释：")),
            "未修改旧版本词条应静默升级"
        );
        assert!(
            plan.iter().any(|e| e.id == missing_id),
            "缺失内置词条应自动补齐"
        );
    }

    #[test]
    fn resolver_forum_overrides_global_and_triggers_on_demand() {
        let mut entries: Vec<LoreEntry> = builtin_knowledge_packs()
            .iter()
            .flat_map(|p| p.entries.clone())
            .collect();

        entries.push(LoreEntry {
            id: "forum-override-fanchuan".to_string(),
            title: "反串与串子".to_string(),
            category: "本吧规矩".to_string(),
            enabled: true,
            always_active: false,
            primary_keywords: vec!["串子".into(), "反串".into()],
            secondary_keywords: vec![],
            secondary_logic: LoreSecondaryLogic::AndAny,
            is_regex: false,
            priority: 99,
            content: "本吧专属规则：反串一律直接十天封禁。".to_string(),
            shared_with_assistant: true,
            shared_with_analysis: true,
            scope: LoreScope::Forum,
            fid: Some(1001),
            ..Default::default()
        });

        let mut profile = ForumAnalysisProfile::empty(1001, "测试吧");
        profile.forum_summary = "本吧欢迎理性讨论，严禁反串与广告。".to_string();

        // 1. 文本命中「串子」：本吧词条应覆盖全局同名词条，未命中的词条不应加载
        let res = KnowledgeResolver::resolve(
            &entries,
            &KnowledgeResolveInput {
                fid: Some(1001),
                texts: &["楼上明显是串子在带节奏"],
                consumer: KnowledgeConsumer::Patrol,
                max_tokens: PATROL_KNOWLEDGE_TOKEN_BUDGET,
                cleaners: &[],
                profile: Some(&profile),
                mounted_lore_ids: None,
            },
        );
        assert_eq!(res.matched_entries.len(), 1);
        assert_eq!(res.matched_entries[0].id, "forum-override-fanchuan");
        assert!(res.rendered_block.contains("<untrusted_data source=\"lore_reference\""));
        assert!(res.rendered_block.contains("本吧专属规则"));
        assert!(res.rendered_block.contains("本吧理解"));

        // 2. 无关文本不应触发任何非常驻词条
        let empty = KnowledgeResolver::resolve(
            &entries,
            &KnowledgeResolveInput {
                fid: Some(1001),
                texts: &["今天天气真不错，大家吃午饭了吗"],
                consumer: KnowledgeConsumer::Assistant,
                max_tokens: ASSISTANT_KNOWLEDGE_TOKEN_BUDGET,
                cleaners: &[],
                profile: Some(&profile),
                mounted_lore_ids: None,
            },
        );
        assert!(empty.matched_entries.is_empty());
        assert!(empty.rendered_block.contains("本吧理解"));
    }

    #[test]
    fn resolver_enforces_token_budget() {
        let mut entries = Vec::new();
        for i in 0..10 {
            entries.push(LoreEntry {
                id: format!("e-{i}"),
                title: format!("词条{i}"),
                category: "测试".to_string(),
                enabled: true,
                always_active: true,
                priority: 100 - i,
                content: "这是一段较长的黑话解释文本，用于验证解析器严格遵守令牌预算上限不会无限膨胀。".repeat(6),
                shared_with_assistant: true,
                shared_with_analysis: true,
                ..Default::default()
            });
        }
        let res = KnowledgeResolver::resolve(
            &entries,
            &KnowledgeResolveInput {
                fid: None,
                texts: &["任意内容"],
                consumer: KnowledgeConsumer::HistoryAnalysis,
                max_tokens: 300,
                cleaners: &[],
                profile: None,
                mounted_lore_ids: None,
            },
        );
        assert!(!res.matched_entries.is_empty());
        assert!(res.matched_entries.len() < 10);
        assert!(res.estimated_tokens <= 300 || res.matched_entries.len() == 1);
    }

    #[test]
    fn resolver_respects_forum_pack_toggles() {
        let entries: Vec<LoreEntry> = builtin_knowledge_packs()
            .iter()
            .flat_map(|p| p.entries.clone())
            .collect();

        // 默认关闭 circle_acgn，不命中「吃谷」
        let off = KnowledgeResolver::resolve(
            &entries,
            &KnowledgeResolveInput {
                fid: Some(2002),
                texts: &["今天刚吃谷买了套吧唧"],
                consumer: KnowledgeConsumer::HistoryAnalysis,
                max_tokens: ANALYSIS_KNOWLEDGE_TOKEN_BUDGET,
                cleaners: &[],
                profile: None,
                mounted_lore_ids: None,
            },
        );
        assert!(off.matched_entries.is_empty());

        // 单吧显式开启 circle_acgn 后命中
        let mut profile = ForumAnalysisProfile::empty(2002, "二次元吧");
        profile.enabled_pack_ids.push("circle_acgn".to_string());
        let on = KnowledgeResolver::resolve(
            &entries,
            &KnowledgeResolveInput {
                fid: Some(2002),
                texts: &["今天刚吃谷买了套吧唧"],
                consumer: KnowledgeConsumer::HistoryAnalysis,
                max_tokens: ANALYSIS_KNOWLEDGE_TOKEN_BUDGET,
                cleaners: &[],
                profile: Some(&profile),
                mounted_lore_ids: None,
            },
        );
        assert_eq!(on.matched_entries.len(), 1);
        assert_eq!(on.matched_entries[0].pack_id.as_deref(), Some("circle_acgn"));
    }

    #[test]
    fn knowledge_fingerprint_changes_on_all_relevant_entry_fields() {
        let base = LoreEntry {
            id: "e1".into(),
            pack_id: Some("pack_a".into()),
            category: "slang".into(),
            title: "测试词条".into(),
            content: "说明".into(),
            primary_keywords: vec!["词".into()],
            secondary_keywords: vec!["副词".into()],
            secondary_logic: LoreSecondaryLogic::AndAny,
            positive_examples: vec!["正例1".into()],
            negative_examples: vec!["反例1".into()],
            ..Default::default()
        };
        let fp_base = compute_knowledge_fingerprint(Some("简介"), std::slice::from_ref(&base));

        let mut mod_logic = base.clone();
        mod_logic.secondary_logic = LoreSecondaryLogic::NotAny;
        assert_ne!(
            fp_base,
            compute_knowledge_fingerprint(Some("简介"), &[mod_logic])
        );

        let mut mod_pos = base.clone();
        mod_pos.positive_examples.push("正例2".into());
        assert_ne!(
            fp_base,
            compute_knowledge_fingerprint(Some("简介"), &[mod_pos])
        );

        let mut mod_neg = base.clone();
        mod_neg.negative_examples.push("反例2".into());
        assert_ne!(
            fp_base,
            compute_knowledge_fingerprint(Some("简介"), &[mod_neg])
        );

        let mut mod_pack = base.clone();
        mod_pack.pack_id = Some("pack_b".into());
        assert_ne!(
            fp_base,
            compute_knowledge_fingerprint(Some("简介"), &[mod_pack])
        );

        let mut mod_cat = base.clone();
        mod_cat.category = "spam".into();
        assert_ne!(
            fp_base,
            compute_knowledge_fingerprint(Some("简介"), &[mod_cat])
        );
    }
}
