use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 历史分析来源层级（纯统计 / 大模型辅助）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum HistoryAnalysisLayer {
    Statistical,
    LlmAssisted,
}

/// 提示强度等级（仅作辅助参考，不代表定罪或自动处罚）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AnalysisHintLevel {
    None,
    Low,
    Medium,
    High,
}

/// 贴吧自定义分析维度
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AnalysisDimension {
    pub id: String,
    pub label: String,
    pub description: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub weight: f64,
    #[serde(default)]
    pub enabled: bool,
}

/// 贴吧专属判定规则（供历史分析提示与大模型上下文参考）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AnalysisForumRule {
    pub id: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub severity_hint: String,
    #[serde(default)]
    pub enabled: bool,
}

/// 豁免条件（命中后降低提示强度或仅作记录）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AnalysisExemption {
    pub id: String,
    pub label: String,
    pub description: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
}

/// 单吧历史分析配置画像（零内置吧名偏见，由吧主自行编辑或经草稿确认后落库）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ForumAnalysisProfile {
    pub fid: i64,
    pub fname: String,
    #[serde(default)]
    pub forum_summary: String,
    #[serde(default)]
    pub dimensions: Vec<AnalysisDimension>,
    #[serde(default)]
    pub rules: Vec<AnalysisForumRule>,
    #[serde(default)]
    pub exemptions: Vec<AnalysisExemption>,
    #[serde(default)]
    pub llm_prompt_extra: String,
    #[serde(default)]
    pub enabled_pack_ids: Vec<String>,
    #[serde(default)]
    pub disabled_pack_ids: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub version: u32,
    pub updated_at: DateTime<Utc>,
}

impl ForumAnalysisProfile {
    /// 构造完全中立空白的默认画像
    pub fn empty(fid: i64, fname: &str) -> Self {
        Self {
            fid,
            fname: fname.trim().to_string(),
            forum_summary: String::new(),
            dimensions: Vec::new(),
            rules: Vec::new(),
            exemptions: Vec::new(),
            llm_prompt_extra: String::new(),
            enabled_pack_ids: Vec::new(),
            disabled_pack_ids: Vec::new(),
            enabled: false,
            version: 1,
            updated_at: Utc::now(),
        }
    }

    /// 对画像语义内容归一化后计算 SHA-256 前 16 位十六进制指纹。
    /// 任何维度、规则、豁免、摘要或附加说明的变更都会改变指纹，从而自动使旧缓存失效。
    pub fn compute_hash(&self) -> String {
        #[derive(Serialize)]
        struct CanonicalDim<'a> {
            id: &'a str,
            label: &'a str,
            description: &'a str,
            keywords: Vec<&'a str>,
            weight_bits: u64,
            enabled: bool,
        }
        #[derive(Serialize)]
        struct CanonicalRule<'a> {
            id: &'a str,
            title: &'a str,
            description: &'a str,
            severity_hint: &'a str,
            enabled: bool,
        }
        #[derive(Serialize)]
        struct CanonicalExemption<'a> {
            id: &'a str,
            label: &'a str,
            description: &'a str,
            keywords: Vec<&'a str>,
            enabled: bool,
        }
        #[derive(Serialize)]
        struct CanonicalProfile<'a> {
            fid: i64,
            fname: &'a str,
            forum_summary: &'a str,
            dimensions: Vec<CanonicalDim<'a>>,
            rules: Vec<CanonicalRule<'a>>,
            exemptions: Vec<CanonicalExemption<'a>>,
            llm_prompt_extra: &'a str,
            enabled_pack_ids: Vec<&'a str>,
            disabled_pack_ids: Vec<&'a str>,
            enabled: bool,
        }

        fn sort_trimmed(items: &[String]) -> Vec<&str> {
            let mut v: Vec<&str> = items.iter().map(|s| s.trim()).collect();
            v.sort_unstable();
            v
        }

        let mut dimensions: Vec<CanonicalDim<'_>> = self
            .dimensions
            .iter()
            .map(|d| CanonicalDim {
                id: d.id.trim(),
                label: d.label.trim(),
                description: d.description.trim(),
                keywords: sort_trimmed(&d.keywords),
                weight_bits: if d.weight == 0.0 {
                    0.0f64.to_bits()
                } else {
                    d.weight.to_bits()
                },
                enabled: d.enabled,
            })
            .collect();
        dimensions.sort_by(|a, b| a.id.cmp(b.id).then_with(|| a.label.cmp(b.label)));

        let mut rules: Vec<CanonicalRule<'_>> = self
            .rules
            .iter()
            .map(|r| CanonicalRule {
                id: r.id.trim(),
                title: r.title.trim(),
                description: r.description.trim(),
                severity_hint: r.severity_hint.trim(),
                enabled: r.enabled,
            })
            .collect();
        rules.sort_by(|a, b| a.id.cmp(b.id).then_with(|| a.title.cmp(b.title)));

        let mut exemptions: Vec<CanonicalExemption<'_>> = self
            .exemptions
            .iter()
            .map(|e| CanonicalExemption {
                id: e.id.trim(),
                label: e.label.trim(),
                description: e.description.trim(),
                keywords: sort_trimmed(&e.keywords),
                enabled: e.enabled,
            })
            .collect();
        exemptions.sort_by(|a, b| a.id.cmp(b.id).then_with(|| a.label.cmp(b.label)));

        let canonical = CanonicalProfile {
            fid: self.fid,
            fname: self.fname.trim(),
            forum_summary: self.forum_summary.trim(),
            dimensions,
            rules,
            exemptions,
            llm_prompt_extra: self.llm_prompt_extra.trim(),
            enabled_pack_ids: sort_trimmed(&self.enabled_pack_ids),
            disabled_pack_ids: sort_trimmed(&self.disabled_pack_ids),
            enabled: self.enabled,
        };
        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        let digest = sha256_bytes(&bytes);
        let mut out = String::with_capacity(16);
        for b in &digest[..8] {
            use std::fmt::Write;
            let _ = write!(out, "{b:02x}");
        }
        out
    }
}

/// 历史分析引用的单条可溯源证据
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HistoryAnalysisEvidence {
    pub fid: i64,
    pub fname: String,
    pub tid: i64,
    pub pid: Option<i64>,
    pub snippet: String,
    pub matched_terms: Vec<String>,
    pub created_at: i64,
}

/// 单个分析维度的得分与命中概览
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DimensionScoreItem {
    pub dimension_id: String,
    pub label: String,
    pub score: f64,
    pub hit_count: u32,
    pub hint_level: AnalysisHintLevel,
    #[serde(default)]
    pub matched_keywords: Vec<String>,
}

/// 查成分中命中的贴吧黑话或本吧专属词条解释（零模型消耗）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MatchedSlangNote {
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub pack_id: Option<String>,
    #[serde(default)]
    pub scope: crate::rules::LoreScope,
}

/// 针对某用户在某贴吧画像下的历史发言分析结果
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HistoryAnalysisResult {
    pub portrait: String,
    pub fid: i64,
    pub fname: String,
    pub profile_hash: String,
    pub layer: HistoryAnalysisLayer,
    pub overall_hint: AnalysisHintLevel,
    pub summary: String,
    #[serde(default)]
    pub dimension_scores: Vec<DimensionScoreItem>,
    #[serde(default)]
    pub evidences: Vec<HistoryAnalysisEvidence>,
    #[serde(default)]
    pub exempted_notes: Vec<String>,
    #[serde(default)]
    pub matched_slang_notes: Vec<MatchedSlangNote>,
    pub sampled_posts: u32,
    pub cached: bool,
    pub analyzed_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// 通过大模型或规则辅助生成的画像草稿预览（未确认前不自动覆盖正式配置）
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DraftProfilePreview {
    pub fid: i64,
    pub fname: String,
    pub draft: ForumAnalysisProfile,
    pub rationale: String,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub generated_at: DateTime<Utc>,
}

/// 纯 Rust FIPS 180-4 SHA-256（避免向 `tieba-prime-domain` 引入额外依赖）
fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut buf = Vec::with_capacity(data.len() + 72);
    buf.extend_from_slice(data);
    buf.push(0x80);
    while (buf.len() % 64) != 56 {
        buf.push(0);
    }
    buf.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in buf.as_chunks::<64>().0 {
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn sha256_matches_fips_vectors() {
        assert_eq!(
            to_hex(&sha256_bytes(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            to_hex(&sha256_bytes(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            to_hex(&sha256_bytes(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn empty_profile_is_neutral_and_hash_tracks_changes() {
        let mut p1 = ForumAnalysisProfile::empty(1001, " 测试吧 ");
        assert_eq!(p1.fname, "测试吧");
        assert!(!p1.enabled);
        assert!(p1.dimensions.is_empty());
        assert!(p1.rules.is_empty());
        assert!(p1.exemptions.is_empty());
        assert!(p1.forum_summary.is_empty());
        assert!(p1.llm_prompt_extra.is_empty());

        let h1 = p1.compute_hash();
        assert_eq!(h1.len(), 16);
        assert!(h1.chars().all(|c| c.is_ascii_hexdigit()));

        // updated_at 与 version 不影响内容指纹
        p1.version += 1;
        p1.updated_at = Utc::now() + chrono::Duration::hours(2);
        assert_eq!(p1.compute_hash(), h1);

        // 内容变更必然使指纹失效
        p1.dimensions.push(AnalysisDimension {
            id: "d1".into(),
            label: "广告引流".into(),
            description: "识别联系方式".into(),
            keywords: vec!["vx".into(), "私聊".into()],
            weight: 1.0,
            enabled: true,
        });
        let h2 = p1.compute_hash();
        assert_ne!(h1, h2);

        // 关键词顺序归一化后指纹一致
        let mut p2 = p1.clone();
        p2.dimensions[0].keywords.reverse();
        assert_eq!(p2.compute_hash(), h2);
    }
}
