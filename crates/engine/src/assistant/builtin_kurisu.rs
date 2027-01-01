//! 内置 Amadeus 牧濑红莉栖角色卡 (`builtin-kurisu`) 与 332 条非百科世界书 (`builtin-kurisu-worldbook`)

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use tieba_prime_domain::{
    BUILTIN_KURISU_CHARACTER_ID, BUILTIN_KURISU_LORE_PACK_ID, BUILTIN_KURISU_PRESET_ID,
    DEFAULT_ASSISTANT_CHARACTER_ID, LoreEntry, LoreFuzzyMode, RpCharacterCard, RpLorePackMeta,
};

const KURISU_CARD_JSON: &str = include_str!("data/kurisu_card.json");
const KURISU_WORLDBOOK_JSON: &str = include_str!("data/kurisu_worldbook.json");
const ASSISTANT_COVER_PNG: &[u8] = include_bytes!("data/builtin_assistant_cover.png");
const KURISU_COVER_PNG: &[u8] = include_bytes!("data/builtin_kurisu_cover.png");

/// 内置角色卡的封面 PNG
pub fn builtin_card_cover_png(card_id: &str) -> Option<&'static [u8]> {
    match card_id {
        DEFAULT_ASSISTANT_CHARACTER_ID => Some(ASSISTANT_COVER_PNG),
        BUILTIN_KURISU_CHARACTER_ID => Some(KURISU_COVER_PNG),
        _ => None,
    }
}

/// 内置角色卡封面的 `data:` URL（作为头像下发给前端）
pub fn builtin_card_avatar_data_url(card_id: &str) -> Option<String> {
    builtin_card_cover_png(card_id)
        .map(|png| format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

/// 返回内置 Amadeus 牧濑红莉栖角色卡（`builtin-kurisu`）
pub fn builtin_kurisu_character() -> RpCharacterCard {
    let mut card: RpCharacterCard =
        serde_json::from_str(KURISU_CARD_JSON).expect("builtin kurisu_card.json must be valid");
    card.id = BUILTIN_KURISU_CHARACTER_ID.to_string();
    if !card
        .bound_lore_pack_ids
        .iter()
        .any(|id| id == BUILTIN_KURISU_LORE_PACK_ID)
    {
        card.bound_lore_pack_ids
            .push(BUILTIN_KURISU_LORE_PACK_ID.to_string());
    }
    card.default_preset_id = Some(BUILTIN_KURISU_PRESET_ID.to_string());
    card.avatar_data_url = builtin_card_avatar_data_url(BUILTIN_KURISU_CHARACTER_ID);
    card
}

/// 返回内置牧濑红莉栖 332 条世界书包元信息（默认启用本地 5 层防误触 BM25 模糊召回）
pub fn builtin_kurisu_lore_pack_meta() -> RpLorePackMeta {
    RpLorePackMeta {
        pack_id: BUILTIN_KURISU_LORE_PACK_ID.to_string(),
        name: "牧濑红莉栖 · 因果人设与声口记忆库 (332条)".to_string(),
        description: "Amadeus 牧濑红莉栖非百科化高粒度世界书（含核心因果人设、纯语言文本声口范例、327 条记忆/情境条目与 2 条 @D0 纯语言锚点）".to_string(),
        scan_depth: 4,
        token_budget: 4500,
        recursive_scanning: true,
        fuzzy_mode: LoreFuzzyMode::LocalBm25,
        fuzzy_top_k: 2,
        fuzzy_threshold: 0.35,
        updated_at: 0,
    }
}

/// 返回内置牧濑红莉栖全部 332 条世界书条目
pub fn builtin_kurisu_lore_entries() -> Vec<LoreEntry> {
    serde_json::from_str(KURISU_WORLDBOOK_JSON)
        .expect("builtin kurisu_worldbook.json must be valid")
}
