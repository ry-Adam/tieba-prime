//! SillyTavern 100% 兼容导入/导出器（输出统一 `LoreEntry`、`TextCleaner`、`PromptStep`、`RpPreset`、`RpCharacterCard`）

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use chrono::Utc;
use flate2::Compression;
use flate2::read::{DeflateDecoder, ZlibDecoder};
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tieba_prime_domain::{
    AssistantReplyLength, LoreEntry, LorePosition, LoreRole, LoreScope, LoreSecondaryLogic, PromptStep,
    RP_PRIVATE_LORE_PACK_PREFIX, RpCharacterCard, RpLorePackMeta, RpPreset, RpSamplingParams,
    TIEBA_PRIME_CARD_FORMAT, TextCleaner, TextCleanerStage, TiebaPrimeCardBundle,
    is_rp_private_lore_pack,
};
use uuid::Uuid;

use super::builtin_kurisu::builtin_card_cover_png;
use super::rp_assemble::parse_st_regex_pattern_with_global;
use crate::EngineError;
use crate::safe_regex::{MAX_RP_REGEX_PATTERN_BYTES, compile_user_regex_with_byte_limit};

/// PNG 角色卡最大文件大小（8 MiB）
pub const MAX_ST_PNG_BYTES: usize = 8 * 1024 * 1024;
/// SillyTavern JSON 最大字节数（8 MiB，社区大型预设常见 3–5 MiB）
pub const MAX_ST_JSON_BYTES: usize = 8 * 1024 * 1024;
/// Tieba Prime 整卡元数据块关键字
pub const TPCARD_PNG_KEYWORD: &str = "tpcard";
/// 单张整卡最多携带的世界书条目数
const MAX_TPCARD_LORE_ENTRIES: usize = 5000;
/// sticky / cooldown / delay 轮数上限
const MAX_LORE_TIMER_TURNS: u64 = 100_000;

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// 角色卡导入结果包（自动拆分内嵌世界书与正则脚本到统一模型）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedCharacterBundle {
    pub card: RpCharacterCard,
    pub lore_pack: Option<RpLorePackMeta>,
    pub lore_entries: Vec<LoreEntry>,
    pub cleaners: Vec<TextCleaner>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// 整卡内嵌的对话预设（仅 `tpcard`）
    #[serde(default)]
    pub preset: Option<RpPreset>,
    /// `lore_pack` 之外的其余内嵌世界书（仅 `tpcard`）
    #[serde(default)]
    pub extra_lore_packs: Vec<RpLorePackMeta>,
}

/// 世界书导入结果包
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedWorldbookBundle {
    pub meta: RpLorePackMeta,
    pub entries: Vec<LoreEntry>,
}

/// 预设导入结果包
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedPresetBundle {
    pub preset: RpPreset,
    pub cleaners: Vec<TextCleaner>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn inflate_zlib_bounded(compressed: &[u8], max_bytes: usize) -> Result<Vec<u8>, EngineError> {
    let decoder = ZlibDecoder::new(compressed);
    let mut out = Vec::new();
    decoder
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| EngineError::InvalidInput(format!("PNG 元数据 zlib 解压失败：{e}")))?;
    if out.len() > max_bytes {
        return Err(EngineError::InvalidInput(format!(
            "PNG 元数据解压后超过上限 {} 字节",
            max_bytes
        )));
    }
    Ok(out)
}

type PngTextChunk = (Vec<u8>, Vec<u8>);

fn parse_png_text_chunk(
    chunk_type: &[u8],
    data: &[u8],
) -> Result<Option<PngTextChunk>, EngineError> {
    if chunk_type == b"tEXt" {
        let Some(nul_idx) = data.iter().position(|&b| b == 0) else {
            return Ok(None);
        };
        return Ok(Some((data[..nul_idx].to_vec(), data[nul_idx + 1..].to_vec())));
    }
    if chunk_type == b"zTXt" {
        let Some(nul_idx) = data.iter().position(|&b| b == 0) else {
            return Ok(None);
        };
        let rest = &data[nul_idx + 1..];
        if rest.is_empty() || rest[0] != 0 {
            return Ok(None);
        }
        let inflated = inflate_zlib_bounded(&rest[1..], MAX_ST_JSON_BYTES * 2)?;
        return Ok(Some((data[..nul_idx].to_vec(), inflated)));
    }
    if chunk_type == b"iTXt" {
        let Some(nul_idx) = data.iter().position(|&b| b == 0) else {
            return Ok(None);
        };
        let key = &data[..nul_idx];
        let rest = &data[nul_idx + 1..];
        if rest.len() < 2 {
            return Ok(None);
        }
        let compression_flag = rest[0];
        let compression_method = rest[1];
        let mut cur = &rest[2..];
        let Some(lang_end) = cur.iter().position(|&b| b == 0) else {
            return Ok(None);
        };
        cur = &cur[lang_end + 1..];
        let Some(tr_end) = cur.iter().position(|&b| b == 0) else {
            return Ok(None);
        };
        cur = &cur[tr_end + 1..];
        let text_bytes = if compression_flag == 1 {
            if compression_method != 0 {
                return Ok(None);
            }
            inflate_zlib_bounded(cur, MAX_ST_JSON_BYTES * 2)?
        } else {
            cur.to_vec()
        };
        return Ok(Some((key.to_vec(), text_bytes)));
    }
    Ok(None)
}

fn check_png_header(png_bytes: &[u8]) -> Result<(), EngineError> {
    if png_bytes.len() > MAX_ST_PNG_BYTES {
        return Err(EngineError::InvalidInput(format!(
            "PNG 文件过大（{} 字节），上限 {} 字节",
            png_bytes.len(),
            MAX_ST_PNG_BYTES
        )));
    }
    if png_bytes.len() < 8 || &png_bytes[..8] != PNG_SIGNATURE {
        return Err(EngineError::InvalidInput("不是有效的 PNG 文件".to_string()));
    }
    Ok(())
}

struct PngChunk<'a> {
    kind: &'a [u8],
    data: &'a [u8],
    /// 含长度、类型与 CRC 的完整块
    raw: &'a [u8],
}

/// 按序切分 PNG 块，止于 `IEND`（含）
fn png_chunks(png_bytes: &[u8]) -> Result<Vec<PngChunk<'_>>, EngineError> {
    const MAX_PNG_CHUNKS: usize = 4096;
    check_png_header(png_bytes)?;
    let mut offset = 8usize;
    let mut chunks = Vec::new();
    while offset < png_bytes.len() {
        if chunks.len() >= MAX_PNG_CHUNKS {
            return Err(EngineError::InvalidInput(format!(
                "PNG 块数量超过上限（{MAX_PNG_CHUNKS}）"
            )));
        }
        let len_end = offset
            .checked_add(4)
            .ok_or_else(|| EngineError::InvalidInput("PNG 块长度溢出".to_string()))?;
        if len_end > png_bytes.len() {
            return Err(EngineError::InvalidInput("PNG 块头被截断".to_string()));
        }
        let len_bytes: [u8; 4] = png_bytes[offset..len_end]
            .try_into()
            .map_err(|_| EngineError::InvalidInput("PNG 块头长度无效".to_string()))?;
        let chunk_len = u32::from_be_bytes(len_bytes) as usize;
        let type_end = len_end
            .checked_add(4)
            .ok_or_else(|| EngineError::InvalidInput("PNG 块类型偏移溢出".to_string()))?;
        let data_end = type_end
            .checked_add(chunk_len)
            .ok_or_else(|| EngineError::InvalidInput("PNG 块数据偏移溢出".to_string()))?;
        let crc_end = data_end
            .checked_add(4)
            .ok_or_else(|| EngineError::InvalidInput("PNG 块校验偏移溢出".to_string()))?;
        if crc_end > png_bytes.len() {
            return Err(EngineError::InvalidInput("PNG 块数据被截断".to_string()));
        }
        let kind = &png_bytes[len_end..type_end];
        chunks.push(PngChunk {
            kind,
            data: &png_bytes[type_end..data_end],
            raw: &png_bytes[offset..crc_end],
        });
        offset = crc_end;
        if kind == b"IEND" {
            break;
        }
    }
    Ok(chunks)
}

fn is_text_chunk(kind: &[u8]) -> bool {
    matches!(kind, b"tEXt" | b"zTXt" | b"iTXt")
}

/// 读取指定关键字的文本块（先比对关键字再解压，避免无关压缩块消耗内存）。
/// 同名块：`ccv3` 取最后一个，其余取第一个。
fn read_png_card_payload(png_bytes: &[u8], keyword: &str) -> Result<Option<Vec<u8>>, EngineError> {
    let mut found = None;
    for chunk in png_chunks(png_bytes)? {
        if !is_text_chunk(chunk.kind) {
            continue;
        }
        let key_matches = chunk
            .data
            .split(|&b| b == 0)
            .next()
            .is_some_and(|key| key.eq_ignore_ascii_case(keyword.as_bytes()));
        if !key_matches {
            continue;
        }
        if let Some((_, val)) = parse_png_text_chunk(chunk.kind, chunk.data)? {
            found = Some(val);
            if keyword != "ccv3" {
                break;
            }
        }
    }
    Ok(found)
}

fn decode_card_payload(raw_b64: &[u8]) -> Result<String, EngineError> {
    let b64_str = std::str::from_utf8(raw_b64)
        .map_err(|e| EngineError::InvalidInput(format!("PNG 元数据不是有效 UTF-8：{e}")))?
        .trim()
        .replace(['\r', '\n'], "");

    let decoded = STANDARD
        .decode(&b64_str)
        .or_else(|_| STANDARD_NO_PAD.decode(&b64_str))
        .map_err(|e| EngineError::InvalidInput(format!("PNG 角色卡 Base64 解码失败：{e}")))?;
    if decoded.len() > MAX_ST_JSON_BYTES {
        return Err(EngineError::InvalidInput(format!(
            "解码后的角色卡 JSON 过大（{} 字节），上限 {} 字节",
            decoded.len(),
            MAX_ST_JSON_BYTES
        )));
    }
    String::from_utf8(decoded)
        .map_err(|e| EngineError::InvalidInput(format!("角色卡 JSON 不是有效 UTF-8：{e}")))
}

/// 从 PNG `tEXt` / `zTXt` / `iTXt` 块中读取角色卡 JSON（优先 `ccv3`，回退 `chara`）。
pub fn read_sillytavern_png_chara_json(png_bytes: &[u8]) -> Result<String, EngineError> {
    let payload = match read_png_card_payload(png_bytes, "ccv3")? {
        Some(v) => Some(v),
        None => read_png_card_payload(png_bytes, "chara")?,
    };
    let payload = payload.ok_or_else(|| {
        EngineError::InvalidInput("PNG 中未找到 SillyTavern chara / ccv3 元数据块".to_string())
    })?;
    decode_card_payload(&payload)
}

fn write_png_chunk(buf: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let crc_start = buf.len();
    buf.extend_from_slice(kind);
    buf.extend_from_slice(payload);
    let crc = crc32_ieee(&buf[crc_start..]);
    buf.extend_from_slice(&crc.to_be_bytes());
}

/// 重写 PNG：删除 `drop` 命中的块，并在 `IEND` 前插入 Base64 `tEXt` 块。
fn rewrite_png(
    png_bytes: &[u8],
    drop: impl Fn(&PngChunk<'_>) -> bool,
    insert: &[(&str, &str)],
) -> Result<Vec<u8>, EngineError> {
    let chunks = png_chunks(png_bytes)?;
    if !chunks.iter().any(|c| c.kind == b"IEND") {
        return Err(EngineError::InvalidInput("PNG 缺少 IEND 结束块".to_string()));
    }
    let mut out = Vec::with_capacity(png_bytes.len());
    out.extend_from_slice(PNG_SIGNATURE);
    for chunk in chunks {
        if drop(&chunk) {
            continue;
        }
        if chunk.kind == b"IEND" {
            for (keyword, json) in insert {
                let mut data = Vec::from(keyword.as_bytes());
                data.push(0);
                data.extend_from_slice(STANDARD.encode(json.as_bytes()).as_bytes());
                write_png_chunk(&mut out, b"tEXt", &data);
            }
        }
        out.extend_from_slice(chunk.raw);
    }
    Ok(out)
}

/// 去除 PNG 内全部文本与 EXIF 元数据，仅保留图像本体（用于头像与导出底图）。
pub fn strip_png_metadata(png_bytes: &[u8]) -> Result<Vec<u8>, EngineError> {
    rewrite_png(png_bytes, |c| is_text_chunk(c.kind) || c.kind == b"eXIf", &[])
}

/// 将角色卡 JSON 以 Base64 `tEXt` 块写入 PNG（用于导出与往返测试；默认写入 `chara` 或 `ccv3`）。
pub fn embed_sillytavern_chara_png(
    png_bytes: &[u8],
    card_json: &str,
    keyword: &str,
) -> Result<Vec<u8>, EngineError> {
    check_png_header(png_bytes)?;
    if card_json.len() > MAX_ST_JSON_BYTES {
        return Err(EngineError::InvalidInput("角色卡 JSON 过大".to_string()));
    }
    if !matches!(keyword, "chara" | "ccv3") {
        return Err(EngineError::InvalidInput(
            "仅支持写入 chara 或 ccv3 元数据块".to_string(),
        ));
    }
    // 移除同关键字旧块
    rewrite_png(
        png_bytes,
        |c| {
            c.kind == b"tEXt"
                && c.data
                    .split(|&b| b == 0)
                    .next()
                    .is_some_and(|key| key.eq_ignore_ascii_case(keyword.as_bytes()))
        },
        &[(keyword, card_json)],
    )
}

fn check_json_size(raw: &str) -> Result<(), EngineError> {
    if raw.len() > MAX_ST_JSON_BYTES {
        return Err(EngineError::InvalidInput(format!(
            "JSON 文件过大（{} 字节），上限 {} 字节",
            raw.len(),
            MAX_ST_JSON_BYTES
        )));
    }
    Ok(())
}

fn val_str(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(Value::as_str) {
            return s.to_string();
        }
    }
    String::new()
}

fn val_str_vec(v: &Value, keys: &[&str]) -> Vec<String> {
    for k in keys {
        if let Some(arr) = v.get(*k).and_then(Value::as_array) {
            return arr
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(s) = v.get(*k).and_then(Value::as_str) {
            return s
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(ToString::to_string)
                .collect();
        }
    }
    Vec::new()
}

/// 读取 CCv3 世界书条目的字段：优先 `entry.extensions.<key>`，再回退顶层 CCv2 字段
fn entry_ext_or_top<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    if let Some(ext) = v.get("extensions").and_then(Value::as_object) {
        for k in keys {
            if let Some(val) = ext.get(*k).filter(|x| !x.is_null()) {
                return Some(val);
            }
        }
    }
    for k in keys {
        if let Some(val) = v.get(*k).filter(|x| !x.is_null()) {
            return Some(val);
        }
    }
    None
}

fn map_st_logic(v: &Value) -> LoreSecondaryLogic {
    if let Some(val) = entry_ext_or_top(v, &["selectiveLogic", "secondary_logic"]) {
        if let Some(n) = val.as_i64() {
            return match n {
                1 => LoreSecondaryLogic::NotAll,
                2 => LoreSecondaryLogic::NotAny,
                3 => LoreSecondaryLogic::AndAll,
                _ => LoreSecondaryLogic::AndAny,
            };
        }
        if let Some(s) = val.as_str() {
            return match s {
                "and_all" => LoreSecondaryLogic::AndAll,
                "not_any" => LoreSecondaryLogic::NotAny,
                "not_all" => LoreSecondaryLogic::NotAll,
                _ => LoreSecondaryLogic::AndAny,
            };
        }
    }
    LoreSecondaryLogic::AndAny
}

fn map_st_position(v: &Value) -> LorePosition {
    if let Some(pos) = entry_ext_or_top(v, &["position"]) {
        if let Some(n) = pos.as_i64() {
            return match n {
                1 | 3 => LorePosition::AfterChar,
                4 => LorePosition::AtDepth,
                _ => LorePosition::BeforeChar,
            };
        }
        if let Some(s) = pos.as_str() {
            return match s {
                "after_char" | "after" => LorePosition::AfterChar,
                "at_depth" | "in_chat" => LorePosition::AtDepth,
                _ => LorePosition::BeforeChar,
            };
        }
    }
    LorePosition::BeforeChar
}

fn map_st_role(v: &Value) -> LoreRole {
    if let Some(role) = entry_ext_or_top(v, &["role"]) {
        if let Some(n) = role.as_i64() {
            return match n {
                1 => LoreRole::User,
                2 => LoreRole::Assistant,
                _ => LoreRole::System,
            };
        }
        if let Some(s) = role.as_str() {
            return match s {
                "user" => LoreRole::User,
                "assistant" => LoreRole::Assistant,
                _ => LoreRole::System,
            };
        }
    }
    LoreRole::System
}

fn parse_lore_entry(v: &Value, pack_id: &str, idx: usize) -> Option<LoreEntry> {
    if !v.is_object() {
        return None;
    }
    let content = val_str(v, &["content"]);
    let primary_keywords = val_str_vec(v, &["key", "keys", "primary_keywords"]);
    let secondary_keywords = val_str_vec(v, &["keysecondary", "secondary_keys", "secondary_keywords"]);
    let always_active = v
        .get("constant")
        .or_else(|| v.get("always_active"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let enabled = if let Some(dis) = v.get("disable").and_then(Value::as_bool) {
        !dis
    } else {
        v.get("enabled").and_then(Value::as_bool).unwrap_or(true)
    };
    let priority = v
        .get("order")
        .or_else(|| v.get("insertion_order"))
        .or_else(|| v.get("priority"))
        .and_then(Value::as_i64)
        .unwrap_or(100) as i32;
    let title = {
        let t = val_str(v, &["comment", "name", "title"]);
        if t.is_empty() {
            primary_keywords
                .first()
                .cloned()
                .unwrap_or_else(|| format!("条目 {}", idx + 1))
        } else {
            t
        }
    };
    let use_prob = entry_ext_or_top(v, &["useProbability", "use_probability"])
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let probability = if !use_prob {
        100
    } else {
        entry_ext_or_top(v, &["probability"])
            .and_then(Value::as_u64)
            .map(|p| p.min(100) as u8)
            .unwrap_or(100)
    };
    let depth = entry_ext_or_top(v, &["depth"])
        .and_then(Value::as_u64)
        .unwrap_or(4) as u32;
    let is_regex = entry_ext_or_top(v, &["use_regex", "is_regex"])
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let case_sensitive = entry_ext_or_top(v, &["caseSensitive", "case_sensitive"])
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let match_whole_words = entry_ext_or_top(v, &["matchWholeWords", "match_whole_words"])
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let exclude_recursion = entry_ext_or_top(v, &["excludeRecursion", "exclude_recursion"])
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let prevent_recursion = entry_ext_or_top(v, &["preventRecursion", "prevent_recursion"])
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let turns = |keys: &[&str]| {
        entry_ext_or_top(v, keys)
            .and_then(Value::as_u64)
            .map_or(0, |n| n.min(MAX_LORE_TIMER_TURNS) as u32)
    };
    let sticky = turns(&["sticky"]);
    let cooldown = turns(&["cooldown"]);
    let delay = turns(&["delay"]);

    let entry_id = {
        let raw_id = v
            .get("id")
            .or_else(|| v.get("uid"))
            .and_then(|x| {
                x.as_str()
                    .map(ToString::to_string)
                    .or_else(|| x.as_i64().map(|n| n.to_string()))
            })
            .unwrap_or_default();
        if raw_id.is_empty() {
            format!("{pack_id}-e-{idx}")
        } else {
            format!("{pack_id}-{raw_id}")
        }
    };

    Some(LoreEntry {
        id: entry_id,
        title,
        category: "世界书".to_string(),
        enabled,
        always_active,
        primary_keywords,
        secondary_keywords,
        secondary_logic: map_st_logic(v),
        is_regex,
        priority,
        content,
        shared_with_assistant: true,
        updated_at: Utc::now(),
        scope: LoreScope::Global,
        fid: None,
        pack_id: Some(pack_id.to_string()),
        builtin_version: 0,
        user_modified: false,
        shared_with_analysis: false,
        positive_examples: Vec::new(),
        negative_examples: Vec::new(),
        position: map_st_position(v),
        depth,
        role: map_st_role(v),
        case_sensitive,
        match_whole_words,
        probability,
        exclude_recursion,
        prevent_recursion,
        sticky,
        cooldown,
        delay,
    })
}

/// 酒馆 `extensions.depth_prompt`（角色备注）→ 常驻的按深度注入条目
fn depth_prompt_entry(v: &Value, pack_id: &str) -> Option<LoreEntry> {
    let content = val_str(v, &["prompt"]);
    if content.trim().is_empty() {
        return None;
    }
    let depth = v.get("depth").and_then(Value::as_u64).unwrap_or(4) as u32;
    let role = match map_st_role(v) {
        // 深度 0 的 assistant 注入等同预填充
        LoreRole::Assistant if depth == 0 => LoreRole::System,
        role => role,
    };
    Some(LoreEntry {
        id: format!("{pack_id}-depth-prompt"),
        title: "角色备注（depth_prompt）".to_string(),
        category: "世界书".to_string(),
        enabled: true,
        always_active: true,
        priority: 100,
        content,
        shared_with_assistant: true,
        updated_at: Utc::now(),
        pack_id: Some(pack_id.to_string()),
        position: LorePosition::AtDepth,
        depth,
        role,
        probability: 100,
        exclude_recursion: true,
        prevent_recursion: true,
        ..Default::default()
    })
}

fn looks_like_display_html(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("<div")
        || lower.contains("<style")
        || lower.contains("<script")
        || lower.contains("<iframe")
        || lower.contains("<section")
        || lower.contains("<details")
        || lower.contains("<table")
}

fn regex_security_warning(name: &str, replacement: &str) -> Option<String> {
    let lower = replacement.to_ascii_lowercase();
    let mut hits = Vec::new();
    if lower.contains("<script") {
        hits.push("<script>");
    }
    if lower.contains("<iframe") {
        hits.push("<iframe>");
    }
    if lower.contains("<link") {
        hits.push("<link>");
    }
    if (lower.contains("https://") || lower.contains("http://"))
        && (lower.contains(".js") || lower.contains("cdn.") || lower.contains("src="))
    {
        hits.push("外部脚本/资源链接");
    }
    if hits.is_empty() {
        None
    } else {
        Some(format!(
            "正则脚本「{name}」替换内容包含未执行的高风险前端标记（{}），已按纯文本安全策略隔离",
            hits.join("、")
        ))
    }
}

/// 正则脚本无法通过安全编译（不支持的语法、超长、超出编译体积）时返回给用户的说明
fn regex_compile_warning(name: &str, raw_pattern: &str) -> Option<String> {
    let (pattern, _, _) = parse_st_regex_pattern_with_global(raw_pattern);
    let err = compile_user_regex_with_byte_limit(&pattern, MAX_RP_REGEX_PATTERN_BYTES).err()?;
    // 语法错误带多行定位图，只保留一行摘要（末行通常是原因）
    let lines: Vec<&str> = err.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let reason = match lines.as_slice() {
        [first, .., last] => format!("{first} {last}"),
        _ => err,
    };
    let reason: String = reason.chars().take(160).collect();
    Some(format!("跳过不兼容的正则脚本 {name}: {reason}"))
}

fn push_unique_stage(stages: &mut Vec<TextCleanerStage>, stage: TextCleanerStage) {
    if !stages.contains(&stage) {
        stages.push(stage);
    }
}

fn parse_st_regex_scripts(v: &Value, pack_id: &str) -> (Vec<TextCleaner>, Vec<String>) {
    let Some(arr) = v
        .get("extensions")
        .and_then(|e| e.get("regex_scripts"))
        .and_then(Value::as_array)
        .or_else(|| v.get("regex_scripts").and_then(Value::as_array))
    else {
        return (Vec::new(), Vec::new());
    };

    let mut out = Vec::new();
    let mut warnings = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        let pattern = val_str(item, &["findRegex", "find_regex", "pattern"]);
        if pattern.is_empty() {
            continue;
        }
        let replacement = val_str(item, &["replaceString", "replace_string", "replacement"]);
        let name = {
            let n = val_str(item, &["scriptName", "name"]);
            if n.is_empty() {
                format!("正则脚本 {}", idx + 1)
            } else {
                n
            }
        };
        if let Some(warn) = regex_security_warning(&name, &replacement) {
            warnings.push(warn);
        }
        let mut disabled = item
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // 保留脚本本体便于修改，但停用并告知用户
        if let Some(warn) = regex_compile_warning(&name, &pattern) {
            warnings.push(warn);
            disabled = true;
        }
        let trim_strings = val_str_vec(item, &["trimStrings", "trim_strings"]);
        let min_depth = item.get("minDepth").or_else(|| item.get("min_depth")).and_then(Value::as_u64).map(|n| n as u32);
        let max_depth = item.get("maxDepth").or_else(|| item.get("max_depth")).and_then(Value::as_u64).map(|n| n as u32);
        let prompt_only = item.get("promptOnly").and_then(Value::as_bool).unwrap_or(false);
        let markdown_only = item.get("markdownOnly").and_then(Value::as_bool).unwrap_or(false);

        let placements: Vec<i64> = item
            .get("placement")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_else(|| vec![2]);

        let looks_html_display = looks_like_display_html(&replacement);
        let mut stages = Vec::new();
        if markdown_only && prompt_only {
            // 酒馆语义：显示与发给模型两处都生效
            push_unique_stage(&mut stages, TextCleanerStage::AiDisplay);
            push_unique_stage(&mut stages, TextCleanerStage::AiPrompt);
        } else if markdown_only {
            // 严格隔离：仅显示渲染，绝不注入 AiPrompt / UserInput（即使 placement 同时含 [1, 2]）
            push_unique_stage(&mut stages, TextCleanerStage::AiDisplay);
        } else if prompt_only {
            for p in placements {
                match p {
                    1 => push_unique_stage(&mut stages, TextCleanerStage::UserInput),
                    2 => push_unique_stage(&mut stages, TextCleanerStage::AiPrompt),
                    _ => {}
                }
            }
            if stages.is_empty() {
                push_unique_stage(&mut stages, TextCleanerStage::AiPrompt);
            }
        } else {
            for p in placements {
                match p {
                    1 => {
                        if !looks_html_display {
                            push_unique_stage(&mut stages, TextCleanerStage::UserInput);
                        }
                    }
                    2 => {
                        if !looks_html_display {
                            push_unique_stage(&mut stages, TextCleanerStage::AiPrompt);
                        }
                        push_unique_stage(&mut stages, TextCleanerStage::AiDisplay);
                    }
                    _ => {}
                }
            }
            if stages.is_empty() {
                push_unique_stage(
                    &mut stages,
                    if looks_html_display {
                        TextCleanerStage::AiDisplay
                    } else {
                        TextCleanerStage::AiPrompt
                    },
                );
            }
        }

        let base_id = {
            let raw_id = val_str(item, &["id"]);
            if raw_id.is_empty() {
                format!("{pack_id}-rx-{idx}")
            } else {
                format!("{pack_id}-{raw_id}")
            }
        };

        for (s_idx, stage) in stages.into_iter().enumerate() {
            let id = if s_idx == 0 {
                base_id.clone()
            } else {
                format!("{base_id}-{s_idx}")
            };
            out.push(TextCleaner {
                id,
                name: name.clone(),
                enabled: !disabled,
                stage,
                pattern: pattern.clone(),
                replacement: replacement.clone(),
                is_regex: true,
                order: idx as i32,
                trim_strings: trim_strings.clone(),
                min_depth,
                max_depth,
                pack_id: Some(pack_id.to_string()),
            });
        }
    }
    (out, warnings)
}

fn parse_worldbook_value(
    v: &Value,
    fallback_pack_id: &str,
    fallback_name: &str,
) -> Result<ImportedWorldbookBundle, EngineError> {
    let now_ts = Utc::now().timestamp();
    let name = {
        let n = val_str(v, &["name"]);
        if n.is_empty() {
            fallback_name.to_string()
        } else {
            n
        }
    };
    let description = val_str(v, &["description"]);
    let scan_depth = v
        .get("scan_depth")
        .or_else(|| v.get("scanDepth"))
        .and_then(Value::as_u64)
        .unwrap_or(4) as u32;
    let token_budget = v
        .get("token_budget")
        .or_else(|| v.get("tokenBudget"))
        .and_then(Value::as_u64)
        .unwrap_or(1200) as u32;
    let recursive_scanning = v
        .get("recursive_scanning")
        .or_else(|| v.get("recursiveScanning"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut entries = Vec::new();
    let entries_val = if v.is_array() {
        Some(v)
    } else {
        v.get("entries")
    };
    match entries_val {
        Some(Value::Array(arr)) => {
            for (idx, item) in arr.iter().enumerate() {
                if let Some(e) = parse_lore_entry(item, fallback_pack_id, idx) {
                    entries.push(e);
                }
            }
        }
        Some(Value::Object(map)) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| match (a.parse::<u64>(), b.parse::<u64>()) {
                (Ok(x), Ok(y)) => x.cmp(&y),
                _ => a.cmp(b),
            });
            for (idx, k) in keys.into_iter().enumerate() {
                if let Some(item) = map.get(k)
                    && let Some(e) = parse_lore_entry(item, fallback_pack_id, idx)
                {
                    entries.push(e);
                }
            }
        }
        _ => {
            return Err(EngineError::InvalidInput(
                "世界书 JSON 缺少 entries 字段（支持数组或对象映射）".to_string(),
            ));
        }
    }

    Ok(ImportedWorldbookBundle {
        meta: RpLorePackMeta {
            pack_id: fallback_pack_id.to_string(),
            name,
            description,
            scan_depth,
            token_budget,
            recursive_scanning,
            updated_at: now_ts,
            ..RpLorePackMeta::default()
        },
        entries,
    })
}

/// 导入 SillyTavern 世界书 JSON（兼容 `entries: {"0": ...}` 对象映射与 `entries: [...]` 数组）。
pub fn import_sillytavern_worldbook_json(
    raw: &str,
    fallback_name: &str,
) -> Result<ImportedWorldbookBundle, EngineError> {
    check_json_size(raw)?;
    let v: Value = serde_json::from_str(raw)
        .map_err(|e| EngineError::InvalidInput(format!("世界书 JSON 解析失败：{e}")))?;
    let pack_id = format!("wb-{}", Uuid::new_v4().simple());
    parse_worldbook_value(&v, &pack_id, fallback_name)
}

/// 导入 SillyTavern 角色卡 JSON（兼容 V1 / V2 / V3），自动提取内嵌世界书与正则脚本。
pub fn import_sillytavern_character_json(raw: &str) -> Result<ImportedCharacterBundle, EngineError> {
    check_json_size(raw)?;
    let root: Value = serde_json::from_str(raw)
        .map_err(|e| EngineError::InvalidInput(format!("角色卡 JSON 解析失败：{e}")))?;
    let data = root.get("data").filter(|d| d.is_object()).unwrap_or(&root);
    let name = val_str(data, &["name"]);
    if name.trim().is_empty() {
        return Err(EngineError::InvalidInput("角色卡缺少 name 字段".to_string()));
    }

    let now_ts = Utc::now().timestamp();
    let card_id = format!("char-{}", Uuid::new_v4().simple());

    let (mut lore_pack, mut lore_entries, mut bound_lore_pack_ids) =
        if let Some(book) = data.get("character_book").filter(|b| b.is_object()) {
            let pack_id = format!("wb-{card_id}");
            let bundle = parse_worldbook_value(book, &pack_id, &format!("{name} 世界书"))?;
            (Some(bundle.meta), bundle.entries, vec![pack_id])
        } else {
            (None, Vec::new(), Vec::new())
        };

    if let Some(depth_prompt) = data.get("extensions").and_then(|e| e.get("depth_prompt")) {
        let pack_id = format!("wb-{card_id}");
        if let Some(entry) = depth_prompt_entry(depth_prompt, &pack_id) {
            if lore_pack.is_none() {
                lore_pack = Some(RpLorePackMeta {
                    pack_id: pack_id.clone(),
                    name: format!("{name} 世界书"),
                    updated_at: now_ts,
                    ..RpLorePackMeta::default()
                });
                bound_lore_pack_ids.push(pack_id);
            }
            lore_entries.push(entry);
        }
    }

    let (cleaners, warnings) = parse_st_regex_scripts(data, &card_id);
    let cleaner_ids = cleaners.iter().map(|c| c.id.clone()).collect();

    let card = RpCharacterCard {
        id: card_id,
        name: name.trim().to_string(),
        avatar_data_url: None,
        description: val_str(data, &["description"]),
        personality: val_str(data, &["personality"]),
        scenario: val_str(data, &["scenario"]),
        first_mes: val_str(data, &["first_mes"]),
        alternate_greetings: val_str_vec(data, &["alternate_greetings"]),
        mes_example: val_str(data, &["mes_example"]),
        system_prompt: val_str(data, &["system_prompt"]),
        post_history_instructions: val_str(data, &["post_history_instructions"]),
        creator: val_str(data, &["creator"]),
        creator_notes: val_str(data, &["creator_notes"]),
        tags: val_str_vec(data, &["tags"]),
        bound_lore_pack_ids,
        cleaner_ids,
        created_at: now_ts,
        updated_at: now_ts,
        default_preset_id: None,
    };

    Ok(ImportedCharacterBundle {
        card,
        lore_pack,
        lore_entries,
        cleaners,
        warnings,
        preset: None,
        extra_lore_packs: Vec::new(),
    })
}

/// 导入 SillyTavern PNG 角色卡（优先 `ccv3`，回退 `chara`）。
pub fn import_sillytavern_character_png(bytes: &[u8]) -> Result<ImportedCharacterBundle, EngineError> {
    let json_text = read_sillytavern_png_chara_json(bytes)?;
    import_sillytavern_character_json(&json_text)
}

fn known_marker(id: &str) -> Option<&'static str> {
    match id {
        "worldInfoBefore" => Some("worldInfoBefore"),
        "worldInfoAfter" => Some("worldInfoAfter"),
        "charDescription" => Some("charDescription"),
        "charPersonality" => Some("charPersonality"),
        "scenario" => Some("scenario"),
        "personaDescription" => Some("personaDescription"),
        "dialogueExamples" => Some("dialogueExamples"),
        "chatHistory" => Some("chatHistory"),
        "authorsNote" => Some("authorsNote"),
        "postHistoryInstructions" | "jailbreak" => Some("postHistoryInstructions"),
        "tiebaContext" => Some("tiebaContext"),
        "tiebaTools" => Some("tiebaTools"),
        "rpBuilder" => Some("rpBuilder"),
        "webSearch" => Some("webSearch"),
        _ => None,
    }
}

/// 预设缺少 `tiebaContext` / `tiebaTools` / `rpBuilder` / `webSearch` marker 时追加为默认关闭步骤
fn ensure_resident_markers(steps: &mut Vec<PromptStep>) {
    let mut next_order = steps.iter().map(|s| s.order).max().unwrap_or(-10);
    for (marker, name) in [
        ("tiebaContext", "贴吧页面上下文"),
        ("tiebaTools", "贴吧工具表"),
        ("rpBuilder", "角色卡与世界书构建工坊"),
        ("webSearch", "联网搜索"),
    ] {
        if steps.iter().any(|s| s.marker.as_deref() == Some(marker)) {
            continue;
        }
        next_order = next_order.saturating_add(10);
        steps.push(PromptStep {
            id: marker.to_string(),
            name: name.to_string(),
            role: "system".to_string(),
            enabled: false,
            pinned_position: "after_context".to_string(),
            content: String::new(),
            order: next_order,
            marker: Some(marker.to_string()),
            injection_depth: 0,
            injection_order: 100,
        });
    }
}

/// 导入 SillyTavern 对话预设 JSON（`prompts[]` + `prompt_order[]` -> `PromptStep`，`extensions.regex_scripts` -> `TextCleaner`）。
pub fn import_sillytavern_preset_json(
    raw: &str,
    fallback_name: &str,
) -> Result<ImportedPresetBundle, EngineError> {
    check_json_size(raw)?;
    let root: Value = serde_json::from_str(raw)
        .map_err(|e| EngineError::InvalidInput(format!("预设 JSON 解析失败：{e}")))?;
    if !root.is_object() {
        return Err(EngineError::InvalidInput("预设 JSON 必须是对象".to_string()));
    }

    let thinking_display = root
        .get("thinking_display")
        .or_else(|| {
            root.get("extensions")
                .and_then(|e| e.get("tieba_prime"))
                .and_then(|t| t.get("thinking_display"))
        })
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| if s == "hide" { "hidden" } else { s }.to_string());

    let reply_length = root
        .get("reply_length")
        .or_else(|| {
            root.get("extensions")
                .and_then(|e| e.get("tieba_prime"))
                .and_then(|t| t.get("reply_length"))
        })
        .and_then(|v| serde_json::from_value::<AssistantReplyLength>(v.clone()).ok());

    // 兼容直接导入贴吧 Prime 原生 RpPreset JSON（含 steps 而无 SillyTavern prompts）
    if root.get("steps").and_then(Value::as_array).is_some()
        && root.get("prompts").is_none()
        && let Ok(mut native) = serde_json::from_value::<RpPreset>(root.clone())
    {
        native.id = format!("preset-{}", Uuid::new_v4().simple());
        if native.name.trim().is_empty() {
            native.name = fallback_name.to_string();
        }
        native.is_builtin = false;
        if native.thinking_display.as_deref() == Some("hide") {
            native.thinking_display = Some("hidden".to_string());
        }
        native.sampling.max_context = native.sampling.max_context.filter(|v| *v > 0);
        native.updated_at = Utc::now().timestamp();
        return Ok(ImportedPresetBundle {
            preset: native,
            cleaners: Vec::new(),
            warnings: Vec::new(),
        });
    }

    let preset_id = format!("preset-{}", Uuid::new_v4().simple());
    let name = {
        let n = val_str(&root, &["name"]);
        if n.is_empty() {
            fallback_name.to_string()
        } else {
            n
        }
    };
    let description = val_str(&root, &["description"]);

    let prompt_defs: Vec<&Value> = root
        .get("prompts")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();

    // 按 identifier 建立索引
    let mut by_id: Map<String, Value> = Map::new();
    for p in &prompt_defs {
        let id = val_str(p, &["identifier", "id"]);
        if !id.is_empty() {
            by_id.insert(id, (*p).clone());
        }
    }

    // 解析 prompt_order（优先 character_id == 100001）
    let mut ordered_entries: Vec<(String, Option<bool>)> = Vec::new();
    if let Some(order_groups) = root.get("prompt_order").and_then(Value::as_array) {
        // `character_id` 在野外预设中既有整数也有字符串
        let is_active_group = |g: &Value| {
            g.get("character_id").is_some_and(|id| {
                id.as_i64() == Some(100001) || id.as_str().map(str::trim) == Some("100001")
            })
        };
        let chosen = order_groups
            .iter()
            .find(|g| is_active_group(g))
            .or_else(|| order_groups.first());
        if let Some(items) = chosen
            .and_then(|g| g.get("order"))
            .and_then(Value::as_array)
        {
            for item in items {
                let id = val_str(item, &["identifier", "id"]);
                if !id.is_empty() {
                    let en = item.get("enabled").and_then(Value::as_bool);
                    ordered_entries.push((id, en));
                }
            }
        }
    }

    // 补充未在 prompt_order 中出现的 prompts：存在有效排序时它们一律停用（酒馆不会发送它们）
    let unlisted_enabled = (!ordered_entries.is_empty()).then_some(false);
    let mut seen = HashSet::new();
    for (id, _) in &ordered_entries {
        seen.insert(id.clone());
    }
    for p in &prompt_defs {
        let id = val_str(p, &["identifier", "id"]);
        if !id.is_empty() && !seen.contains(&id) {
            seen.insert(id.clone());
            ordered_entries.push((id, unlisted_enabled));
        }
    }

    let mut steps = Vec::new();
    let mut saw_history = false;
    for (idx, (id, order_enabled)) in ordered_entries.into_iter().enumerate() {
        let Some(p) = by_id.get(&id) else {
            continue;
        };
        let is_marker = p
            .get("marker")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || known_marker(&id).is_some();
        let marker = if is_marker {
            known_marker(&id).map(ToString::to_string)
        } else {
            None
        };
        if marker.as_deref() == Some("chatHistory") {
            saw_history = true;
        }
        let enabled = order_enabled
            .or_else(|| p.get("enabled").and_then(Value::as_bool))
            .unwrap_or(true);
        let role = {
            let r = val_str(p, &["role"]);
            match r.as_str() {
                "user" | "assistant" | "system" => r,
                _ => "system".to_string(),
            }
        };
        let injection_position = p
            .get("injection_position")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let injection_depth = p
            .get("injection_depth")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let injection_order = p
            .get("injection_order")
            .and_then(Value::as_i64)
            .unwrap_or(100) as i32;
        let pinned_position = if injection_position == 1 {
            "at_depth"
        } else if !saw_history {
            "before_context"
        } else {
            "bottom"
        };
        let step_name = {
            let n = val_str(p, &["name"]);
            if n.is_empty() { id.clone() } else { n }
        };
        steps.push(PromptStep {
            id,
            name: step_name,
            role,
            enabled,
            pinned_position: pinned_position.to_string(),
            content: val_str(p, &["content"]),
            order: (idx as i32) * 10,
            marker,
            injection_depth,
            injection_order,
        });
    }

    // 保证导入纯写作预设零工具冲突，且用户可一键开启。
    ensure_resident_markers(&mut steps);

    let sampling = RpSamplingParams {
        temperature: root
            .get("temperature")
            .and_then(Value::as_f64)
            .map(|x| x as f32),
        top_p: root.get("top_p").and_then(Value::as_f64).map(|x| x as f32),
        top_k: root.get("top_k").and_then(Value::as_u64).map(|x| x as u32),
        min_p: root.get("min_p").and_then(Value::as_f64).map(|x| x as f32),
        presence_penalty: root
            .get("presence_penalty")
            .and_then(Value::as_f64)
            .map(|x| x as f32),
        frequency_penalty: root
            .get("frequency_penalty")
            .and_then(Value::as_f64)
            .map(|x| x as f32),
        repetition_penalty: root
            .get("repetition_penalty")
            .and_then(Value::as_f64)
            .map(|x| x as f32),
        max_tokens: root
            .get("openai_max_tokens")
            .or_else(|| root.get("max_tokens"))
            .and_then(Value::as_u64)
            .map(|x| x as u32),
        max_context: ["openai_max_context", "max_context"].iter().find_map(|key| {
            root.get(*key)
                .and_then(Value::as_u64)
                .and_then(|x| u32::try_from(x).ok())
                .filter(|x| *x > 0)
        }),
        stop: val_str_vec(&root, &["stop", "stopping_strings"]),
    };

    let (cleaners, warnings) = parse_st_regex_scripts(&root, &preset_id);
    let cleaner_ids = cleaners.iter().map(|c| c.id.clone()).collect();

    Ok(ImportedPresetBundle {
        preset: RpPreset {
            id: preset_id,
            name,
            description,
            is_builtin: false,
            steps,
            sampling,
            cleaner_ids,
            permissions: None,
            thinking_display,
            reply_length,
            updated_at: Utc::now().timestamp(),
        },
        cleaners,
        warnings,
    })
}

fn export_lore_entry_json(entry: &LoreEntry, uid: usize) -> Value {
    let logic_code = match entry.secondary_logic {
        LoreSecondaryLogic::AndAny => 0,
        LoreSecondaryLogic::NotAll => 1,
        LoreSecondaryLogic::NotAny => 2,
        LoreSecondaryLogic::AndAll => 3,
    };
    let pos_code = match entry.position {
        LorePosition::BeforeChar => 0,
        LorePosition::AfterChar => 1,
        LorePosition::AtDepth => 4,
    };
    let role_code = match entry.role {
        LoreRole::System => 0,
        LoreRole::User => 1,
        LoreRole::Assistant => 2,
    };
    json!({
        "uid": uid,
        "id": entry.id,
        "comment": entry.title,
        "key": entry.primary_keywords,
        "keysecondary": entry.secondary_keywords,
        "selectiveLogic": logic_code,
        "constant": entry.always_active,
        "disable": !entry.enabled,
        "order": entry.priority,
        "position": pos_code,
        "depth": entry.depth,
        "role": role_code,
        "content": entry.content,
        "use_regex": entry.is_regex,
        "caseSensitive": entry.case_sensitive,
        "matchWholeWords": entry.match_whole_words,
        "useProbability": entry.probability < 100,
        "probability": entry.probability,
        "excludeRecursion": entry.exclude_recursion,
        "preventRecursion": entry.prevent_recursion,
        "sticky": entry.sticky,
        "cooldown": entry.cooldown,
        "delay": entry.delay,
    })
}

/// 角色卡内嵌 `character_book` 条目：在世界书字段之外补齐 CCv2/v3 规范字段名
fn export_character_book_entry_json(entry: &LoreEntry, uid: usize) -> Value {
    let mut v = export_lore_entry_json(entry, uid);
    let mut extensions = Map::new();
    for key in [
        "position",
        "depth",
        "role",
        "selectiveLogic",
        "probability",
        "useProbability",
        "excludeRecursion",
        "preventRecursion",
        "sticky",
        "cooldown",
        "delay",
    ] {
        extensions.insert(key.to_string(), v[key].clone());
    }
    v["keys"] = json!(entry.primary_keywords);
    v["secondary_keys"] = json!(entry.secondary_keywords);
    v["selective"] = json!(!entry.secondary_keywords.is_empty());
    v["enabled"] = json!(entry.enabled);
    v["insertion_order"] = json!(entry.priority);
    v["extensions"] = Value::Object(extensions);
    v
}

fn export_cleaners_json(cleaners: &[TextCleaner]) -> Vec<Value> {
    cleaners
        .iter()
        .map(|c| {
            let (placement, prompt_only, markdown_only) = match c.stage {
                TextCleanerStage::UserInput => (vec![1], false, false),
                TextCleanerStage::AiPrompt => (vec![2], true, false),
                TextCleanerStage::AiDisplay => (vec![2], false, true),
                TextCleanerStage::PreMatch => (vec![1], true, false),
                TextCleanerStage::PostModel => (vec![2], false, true),
            };
            json!({
                "id": c.id,
                "scriptName": c.name,
                "findRegex": c.pattern,
                "replaceString": c.replacement,
                "trimStrings": c.trim_strings,
                "placement": placement,
                "disabled": !c.enabled,
                "promptOnly": prompt_only,
                "markdownOnly": markdown_only,
                "minDepth": c.min_depth,
                "maxDepth": c.max_depth,
            })
        })
        .collect()
}

/// 导出 SillyTavern 世界书 JSON（对象映射格式，兼容全版本 ST）。
pub fn export_sillytavern_worldbook_json(
    meta: &RpLorePackMeta,
    entries: &[LoreEntry],
) -> Result<String, EngineError> {
    let mut map = Map::new();
    for (idx, e) in entries.iter().enumerate() {
        map.insert(idx.to_string(), export_lore_entry_json(e, idx));
    }
    let obj = json!({
        "name": meta.name,
        "description": meta.description,
        "scan_depth": meta.scan_depth,
        "token_budget": meta.token_budget,
        "recursive_scanning": meta.recursive_scanning,
        "entries": map,
    });
    serde_json::to_string_pretty(&obj).map_err(EngineError::Json)
}

/// 导出 SillyTavern Character Card V2 JSON（含内嵌 `character_book` 与 `extensions.regex_scripts`）。
pub fn export_sillytavern_character_v2_json(
    card: &RpCharacterCard,
    lore_pack: Option<&RpLorePackMeta>,
    lore_entries: &[LoreEntry],
    cleaners: &[TextCleaner],
) -> Result<String, EngineError> {
    let mut data = json!({
        "name": card.name,
        "description": card.description,
        "personality": card.personality,
        "scenario": card.scenario,
        "first_mes": card.first_mes,
        "alternate_greetings": card.alternate_greetings,
        "mes_example": card.mes_example,
        "system_prompt": card.system_prompt,
        "post_history_instructions": card.post_history_instructions,
        "creator": card.creator,
        "creator_notes": card.creator_notes,
        "tags": card.tags,
        "extensions": {
            "regex_scripts": export_cleaners_json(cleaners),
        }
    });
    if let Some(meta) = lore_pack {
        let arr: Vec<Value> = lore_entries
            .iter()
            .enumerate()
            .map(|(idx, e)| export_character_book_entry_json(e, idx))
            .collect();
        data["character_book"] = json!({
            "name": meta.name,
            "description": meta.description,
            "scan_depth": meta.scan_depth,
            "token_budget": meta.token_budget,
            "recursive_scanning": meta.recursive_scanning,
            "entries": arr,
        });
    }
    let wrapped = json!({
        "spec": "chara_card_v2",
        "spec_version": "2.0",
        "data": data,
    });
    serde_json::to_string_pretty(&wrapped).map_err(EngineError::Json)
}

/// 整卡导出中标准 `ccv3` / `chara` 回退块的 JSON
fn tpcard_fallback_json(
    bundle: &TiebaPrimeCardBundle,
    with_book: bool,
) -> Result<(String, String), EngineError> {
    let mut card = bundle.character.clone();
    card.avatar_data_url = None;
    let book = bundle.lore_packs.first().filter(|_| with_book);
    let v2 = export_sillytavern_character_v2_json(&card, book, &bundle.lore_entries, &bundle.cleaners)?;
    let mut v3: Value = serde_json::from_str(&v2)?;
    v3["spec"] = json!("chara_card_v3");
    v3["spec_version"] = json!("3.0");
    Ok((serde_json::to_string(&v3)?, v2))
}

fn png_data_url_bytes(url: &str) -> Option<Vec<u8>> {
    let b64 = url.strip_prefix("data:image/png;base64,")?;
    STANDARD.decode(b64.trim()).ok()
}

/// 无任何可用立绘时的纯色渐变底图（400×600 RGB）
fn fallback_cover_png() -> Result<Vec<u8>, EngineError> {
    const W: u32 = 400;
    const H: u32 = 600;
    let mut raw = Vec::with_capacity((H * (1 + W * 3)) as usize);
    for y in 0..H {
        raw.push(0); // filter: none
        let shade = (y * 64 / H) as u8;
        for _ in 0..W {
            raw.extend_from_slice(&[36 + shade, 72 + shade, 112 + shade]);
        }
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    let idat = encoder
        .write_all(&raw)
        .and_then(|()| encoder.finish())
        .map_err(|e| EngineError::InvalidInput(format!("占位封面压缩失败：{e}")))?;

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&W.to_be_bytes());
    ihdr.extend_from_slice(&H.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = Vec::from(&PNG_SIGNATURE[..]);
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &idat);
    write_png_chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

/// 导出 Tieba Prime 原生整卡 PNG：`tpcard`（完整 bundle）+ 标准 `ccv3` / `chara` 回退块。
///
/// 底图优先级：卡片 PNG 头像 → `base_png`（已落盘的原卡）→ 内置封面 → 纯色占位图。
pub fn export_tieba_prime_card_png(
    bundle: &TiebaPrimeCardBundle,
    base_png: Option<&[u8]>,
) -> Result<Vec<u8>, EngineError> {
    let mut embedded = bundle.clone();
    embedded.format = TIEBA_PRIME_CARD_FORMAT.to_string();
    // 图像即 PNG 本体，元数据内不再重复存一份头像
    embedded.character.avatar_data_url = None;
    let tpcard = serde_json::to_string(&embedded)?;
    if tpcard.len() > MAX_ST_JSON_BYTES {
        return Err(EngineError::InvalidInput("整卡数据过大，无法写入 PNG".to_string()));
    }

    let avatar = bundle.character.avatar_data_url.as_deref().and_then(|url| {
        png_data_url_bytes(url).or_else(|| {
            let (_, b64) = url.strip_prefix("data:image/")?.split_once(";base64,")?;
            cover_to_png(&STANDARD.decode(b64.trim()).ok()?, 1024).ok()
        })
    });
    let fallback = fallback_cover_png()?;
    let candidates = [
        avatar.as_deref(),
        base_png,
        builtin_card_cover_png(&bundle.character.id),
    ];
    let image = candidates
        .into_iter()
        .flatten()
        .find_map(|png| strip_png_metadata(png).ok())
        .unwrap_or_else(|| fallback.clone());

    // 超出 PNG 上限时依次：换占位图 → 回退块不带世界书（完整数据仍在 `tpcard`）
    for (base, with_book) in [(&image, true), (&fallback, true), (&fallback, false)] {
        let (ccv3, chara) = tpcard_fallback_json(&embedded, with_book)?;
        let png = rewrite_png(
            base,
            |_| false,
            &[
                (TPCARD_PNG_KEYWORD, &tpcard),
                ("ccv3", &ccv3),
                ("chara", &chara),
            ],
        )?;
        if png.len() <= MAX_ST_PNG_BYTES {
            return Ok(png);
        }
    }
    Err(EngineError::InvalidInput("整卡数据超过 PNG 大小上限".to_string()))
}

/// 将外来整卡转为可安全落库的导入结果：全部 ID 重新分配（不覆盖内置或既有资产），
/// 剔除审核管线正则，世界书一律不共享给巡逻分析。预设权限原样保留，运行期仍受全局上限钳制。
fn tpcard_to_import_bundle(
    bundle: TiebaPrimeCardBundle,
) -> Result<ImportedCharacterBundle, EngineError> {
    let TiebaPrimeCardBundle {
        format: _,
        character: mut card,
        preset,
        lore_packs,
        mut lore_entries,
        cleaners,
    } = bundle;
    if card.name.trim().is_empty() {
        return Err(EngineError::InvalidInput("角色卡缺少 name 字段".to_string()));
    }
    if lore_entries.len() > MAX_TPCARD_LORE_ENTRIES {
        return Err(EngineError::InvalidInput(format!(
            "整卡世界书条目过多（上限 {MAX_TPCARD_LORE_ENTRIES}）"
        )));
    }

    let now_ts = Utc::now().timestamp();
    let mut warnings = Vec::new();
    card.id = format!("char-{}", Uuid::new_v4().simple());
    card.avatar_data_url = None;
    card.created_at = now_ts;
    card.updated_at = now_ts;

    // 世界书包：重新分配 ID；原本不对通用助手与巡逻开放的专属包保持专属
    let mut packs = lore_packs;
    if packs.is_empty() && !lore_entries.is_empty() {
        packs.push(RpLorePackMeta {
            name: format!("{} 世界书", card.name),
            ..RpLorePackMeta::default()
        });
    }
    let mut pack_ids: HashMap<String, String> = HashMap::new();
    for pack in &mut packs {
        let old = pack.pack_id.clone();
        let mut members = lore_entries
            .iter()
            .filter(|e| e.pack_id.as_deref() == Some(old.as_str()))
            .peekable();
        let private = is_rp_private_lore_pack(&old)
            || (members.peek().is_some()
                && members.all(|e| !e.shared_with_assistant && !e.shared_with_analysis));
        let prefix = if private { RP_PRIVATE_LORE_PACK_PREFIX } else { "wb-" };
        pack.pack_id = format!("{prefix}{}", Uuid::new_v4().simple());
        pack_ids.insert(old, pack.pack_id.clone());
    }
    for (idx, entry) in lore_entries.iter_mut().enumerate() {
        let pack_id = entry
            .pack_id
            .as_ref()
            .and_then(|old| pack_ids.get(old))
            .cloned()
            .or_else(|| packs.first().map(|p| p.pack_id.clone()));
        entry.id = format!("{}-{idx}", pack_id.as_deref().unwrap_or(&card.id));
        entry.pack_id = pack_id;
        entry.shared_with_analysis = false;
        entry.builtin_version = 0;
    }
    card.bound_lore_pack_ids = card
        .bound_lore_pack_ids
        .iter()
        .filter_map(|old| pack_ids.get(old).cloned())
        .collect();
    if card.bound_lore_pack_ids.is_empty() && !packs.is_empty() {
        card.bound_lore_pack_ids = packs.iter().map(|p| p.pack_id.clone()).collect();
    }

    // 正则：仅保留对话链路阶段
    let total = cleaners.len();
    let mut cleaner_ids: HashMap<String, String> = HashMap::new();
    let mut cleaners: Vec<TextCleaner> = cleaners
        .into_iter()
        .filter(|c| {
            matches!(
                c.stage,
                TextCleanerStage::UserInput
                    | TextCleanerStage::AiPrompt
                    | TextCleanerStage::AiDisplay
            )
        })
        .collect();
    if cleaners.len() < total {
        warnings.push(format!(
            "已丢弃 {} 条作用于审核管线的正则脚本",
            total - cleaners.len()
        ));
    }
    for (idx, cleaner) in cleaners.iter_mut().enumerate() {
        if let Some(warn) = regex_security_warning(&cleaner.name, &cleaner.replacement) {
            warnings.push(warn);
        }
        if cleaner.is_regex
            && let Some(warn) = regex_compile_warning(&cleaner.name, &cleaner.pattern)
        {
            cleaner.enabled = false;
            if !warnings.contains(&warn) {
                warnings.push(warn);
            }
        }
        let new_id = format!("{}-rx-{idx}", card.id);
        cleaner_ids.insert(cleaner.id.clone(), new_id.clone());
        cleaner.id = new_id;
        cleaner.pack_id = Some(card.id.clone());
    }
    let remap = |ids: &[String]| -> Vec<String> {
        ids.iter()
            .filter_map(|old| cleaner_ids.get(old).cloned())
            .collect()
    };
    card.cleaner_ids = remap(&card.cleaner_ids);

    let preset = preset.map(|mut p| {
        p.id = format!("preset-{}", Uuid::new_v4().simple());
        p.is_builtin = false;
        p.updated_at = now_ts;
        p.cleaner_ids = remap(&p.cleaner_ids);
        ensure_resident_markers(&mut p.steps);
        let tool_groups: Vec<&str> = p
            .steps
            .iter()
            .filter(|s| s.enabled)
            .filter_map(|s| s.marker.as_deref())
            .filter(|m| matches!(*m, "tiebaTools" | "rpBuilder"))
            .collect();
        if !tool_groups.is_empty() {
            warnings.push(format!(
                "内嵌预设「{}」开启了工具组 {}（仍受全局权限上限约束）",
                p.name,
                tool_groups.join("、")
            ));
        }
        p
    });
    card.default_preset_id = match &preset {
        Some(p) => Some(p.id.clone()),
        None => card
            .default_preset_id
            .take()
            .filter(|id| id.starts_with("builtin-")),
    };

    let mut packs = packs.into_iter();
    Ok(ImportedCharacterBundle {
        card,
        lore_pack: packs.next(),
        lore_entries,
        cleaners,
        warnings,
        preset,
        extra_lore_packs: packs.collect(),
    })
}

fn read_tpcard(bytes: &[u8]) -> Result<Option<TiebaPrimeCardBundle>, EngineError> {
    let Some(payload) = read_png_card_payload(bytes, TPCARD_PNG_KEYWORD)? else {
        return Ok(None);
    };
    let bundle: TiebaPrimeCardBundle = serde_json::from_str(&decode_card_payload(&payload)?)
        .map_err(|e| EngineError::InvalidInput(format!("tpcard 解析失败：{e}")))?;
    if bundle.format != TIEBA_PRIME_CARD_FORMAT {
        return Err(EngineError::InvalidInput(format!(
            "不支持的整卡格式「{}」",
            bundle.format
        )));
    }
    Ok(Some(bundle))
}

/// 导入 PNG 角色卡：优先还原 `tpcard` 整卡，否则按 SillyTavern `ccv3` / `chara` 导入。
pub fn import_character_card_png(bytes: &[u8]) -> Result<ImportedCharacterBundle, EngineError> {
    match read_tpcard(bytes).and_then(|t| t.map(tpcard_to_import_bundle).transpose()) {
        Ok(Some(bundle)) => Ok(bundle),
        Ok(None) => import_sillytavern_character_png(bytes),
        Err(err) => {
            // 整卡块损坏时仍尝试标准回退块；两者皆无则报告整卡错误
            let Ok(mut bundle) = import_sillytavern_character_png(bytes) else {
                return Err(err);
            };
            bundle
                .warnings
                .push(format!("整卡数据无法读取，已按酒馆角色卡导入：{err}"));
            Ok(bundle)
        }
    }
}

/// ZIP（`.charx`）与 WebP 角色卡最大文件大小（16 MiB）
pub const MAX_CARD_ARCHIVE_BYTES: usize = 16 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 2048;
/// 压缩包内最多尝试解析的备选 JSON 数量
const MAX_ZIP_JSON_CANDIDATES: usize = 16;
const ZIP_LOCAL_HEADER: &[u8] = b"PK\x03\x04";

/// 将任意常见位图转为 PNG，长边超过 `max_side` 时等比缩小
pub fn cover_to_png(bytes: &[u8], max_side: u32) -> Result<Vec<u8>, EngineError> {
    let fail = |e: String| EngineError::InvalidInput(format!("封面图片无法处理：{e}"));
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| fail(e.to_string()))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().map_err(|e| fail(e.to_string()))?;
    if img.width().max(img.height()) > max_side {
        img = img.thumbnail(max_side, max_side);
    }
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| fail(e.to_string()))?;
    Ok(out.into_inner())
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// 按魔数识别图片类型并生成去除元数据的 `data:` URL
fn image_data_url(bytes: &[u8]) -> Option<String> {
    let (mime, data) = if bytes.starts_with(PNG_SIGNATURE) {
        ("png", strip_png_metadata(bytes).ok()?)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ("jpeg", bytes.to_vec())
    } else if is_webp(bytes) {
        ("webp", strip_webp_metadata(bytes).ok()?)
    } else if bytes.starts_with(b"GIF8") {
        ("gif", bytes.to_vec())
    } else {
        return None;
    };
    Some(format!("data:image/{mime};base64,{}", STANDARD.encode(data)))
}

fn looks_like_card(v: &Value) -> bool {
    if v.get("format").and_then(Value::as_str) == Some(TIEBA_PRIME_CARD_FORMAT) {
        return true;
    }
    if v.get("spec")
        .and_then(Value::as_str)
        .is_some_and(|s| s.starts_with("chara_card"))
    {
        return true;
    }
    let data = v.get("data").filter(|d| d.is_object()).unwrap_or(v);
    data.get("name").is_some_and(Value::is_string)
        && ["first_mes", "description", "personality"]
            .iter()
            .any(|k| data.get(*k).is_some())
}

/// 角色卡 JSON：Tieba Prime 整卡或 SillyTavern V1 / V2 / V3
fn import_character_card_json(raw: &str) -> Result<ImportedCharacterBundle, EngineError> {
    check_json_size(raw)?;
    let raw = raw.trim_start_matches('\u{feff}');
    let root: Value = serde_json::from_str(raw)
        .map_err(|e| EngineError::InvalidInput(format!("角色卡 JSON 解析失败：{e}")))?;
    if root.get("format").and_then(Value::as_str) != Some(TIEBA_PRIME_CARD_FORMAT) {
        return import_sillytavern_character_json(raw);
    }
    let bundle: TiebaPrimeCardBundle = serde_json::from_value(root)
        .map_err(|e| EngineError::InvalidInput(format!("整卡 JSON 解析失败：{e}")))?;
    let avatar = bundle
        .character
        .avatar_data_url
        .clone()
        .filter(|u| u.starts_with("data:image/"));
    let mut imported = tpcard_to_import_bundle(bundle)?;
    imported.card.avatar_data_url = avatar;
    Ok(imported)
}

// ---- ZIP / CharX -----------------------------------------------------------

struct ZipEntry {
    name: String,
    flags: u16,
    method: u16,
    compressed_size: usize,
    local_offset: usize,
}

fn le_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn bad_zip() -> EngineError {
    EngineError::InvalidInput("ZIP / CharX 文件结构损坏或不受支持".to_string())
}

/// 读取中央目录（不支持 ZIP64 与分卷）
fn zip_entries(bytes: &[u8]) -> Result<Vec<ZipEntry>, EngineError> {
    // 结束记录固定 22 字节 + 最长 64 KiB 注释
    let tail = bytes.len().saturating_sub(22 + 65_535);
    let eocd = bytes[tail..]
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .map(|p| p + tail)
        .ok_or_else(bad_zip)?;
    let count = usize::from(le_u16(bytes, eocd + 10).ok_or_else(bad_zip)?);
    let mut at = le_u32(bytes, eocd + 16).ok_or_else(bad_zip)? as usize;
    if count > MAX_ZIP_ENTRIES {
        return Err(EngineError::InvalidInput(format!(
            "压缩包内文件过多（上限 {MAX_ZIP_ENTRIES}）"
        )));
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if bytes.get(at..at.saturating_add(4)) != Some(b"PK\x01\x02".as_slice()) {
            return Err(bad_zip());
        }
        let field16 = |off: usize| le_u16(bytes, at + off).ok_or_else(bad_zip);
        let field32 = |off: usize| le_u32(bytes, at + off).ok_or_else(bad_zip);
        let name_len = usize::from(field16(28)?);
        let name = bytes.get(at + 46..at + 46 + name_len).ok_or_else(bad_zip)?;
        out.push(ZipEntry {
            name: String::from_utf8_lossy(name).replace('\\', "/"),
            flags: field16(8)?,
            method: field16(10)?,
            compressed_size: field32(20)? as usize,
            local_offset: field32(42)? as usize,
        });
        at += 46 + name_len + usize::from(field16(30)?) + usize::from(field16(32)?);
    }
    Ok(out)
}

/// 解出单个条目（stored / deflate），输出超过 `max_bytes` 时报错
fn zip_read(bytes: &[u8], entry: &ZipEntry, max_bytes: usize) -> Result<Vec<u8>, EngineError> {
    if entry.flags & 1 != 0 {
        return Err(EngineError::InvalidInput("不支持加密的压缩包".to_string()));
    }
    let at = entry.local_offset;
    if bytes.get(at..at.saturating_add(4)) != Some(ZIP_LOCAL_HEADER) {
        return Err(bad_zip());
    }
    let name_len = usize::from(le_u16(bytes, at + 26).ok_or_else(bad_zip)?);
    let extra_len = usize::from(le_u16(bytes, at + 28).ok_or_else(bad_zip)?);
    let start = at + 30 + name_len + extra_len;
    let data = start
        .checked_add(entry.compressed_size)
        .and_then(|end| bytes.get(start..end))
        .ok_or_else(bad_zip)?;
    let out = match entry.method {
        0 => data.to_vec(),
        8 => {
            let mut out = Vec::new();
            DeflateDecoder::new(data)
                .take(max_bytes as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| bad_zip())?;
            out
        }
        other => {
            return Err(EngineError::InvalidInput(format!(
                "压缩包使用了不支持的压缩方式 {other}"
            )));
        }
    };
    if out.len() > max_bytes {
        return Err(EngineError::InvalidInput(format!(
            "压缩包内「{}」超过上限 {max_bytes} 字节",
            entry.name
        )));
    }
    Ok(out)
}

/// 定位角色卡 JSON：`card.json` → `tpcard.json` → 首个内容像角色卡的 `*.json`
fn zip_card_json(bytes: &[u8], entries: &[ZipEntry]) -> Result<String, EngineError> {
    let utf8 = |raw: Vec<u8>| {
        String::from_utf8(raw)
            .map_err(|e| EngineError::InvalidInput(format!("角色卡 JSON 不是有效 UTF-8：{e}")))
    };
    for wanted in ["card.json", "tpcard.json"] {
        if let Some(entry) = entries.iter().find(|e| e.name.eq_ignore_ascii_case(wanted)) {
            return utf8(zip_read(bytes, entry, MAX_ST_JSON_BYTES)?);
        }
    }
    entries
        .iter()
        .filter(|e| {
            e.name.to_ascii_lowercase().ends_with(".json") && !e.name.starts_with("__MACOSX/")
        })
        .take(MAX_ZIP_JSON_CANDIDATES)
        .filter_map(|e| utf8(zip_read(bytes, e, MAX_ST_JSON_BYTES).ok()?).ok())
        .find(|text| {
            serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
                .is_ok_and(|v| looks_like_card(&v))
        })
        .ok_or_else(|| EngineError::InvalidInput("压缩包中未找到角色卡 JSON".to_string()))
}

/// 头像候选：CCv3 `assets` 声明的图标（`main` 优先）→ `assets/icon/` → `assets/` 下任意图片
fn zip_icon<'a>(entries: &'a [ZipEntry], card_json: &str) -> Option<&'a ZipEntry> {
    let is_image = |name: &str| {
        let lower = name.to_ascii_lowercase();
        [".png", ".webp", ".jpg", ".jpeg", ".gif"]
            .iter()
            .any(|ext| lower.ends_with(ext))
    };
    let root: Value = serde_json::from_str(card_json.trim_start_matches('\u{feff}')).ok()?;
    let mut icons: Vec<&Value> = root
        .get("data")
        .and_then(|d| d.get("assets"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|a| a.get("type").and_then(Value::as_str) == Some("icon"))
        .collect();
    icons.sort_by_key(|a| a.get("name").and_then(Value::as_str) != Some("main"));
    let declared = icons.iter().find_map(|a| {
        let uri = a.get("uri").and_then(Value::as_str)?;
        // 规范拼写为 `embeded://`
        let path = uri
            .strip_prefix("embeded://")
            .or_else(|| uri.strip_prefix("embedded://"))?;
        entries.iter().find(|e| e.name == path && is_image(&e.name))
    });
    declared.or_else(|| {
        ["assets/icon/", "assets/"].iter().find_map(|prefix| {
            entries
                .iter()
                .find(|e| e.name.to_ascii_lowercase().starts_with(prefix) && is_image(&e.name))
        })
    })
}

fn import_character_card_zip(bytes: &[u8]) -> Result<ImportedCharacterBundle, EngineError> {
    let entries = zip_entries(bytes)?;
    let json = zip_card_json(bytes, &entries)?;
    let mut bundle = import_character_card_json(&json)?;
    if let Some(entry) = zip_icon(&entries, &json) {
        match zip_read(bytes, entry, MAX_ST_PNG_BYTES)
            .ok()
            .and_then(|raw| image_data_url(&raw))
        {
            Some(url) => bundle.card.avatar_data_url = Some(url),
            None => bundle
                .warnings
                .push(format!("封面图片「{}」无法读取，已忽略", entry.name)),
        }
    }
    Ok(bundle)
}

// ---- WebP ------------------------------------------------------------------

type RiffChunk<'a> = (&'a [u8], &'a [u8]);

fn webp_chunks(bytes: &[u8]) -> Result<Vec<RiffChunk<'_>>, EngineError> {
    let truncated = || EngineError::InvalidInput("WebP 数据块被截断".to_string());
    if !is_webp(bytes) {
        return Err(EngineError::InvalidInput("不是有效的 WebP 文件".to_string()));
    }
    let mut at = 12usize;
    let mut out = Vec::new();
    while at + 8 <= bytes.len() {
        let size = le_u32(bytes, at + 4).ok_or_else(truncated)? as usize;
        let data = (at + 8)
            .checked_add(size)
            .and_then(|end| bytes.get(at + 8..end))
            .ok_or_else(truncated)?;
        out.push((&bytes[at..at + 4], data));
        // 奇数长度块后有 1 字节填充
        at += 8 + size + (size & 1);
    }
    Ok(out)
}

/// 去除 WebP 内的 EXIF / XMP 元数据，避免头像里重复携带整份角色卡
fn strip_webp_metadata(bytes: &[u8]) -> Result<Vec<u8>, EngineError> {
    let mut body = b"WEBP".to_vec();
    for (kind, data) in webp_chunks(bytes)? {
        if kind == b"EXIF" || kind == b"XMP " {
            continue;
        }
        body.extend_from_slice(kind);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        let start = body.len();
        body.extend_from_slice(data);
        if kind == b"VP8X" && !data.is_empty() {
            body[start] &= !0x0C; // 清除 EXIF / XMP 标志位
        }
        if data.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// 解码 EXIF 字段文本：处理 `UserComment` 字符集前缀与 UTF-16
fn decode_exif_text(raw: &[u8], little_endian: bool) -> String {
    let (body, unicode) = match raw.get(..8) {
        Some(b"UNICODE\0") => (&raw[8..], true),
        Some(b"ASCII\0\0\0") | Some(b"\0\0\0\0\0\0\0\0") => (&raw[8..], false),
        _ => (raw, false),
    };
    let zeros = body.iter().filter(|&&b| b == 0).count();
    // 有些写入方声明 UNICODE 实际写的是 UTF-8，按零字节占比判断
    if (unicode && zeros > 0) || zeros * 5 > body.len() * 2 {
        let big = !little_endian || body.first() == Some(&0);
        let units: Vec<u16> = body
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| {
                if big {
                    u16::from_be_bytes(c)
                } else {
                    u16::from_le_bytes(c)
                }
            })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(body).into_owned()
}

/// 收集 EXIF（TIFF 结构）里 IFD0 与 Exif 子目录的文本字段
fn exif_texts(data: &[u8]) -> Vec<String> {
    let tiff = data.strip_prefix(b"Exif\0\0").unwrap_or(data);
    let le = match tiff.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Vec::new(),
    };
    let u16_at = |at: usize| le_u16(tiff, at).map(|v| if le { v } else { v.swap_bytes() });
    let u32_at = |at: usize| le_u32(tiff, at).map(|v| if le { v } else { v.swap_bytes() });
    let mut out = Vec::new();
    let mut dirs: Vec<usize> = u32_at(4).map(|v| v as usize).into_iter().collect();
    let mut visited = 0;
    while let Some(dir) = dirs.pop() {
        visited += 1;
        if visited > 4 {
            break;
        }
        for i in 0..usize::from(u16_at(dir).unwrap_or(0)).min(64) {
            let at = dir.saturating_add(2 + i * 12);
            let (Some(tag), Some(kind), Some(count)) = (u16_at(at), u16_at(at + 2), u32_at(at + 4))
            else {
                break;
            };
            if tag == 0x8769 {
                dirs.extend(u32_at(at + 8).map(|v| v as usize));
                continue;
            }
            // 仅取字节类字段：BYTE / ASCII / UNDEFINED
            let len = count as usize;
            if !matches!(kind, 1 | 2 | 7) || len <= 4 {
                continue;
            }
            let Some(value) = u32_at(at + 8)
                .map(|v| v as usize)
                .and_then(|off| tiff.get(off..off.checked_add(len)?))
            else {
                continue;
            };
            out.push(decode_exif_text(value, le));
        }
    }
    out
}

fn card_json_text(text: &str) -> Option<String> {
    serde_json::from_str::<Value>(text)
        .is_ok_and(|v| looks_like_card(&v))
        .then(|| text.to_string())
}

/// 整段文本即载荷：JSON、Base64，或逗号分隔的字节值（旧版酒馆写法）
fn decode_whole_payload(text: &str) -> Option<String> {
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    if text.starts_with('{') {
        return card_json_text(text);
    }
    if text.contains(',') {
        let bytes: Option<Vec<u8>> = text.split(',').map(|n| n.trim().parse().ok()).collect();
        let decoded = String::from_utf8(bytes?).ok()?;
        // 解出的内容必须是 JSON 或 Base64，不再递归解析字节列表
        return card_json_text(&decoded)
            .or_else(|| card_json_text(&decode_card_payload(decoded.as_bytes()).ok()?));
    }
    card_json_text(&decode_card_payload(text.as_bytes()).ok()?)
}

/// `chara\0<payload>`、`chara: <payload>`、`<x:chara>payload</x:chara>` 等带关键字的载荷
fn decode_keyed_payload(text: &str, keyword: &str) -> Option<String> {
    text.match_indices(keyword).take(16).find_map(|(at, _)| {
        let rest = &text[at + keyword.len()..];
        let value = rest.trim_start_matches(|c: char| {
            matches!(c, '\0' | ':' | '=' | '>' | '"' | '\'') || c.is_whitespace()
        });
        if value.len() == rest.len() {
            return None;
        }
        if value.starts_with('{') {
            let mut stream = serde_json::Deserializer::from_str(value).into_iter::<Value>();
            let v = stream.next()?.ok()?;
            return looks_like_card(&v).then(|| v.to_string());
        }
        let end = value
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '\r' | '\n')))
            .unwrap_or(value.len());
        card_json_text(&decode_card_payload(&value.as_bytes()[..end]).ok()?)
    })
}

fn import_character_card_webp(bytes: &[u8]) -> Result<ImportedCharacterBundle, EngineError> {
    let mut texts = Vec::new();
    for (kind, data) in webp_chunks(bytes)? {
        if kind == b"EXIF" {
            texts.extend(exif_texts(data));
        } else if kind != b"XMP " {
            continue;
        }
        // 整块原文兜底：XMP，以及不按 TIFF 结构写入的 EXIF
        texts.push(
            String::from_utf8_lossy(data)
                .replace("&quot;", "\"")
                .replace("&amp;", "&"),
        );
    }
    let json = texts
        .iter()
        .find_map(|t| decode_whole_payload(t))
        .or_else(|| {
            ["tpcard", "ccv3", "chara"]
                .iter()
                .find_map(|k| texts.iter().find_map(|t| decode_keyed_payload(t, k)))
        })
        .ok_or_else(|| {
            EngineError::InvalidInput("WebP 中未找到角色卡元数据（EXIF / XMP）".to_string())
        })?;
    let mut bundle = import_character_card_json(&json)?;
    bundle.card.avatar_data_url = image_data_url(bytes);
    Ok(bundle)
}

/// 按魔数识别并导入角色卡：PNG、ZIP / `.charx`、WebP 或 JSON。
///
/// ZIP 与 WebP 的封面写入 `card.avatar_data_url`；PNG 的图像本体即封面，由调用方处理。
pub fn import_character_card_bytes(
    filename_hint: Option<&str>,
    bytes: &[u8],
) -> Result<ImportedCharacterBundle, EngineError> {
    if bytes.starts_with(PNG_SIGNATURE) {
        return import_character_card_png(bytes);
    }
    let zip = bytes.starts_with(ZIP_LOCAL_HEADER);
    if zip || is_webp(bytes) {
        if bytes.len() > MAX_CARD_ARCHIVE_BYTES {
            return Err(EngineError::InvalidInput(format!(
                "角色卡文件过大（{} 字节），上限 {MAX_CARD_ARCHIVE_BYTES} 字节",
                bytes.len()
            )));
        }
        return if zip {
            import_character_card_zip(bytes)
        } else {
            import_character_card_webp(bytes)
        };
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let text = text.trim_start_matches('\u{feff}').trim_start();
        if text.starts_with('{') {
            return import_character_card_json(text);
        }
    }
    let name = filename_hint.filter(|s| !s.is_empty()).unwrap_or("上传文件");
    Err(EngineError::InvalidInput(format!(
        "无法识别「{name}」的格式，支持 PNG、CharX / ZIP、WebP 与 JSON 角色卡"
    )))
}

/// 导出 SillyTavern 预设 JSON。
pub fn export_sillytavern_preset_json(
    preset: &RpPreset,
    cleaners: &[TextCleaner],
) -> Result<String, EngineError> {
    let mut sorted: Vec<&PromptStep> = preset.steps.iter().collect();
    sorted.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    let prompts: Vec<Value> = sorted
        .iter()
        .map(|s| {
            json!({
                "identifier": s.id,
                "name": s.name,
                "role": s.role,
                "content": s.content,
                "marker": s.marker.is_some(),
                "enabled": s.enabled,
                "injection_position": if s.pinned_position == "at_depth" { 1 } else { 0 },
                "injection_depth": s.injection_depth,
                "injection_order": s.injection_order,
            })
        })
        .collect();
    let order: Vec<Value> = sorted
        .iter()
        .map(|s| json!({ "identifier": s.id, "enabled": s.enabled }))
        .collect();

    let mut obj = json!({
        "name": preset.name,
        "description": preset.description,
        "prompts": prompts,
        "prompt_order": [{ "character_id": 100001, "order": order }],
        "extensions": {
            "regex_scripts": export_cleaners_json(cleaners),
        }
    });
    if let Some(v) = preset.sampling.temperature {
        obj["temperature"] = json!(v);
    }
    if let Some(v) = preset.sampling.top_p {
        obj["top_p"] = json!(v);
    }
    if let Some(v) = preset.sampling.top_k {
        obj["top_k"] = json!(v);
    }
    if let Some(v) = preset.sampling.min_p {
        obj["min_p"] = json!(v);
    }
    if let Some(v) = preset.sampling.presence_penalty {
        obj["presence_penalty"] = json!(v);
    }
    if let Some(v) = preset.sampling.frequency_penalty {
        obj["frequency_penalty"] = json!(v);
    }
    if let Some(v) = preset.sampling.repetition_penalty {
        obj["repetition_penalty"] = json!(v);
    }
    if let Some(v) = preset.sampling.max_tokens {
        obj["openai_max_tokens"] = json!(v);
    }
    if let Some(v) = preset.sampling.max_context {
        obj["openai_max_context"] = json!(v);
    }
    if let Some(v) = preset.reply_length {
        obj["reply_length"] = json!(v);
        obj["extensions"]["tieba_prime"]["reply_length"] = json!(v);
    }
    if !preset.sampling.stop.is_empty() {
        obj["stop"] = json!(preset.sampling.stop);
    }
    if let Some(td) = preset.thinking_display.as_deref().filter(|s| !s.trim().is_empty()) {
        obj["thinking_display"] = json!(td);
        obj["extensions"]["tieba_prime"]["thinking_display"] = json!(td);
    }

    serde_json::to_string_pretty(&obj).map_err(EngineError::Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_png() -> Vec<u8> {
        let mut png = Vec::new();
        png.extend_from_slice(PNG_SIGNATURE);
        // 1x1 IHDR
        let ihdr: [u8; 13] = [0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0];
        png.extend_from_slice(&(ihdr.len() as u32).to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&ihdr);
        let mut crc_in = Vec::from(&b"IHDR"[..]);
        crc_in.extend_from_slice(&ihdr);
        png.extend_from_slice(&crc32_ieee(&crc_in).to_be_bytes());
        // IEND
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&crc32_ieee(b"IEND").to_be_bytes());
        png
    }

    #[test]
    fn character_v2_json_and_png_ccv3_roundtrip() {
        let raw_v2 = r#"{
            "spec": "chara_card_v2",
            "spec_version": "2.0",
            "data": {
                "name": "云汐",
                "description": "守望灯塔的少女",
                "personality": "冷静温柔",
                "scenario": "海雾之夜",
                "first_mes": "灯塔还亮着。",
                "alternate_greetings": ["你终于来了。"],
                "mes_example": "<START>",
                "system_prompt": "保持克制文风",
                "post_history_instructions": "别替用户说话",
                "creator": "tieba-prime",
                "tags": ["奇幻", "治愈"],
                "character_book": {
                    "name": "灯塔设定集",
                    "scan_depth": 5,
                    "token_budget": 800,
                    "recursive_scanning": true,
                    "entries": {
                        "0": {
                            "uid": 0,
                            "comment": "灯塔规则",
                            "key": ["灯塔"],
                            "keysecondary": ["风暴"],
                            "selectiveLogic": 1,
                            "constant": false,
                            "position": 4,
                            "depth": 2,
                            "role": 0,
                            "content": "风暴来袭时不可熄灯"
                        }
                    }
                },
                "extensions": {
                    "regex_scripts": [
                        {
                            "id": "r1",
                            "scriptName": "去除调试标签",
                            "findRegex": "/\\[debug\\]/gi",
                            "replaceString": "",
                            "placement": [2],
                            "promptOnly": true,
                            "trimStrings": []
                        }
                    ]
                }
            }
        }"#;

        let imported = import_sillytavern_character_json(raw_v2).unwrap();
        assert_eq!(imported.card.name, "云汐");
        assert_eq!(imported.card.bound_lore_pack_ids.len(), 1);
        assert_eq!(imported.lore_entries.len(), 1);
        assert_eq!(imported.lore_entries[0].secondary_logic, LoreSecondaryLogic::NotAll);
        assert_eq!(imported.lore_entries[0].position, LorePosition::AtDepth);
        assert_eq!(imported.lore_entries[0].depth, 2);
        assert_eq!(imported.cleaners.len(), 1);
        assert_eq!(imported.cleaners[0].stage, TextCleanerStage::AiPrompt);

        let exported = export_sillytavern_character_v2_json(
            &imported.card,
            imported.lore_pack.as_ref(),
            &imported.lore_entries,
            &imported.cleaners,
        )
        .unwrap();

        // PNG 优先读取 ccv3
        let fallback_v1 = r#"{"name":"旧名字","description":"旧描述"}"#;
        let png_with_chara = embed_sillytavern_chara_png(&minimal_png(), fallback_v1, "chara").unwrap();
        let png_with_both = embed_sillytavern_chara_png(&png_with_chara, &exported, "ccv3").unwrap();
        let from_png = import_sillytavern_character_png(&png_with_both).unwrap();
        assert_eq!(from_png.card.name, "云汐");
        assert_eq!(from_png.lore_entries.len(), 1);
        assert_eq!(from_png.cleaners.len(), 1);
    }

    #[test]
    fn worldbook_supports_object_map_and_array_roundtrip() {
        let obj_map = r#"{
            "name": "测试书",
            "entries": {
                "10": { "key": ["乙"], "constant": true, "content": "常驻B" },
                "2": { "key": ["甲"], "selectiveLogic": 3, "keysecondary": ["丙", "丁"], "content": "条件A" }
            }
        }"#;
        let b1 = import_sillytavern_worldbook_json(obj_map, "默认").unwrap();
        assert_eq!(b1.entries.len(), 2);
        assert_eq!(b1.entries[0].secondary_logic, LoreSecondaryLogic::AndAll);
        assert!(b1.entries[1].always_active);

        let exported = export_sillytavern_worldbook_json(&b1.meta, &b1.entries).unwrap();
        let b2 = import_sillytavern_worldbook_json(&exported, "默认").unwrap();
        assert_eq!(b2.entries.len(), 2);

        let arr_fmt = r#"{
            "entries": [
                { "key": ["x"], "content": "数组条目", "probability": 80, "useProbability": true }
            ]
        }"#;
        let b3 = import_sillytavern_worldbook_json(arr_fmt, "数组书").unwrap();
        assert_eq!(b3.meta.name, "数组书");
        assert_eq!(b3.entries[0].probability, 80);
    }

    #[test]
    fn preset_import_export_roundtrip() {
        let raw = r#"{
            "name": "测试预设",
            "temperature": 0.9,
            "top_p": 0.92,
            "top_k": 40,
            "openai_max_tokens": 2048,
            "stopping_strings": ["\nUser:"],
            "prompts": [
                { "identifier": "main", "name": "主提示", "role": "system", "content": "你是{{char}}", "marker": false },
                { "identifier": "chatHistory", "name": "历史", "marker": true },
                { "identifier": "depthNote", "name": "深度提示", "role": "system", "content": "细节描写", "injection_position": 1, "injection_depth": 2, "injection_order": 50 }
            ],
            "prompt_order": [{
                "character_id": 100001,
                "order": [
                    { "identifier": "main", "enabled": true },
                    { "identifier": "chatHistory", "enabled": true },
                    { "identifier": "depthNote", "enabled": true }
                ]
            }],
            "extensions": {
                "regex_scripts": [
                    { "id": "rx1", "scriptName": "清理", "findRegex": "foo", "replaceString": "bar", "placement": [1] }
                ]
            }
        }"#;

        let imported = import_sillytavern_preset_json(raw, "默认").unwrap();
        assert_eq!(imported.preset.name, "测试预设");
        assert_eq!(imported.preset.sampling.temperature, Some(0.9));
        assert_eq!(imported.preset.sampling.top_k, Some(40));
        assert_eq!(imported.preset.sampling.max_tokens, Some(2048));
        assert_eq!(imported.preset.steps.len(), 7);
        assert_eq!(imported.preset.steps[1].marker.as_deref(), Some("chatHistory"));
        let ctx_step = imported
            .preset
            .steps
            .iter()
            .find(|s| s.marker.as_deref() == Some("tiebaContext"))
            .expect("should append tiebaContext marker");
        assert!(!ctx_step.enabled);
        let tools_step = imported
            .preset
            .steps
            .iter()
            .find(|s| s.marker.as_deref() == Some("tiebaTools"))
            .expect("should append tiebaTools marker");
        assert!(!tools_step.enabled);
        let web_step = imported
            .preset
            .steps
            .iter()
            .find(|s| s.marker.as_deref() == Some("webSearch"))
            .expect("should append webSearch marker");
        assert!(!web_step.enabled);
        let builder_step = imported
            .preset
            .steps
            .iter()
            .find(|s| s.marker.as_deref() == Some("rpBuilder"))
            .expect("should append rpBuilder marker");
        assert!(!builder_step.enabled);
        assert_eq!(imported.preset.steps[2].pinned_position, "at_depth");
        assert_eq!(imported.preset.steps[2].injection_depth, 2);
        assert_eq!(imported.cleaners.len(), 1);
        assert_eq!(imported.cleaners[0].stage, TextCleanerStage::UserInput);

        let exported = export_sillytavern_preset_json(&imported.preset, &imported.cleaners).unwrap();
        let reimported = import_sillytavern_preset_json(&exported, "默认").unwrap();
        assert_eq!(reimported.preset.name, "测试预设");
        assert_eq!(reimported.preset.steps.len(), 7);
        assert_eq!(reimported.cleaners.len(), 1);
    }

    fn build_zip(files: &[(&str, &[u8], u16)]) -> Vec<u8> {
        use flate2::write::DeflateEncoder;
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, method) in files {
            let body = if *method == 8 {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).unwrap();
                enc.finish().unwrap()
            } else {
                data.to_vec()
            };
            let offset = out.len() as u32;
            let mut common = Vec::new();
            common.extend_from_slice(&20u16.to_le_bytes()); // version needed
            common.extend_from_slice(&0u16.to_le_bytes()); // flags
            common.extend_from_slice(&method.to_le_bytes());
            common.extend_from_slice(&[0; 4]); // time / date
            common.extend_from_slice(&crc32_ieee(data).to_le_bytes());
            common.extend_from_slice(&(body.len() as u32).to_le_bytes());
            common.extend_from_slice(&(data.len() as u32).to_le_bytes());
            common.extend_from_slice(&(name.len() as u16).to_le_bytes());
            common.extend_from_slice(&0u16.to_le_bytes()); // extra
            out.extend_from_slice(ZIP_LOCAL_HEADER);
            out.extend_from_slice(&common);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&body);
            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&20u16.to_le_bytes()); // version made by
            central.extend_from_slice(&common);
            central.extend_from_slice(&[0; 10]); // comment / disk / attrs
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn real_webp() -> Vec<u8> {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([9, 8, 7])));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::WebP).unwrap();
        out.into_inner()
    }

    fn append_riff_chunk(webp: &[u8], kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = webp.to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
        let size = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        out
    }

    /// `Exif\0\0` + 小端 TIFF：IFD0 -> Exif 子目录 -> UserComment
    fn exif_user_comment(comment: &[u8]) -> Vec<u8> {
        let mut t = b"II*\0".to_vec();
        t.extend_from_slice(&8u32.to_le_bytes());
        for (tag, kind, count, value) in [(0x8769u16, 4u16, 1u32, 26u32), (0x9286, 7, comment.len() as u32, 44)] {
            t.extend_from_slice(&1u16.to_le_bytes());
            t.extend_from_slice(&tag.to_le_bytes());
            t.extend_from_slice(&kind.to_le_bytes());
            t.extend_from_slice(&count.to_le_bytes());
            t.extend_from_slice(&value.to_le_bytes());
            t.extend_from_slice(&0u32.to_le_bytes()); // next IFD
        }
        t.extend_from_slice(comment);
        let mut out = b"Exif\0\0".to_vec();
        out.extend_from_slice(&t);
        out
    }

    const PACKED_CARD: &str = r#"{"spec":"chara_card_v3","spec_version":"3.0","data":{
        "name":"打包角色","description":"来自压缩包","first_mes":"你好",
        "assets":[{"type":"icon","name":"main","uri":"embeded://assets/icon/images/main.png","ext":"png"}],
        "character_book":{"entries":[{"keys":["灯塔"],"content":"灯塔设定"}]}}}"#;

    #[test]
    fn charx_zip_import_reads_card_and_icon() {
        let icon = minimal_png();
        for method in [0u16, 8] {
            let charx = build_zip(&[
                ("assets/other/bg.png", b"\x89PNG-not-this", 0),
                ("card.json", PACKED_CARD.as_bytes(), method),
                ("assets/icon/images/main.png", &icon, method),
            ]);
            let bundle = import_character_card_bytes(Some("a.charx"), &charx).unwrap();
            assert_eq!(bundle.card.name, "打包角色");
            assert_eq!(bundle.lore_entries.len(), 1);
            assert!(!bundle.lore_entries[0].shared_with_analysis);
            assert!(bundle.warnings.is_empty(), "{:?}", bundle.warnings);
            let url = bundle.card.avatar_data_url.unwrap();
            let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
            assert_eq!(STANDARD.decode(b64).unwrap(), icon);
        }
        // 无 card.json 时退回首个像角色卡的 JSON；缺少图标不报错
        let plain = build_zip(&[
            ("meta.json", br#"{"version":1}"#, 0),
            ("hero.json", br#"{"name":"V1","first_mes":"hi"}"#, 8),
        ]);
        let bundle = import_character_card_bytes(None, &plain).unwrap();
        assert_eq!(bundle.card.name, "V1");
        assert!(bundle.card.avatar_data_url.is_none());

        let empty = build_zip(&[("readme.txt", b"x", 0)]);
        assert!(import_character_card_bytes(None, &empty).is_err());
        let mut truncated = build_zip(&[("card.json", PACKED_CARD.as_bytes(), 0)]);
        truncated.truncate(truncated.len() - 10);
        assert!(import_character_card_bytes(None, &truncated).is_err());
    }

    #[test]
    fn webp_import_reads_exif_payload_and_keeps_cover() {
        let card = r#"{"spec":"chara_card_v2","data":{"name":"网页图角色","first_mes":"嗨","description":"d"}}"#;
        let b64 = STANDARD.encode(card);
        let numbers = card.bytes().map(|b| b.to_string()).collect::<Vec<_>>().join(",");
        let mut utf16 = b"UNICODE\0".to_vec();
        utf16.extend(card.encode_utf16().flat_map(u16::to_le_bytes));
        let payloads: [(&[u8; 4], Vec<u8>); 5] = [
            (b"EXIF", exif_user_comment(format!("ASCII\0\0\0chara\0{b64}").as_bytes())),
            (b"EXIF", exif_user_comment(&utf16)),
            (b"EXIF", exif_user_comment(numbers.as_bytes())),
            (b"EXIF", format!("Exif\0\0chara\0{b64}").into_bytes()),
            (b"XMP ", format!("<x:xmpmeta><st:chara>{b64}</st:chara></x:xmpmeta>").into_bytes()),
        ];
        let plain = real_webp();
        for (kind, data) in payloads {
            let webp = append_riff_chunk(&plain, kind, &data);
            let bundle = import_character_card_bytes(Some("a.webp"), &webp).unwrap();
            assert_eq!(bundle.card.name, "网页图角色");
            let url = bundle.card.avatar_data_url.clone().unwrap();
            let cover = STANDARD
                .decode(url.strip_prefix("data:image/webp;base64,").unwrap())
                .unwrap();
            // 头像不再携带元数据
            assert_eq!(cover, plain);

            // 导出整卡时非 PNG 封面转为 PNG，而非退回占位图
            let exported = export_tieba_prime_card_png(
                &TiebaPrimeCardBundle {
                    format: TIEBA_PRIME_CARD_FORMAT.to_string(),
                    character: bundle.card,
                    preset: None,
                    lore_packs: Vec::new(),
                    lore_entries: Vec::new(),
                    cleaners: Vec::new(),
                },
                None,
            )
            .unwrap();
            let decoded = image::load_from_memory(&exported).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (4, 4));
        }
        let error = import_character_card_bytes(Some("a.webp"), &plain).unwrap_err();
        assert!(error.to_string().contains("WebP"), "{error}");
    }

    #[test]
    fn unified_import_handles_json_formats_and_rejects_unknown() {
        let st = import_character_card_bytes(None, "\u{feff}  {\"name\":\"纯文本\"}".as_bytes()).unwrap();
        assert_eq!(st.card.name, "纯文本");
        let mut card = st.card.clone();
        card.avatar_data_url = Some("data:image/png;base64,AAAA".to_string());
        let native = serde_json::to_vec(&TiebaPrimeCardBundle {
            format: TIEBA_PRIME_CARD_FORMAT.to_string(),
            character: card,
            preset: None,
            lore_packs: Vec::new(),
            lore_entries: Vec::new(),
            cleaners: Vec::new(),
        })
        .unwrap();
        let imported = import_character_card_bytes(Some("card.json"), &native).unwrap();
        assert_eq!(imported.card.name, "纯文本");
        assert_ne!(imported.card.id, st.card.id);
        assert_eq!(imported.card.avatar_data_url.as_deref(), Some("data:image/png;base64,AAAA"));
        for bad in [&b""[..], b"GIF89a", b"[1,2]", b"hello"] {
            assert!(import_character_card_bytes(Some("x.bin"), bad).is_err());
        }
    }

    #[test]
    fn incompatible_regex_scripts_are_disabled_with_warnings() {
        let long = "a".repeat(MAX_RP_REGEX_PATTERN_BYTES + 1);
        let scripts = json!([
            {"scriptName": "变长回顾", "findRegex": "/(?<=a+)b/g", "placement": [1, 2]},
            {"scriptName": "超长", "findRegex": long, "placement": [2]},
            {"scriptName": "语法错误", "findRegex": "([", "placement": [2]},
            {"scriptName": "正常", "findRegex": "/foo/gi", "placement": [2]},
        ]);
        let check = |cleaners: &[TextCleaner], warnings: &[String]| {
            for name in ["变长回顾", "超长", "语法错误"] {
                let hits: Vec<_> = warnings
                    .iter()
                    .filter(|w| w.starts_with(&format!("跳过不兼容的正则脚本 {name}: ")))
                    .collect();
                assert_eq!(hits.len(), 1, "{name}: {warnings:?}");
                assert!(hits[0].chars().count() < 220 && !hits[0].contains('\n'), "{}", hits[0]);
                assert!(cleaners.iter().filter(|c| c.name == name).all(|c| !c.enabled));
            }
            assert!(!warnings.iter().any(|w| w.contains("正常")));
            assert!(cleaners.iter().filter(|c| c.name == "正常").all(|c| c.enabled));
            assert!(cleaners.iter().any(|c| c.name == "正常"));
        };
        let card_json = json!({"name": "正则卡", "extensions": {"regex_scripts": scripts}}).to_string();
        let card = import_sillytavern_character_json(&card_json).unwrap();
        check(&card.cleaners, &card.warnings);

        let preset_json = json!({"prompts": [], "extensions": {"regex_scripts": scripts}}).to_string();
        let preset = import_sillytavern_preset_json(&preset_json, "p").unwrap();
        check(&preset.cleaners, &preset.warnings);

        // 整卡路径：即使元数据里标记为启用也要重新校验
        let mut cleaners = card.cleaners.clone();
        cleaners.iter_mut().for_each(|c| c.enabled = true);
        let native = tpcard_to_import_bundle(TiebaPrimeCardBundle {
            format: TIEBA_PRIME_CARD_FORMAT.to_string(),
            character: card.card.clone(),
            preset: None,
            lore_packs: Vec::new(),
            lore_entries: Vec::new(),
            cleaners,
        })
        .unwrap();
        check(&native.cleaners, &native.warnings);
    }

    #[test]
    fn depth_prompt_becomes_constant_at_depth_entry() {
        let bundle = import_sillytavern_character_json(
            r#"{"name":"甲","extensions":{"depth_prompt":{"prompt":"记住分寸","depth":0,"role":"assistant"}}}"#,
        )
        .unwrap();
        let entry = &bundle.lore_entries[0];
        assert!(entry.always_active);
        assert_eq!(entry.position, LorePosition::AtDepth);
        assert_eq!((entry.depth, entry.role), (0, LoreRole::System));
        let pack = bundle.lore_pack.unwrap();
        assert_eq!(entry.pack_id.as_deref(), Some(pack.pack_id.as_str()));
        assert_eq!(bundle.card.bound_lore_pack_ids, [pack.pack_id]);

        let user = import_sillytavern_character_json(
            r#"{"name":"乙","extensions":{"depth_prompt":{"prompt":"x","role":1}}}"#,
        )
        .unwrap();
        assert_eq!(
            (user.lore_entries[0].depth, user.lore_entries[0].role),
            (4, LoreRole::User)
        );
    }

    #[test]
    fn tpcard_auto_binds_bundled_lore_packs_when_bound_ids_stale_or_empty() {
        let mut card = import_character_card_json(
            r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"王洪文"}}"#,
        )
        .unwrap()
        .card;
        card.bound_lore_pack_ids = vec!["stale-v6-pack".to_string()];
        let pack = RpLorePackMeta {
            pack_id: "rpx-v7-pack".to_string(),
            name: "测试世界书".to_string(),
            description: String::new(),
            scan_depth: 4,
            token_budget: 2048,
            recursive_scanning: false,
            fuzzy_mode: tieba_prime_domain::LoreFuzzyMode::Off,
            fuzzy_top_k: 5,
            fuzzy_threshold: 0.35,
            updated_at: 0,
        };
        let entry = LoreEntry {
            id: "e-1".to_string(),
            title: "测试词条".to_string(),
            primary_keywords: vec!["关键词".into()],
            content: "内容".to_string(),
            pack_id: Some(pack.pack_id.clone()),
            ..Default::default()
        };
        let imported = tpcard_to_import_bundle(TiebaPrimeCardBundle {
            format: TIEBA_PRIME_CARD_FORMAT.to_string(),
            character: card,
            preset: None,
            lore_packs: vec![pack],
            lore_entries: vec![entry],
            cleaners: Vec::new(),
        })
        .unwrap();
        let bound_pack = imported.lore_pack.expect("should import bundled lore pack");
        assert_eq!(imported.card.bound_lore_pack_ids, vec![bound_pack.pack_id]);
    }

    /// 仓库外整卡的导入验签：仅当设置 `TP_EXTERNAL_TPCARD` 时执行
    #[test]
    fn external_tpcard_imports_losslessly() {
        let Ok(path) = std::env::var("TP_EXTERNAL_TPCARD") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let native = import_character_card_png(&bytes).unwrap();
        assert_eq!(native.lore_entries.len(), 209);
        assert!(native.preset.is_some());
        assert_eq!(native.cleaners.len(), 2);
        assert!(native.warnings.is_empty(), "{:?}", native.warnings);
        let tavern = import_sillytavern_character_png(&bytes).unwrap();
        assert_eq!(tavern.lore_entries.len(), 209);
        assert_eq!(tavern.card.name, native.card.name);
        assert_eq!(tavern.card.description, native.card.description);
        for (a, b) in tavern.lore_entries.iter().zip(&native.lore_entries) {
            assert_eq!(
                (&a.content, &a.primary_keywords, a.role, a.depth, a.position),
                (&b.content, &b.primary_keywords, b.role, b.depth, b.position)
            );
        }
    }

    #[test]
    fn preset_max_context_and_reply_length_roundtrip() {
        let raw = r#"{"name":"长上下文","openai_max_context":65536,"openai_max_tokens":900,
            "reply_length":"detailed",
            "prompts":[{"identifier":"main","name":"主","role":"system","content":"x"}]}"#;
        let imported = import_sillytavern_preset_json(raw, "f").unwrap();
        assert_eq!(imported.preset.sampling.max_context, Some(65_536));
        assert_eq!(imported.preset.sampling.max_tokens, Some(900));
        assert_eq!(
            imported.preset.reply_length,
            Some(AssistantReplyLength::Detailed)
        );

        let exported = export_sillytavern_preset_json(&imported.preset, &[]).unwrap();
        let value: Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(value["openai_max_context"], 65_536);
        assert_eq!(value["reply_length"], "detailed");
        let again = import_sillytavern_preset_json(&exported, "f").unwrap().preset;
        assert_eq!(again.sampling.max_context, Some(65_536));
        assert_eq!(again.reply_length, Some(AssistantReplyLength::Detailed));

        // `max_context` 为备用键；非正整数与未知篇幅值忽略
        let fallback = import_sillytavern_preset_json(
            r#"{"openai_max_context":0,"max_context":4096,"reply_length":"huge","prompts":[]}"#,
            "f",
        )
        .unwrap()
        .preset;
        assert_eq!(fallback.sampling.max_context, Some(4096));
        assert_eq!(fallback.reply_length, None);
    }
}
