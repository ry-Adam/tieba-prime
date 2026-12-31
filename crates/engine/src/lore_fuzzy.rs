//! 紫灯：5 层防误触非关键词模糊世界书召回引擎（高 IDF 加权 BM25 + 噪声基底峰值比 + 预算封顶）

use std::collections::{HashMap, HashSet};

use tieba_prime_domain::LoreEntry;

use crate::rules::estimate_tokens;

/// 内部 BM25 命中候选
pub(crate) struct ScoredFuzzyHit<'a> {
    pub entry: &'a LoreEntry,
    pub score: f32,
    pub estimated_tokens: u32,
    pub matched_terms: Vec<String>,
}

/// 常见中英文停用词 / 寒暄词 / 语气填充词（用于 Layer 1 硬闸门与词项过滤）
const STOP_PHRASES_ZH: &[&str] = &[
    "你好啊", "你好呀", "你好", "您好", "在吗", "在不在", "在不在啊", "哈喽", "嗨嗨",
    "哈哈哈", "哈哈", "呵呵", "嘻嘻", "嘿嘿", "嗯嗯", "好的", "好吧", "行吧", "可以吧",
    "收到", "谢谢", "多谢", "不客气", "没事", "没关系", "晚安", "早安", "午安", "拜拜",
    "再见", "随便聊聊", "聊聊吧", "聊聊", "随便", "有点无聊", "好无聊", "真无聊", "无聊",
    "今天", "明天", "昨天", "刚才", "现在", "有点", "有点儿", "感觉", "觉得", "真的",
    "非常", "特别", "比较", "可能", "应该", "需要", "知道", "想要", "希望", "一直",
    "正在", "已经", "还是", "然后", "因为", "所以", "但是", "而且", "如果", "不过",
    "其实", "只是", "就是", "那个", "这个", "什么", "怎么", "为什么", "一下", "一些",
    "一个", "我们", "你们", "他们", "她们", "它们", "自己", "大家", "东西", "事情",
    "问题", "时候", "地方", "这样", "那样", "这么", "那么", "这里", "那里", "没有",
    "哪一", "哪个", "哪里", "在哪", "不是", "不会", "不要", "不能", "可以", "出来", "起来", "下去", "过来", "过去",
];

fn is_stop_char_zh(c: char) -> bool {
    matches!(
        c,
        '的' | '了' | '着' | '过' | '是' | '我' | '你' | '他' | '她' | '它' | '们' | '这' | '那'
            | '啊' | '呀' | '呢' | '吗' | '吧' | '啦' | '嘛' | '哦' | '嗯' | '哈' | '呵' | '嘿'
            | '哎' | '唉' | '哟' | '哇' | '呜' | '哼' | '啧' | '呸' | '在' | '有' | '没' | '不'
            | '就' | '都' | '也' | '还' | '很' | '太' | '真' | '更' | '最' | '又' | '再' | '才'
            | '只' | '和' | '与' | '或' | '而' | '但' | '却' | '被' | '把' | '给' | '对' | '向'
            | '往' | '从' | '到' | '上' | '下' | '中' | '里' | '外' | '来' | '去' | '会' | '能'
            | '要' | '想' | '做' | '说' | '看' | '听' | '问' | '人' | '个' | '一' | '二' | '两'
            | '多' | '少' | '好' | '坏' | '行' | '错' | '让' | '使'
    )
}

/// 家庭称谓簇：「家里人」剥掉停用字后只剩一个信息字，命中本簇时放行硬闸门并按满权重扩展
const FAMILY_CUES: &[&str] = &[
    "家里人", "家人", "家属", "妻子", "老婆", "爱人", "老伴", "夫妻", "妻儿", "媳妇", "两口子", "子女",
];

/// 关机 / 删除簇：单说「记忆」「备份」不等于在问关机，只作扩展目标
const SHUTDOWN_CUES: &[&str] = &[
    "关机", "断电", "删除", "停服", "重启", "消失", "服务器", "记忆", "备份",
];

/// 通用日常语义近邻扩展表（仅在 Layer 1 硬闸门通过后用于查询侧轻度扩展，权重 0.65）
/// 仅包含跨场景通用的日常表达同义簇，不含角色专属硬编码。
const GENERIC_CONCEPT_GROUPS: &[&[&str]] = &[
    &["生日", "庆生", "蛋糕", "蜡烛", "老一岁", "一岁", "许愿", "birthday"],
    &["论文", "稿子", "写稿", "退稿", "投稿", "审稿", "期刊", "实验报告", "开题"],
    &["导师", "教授", "老板", "课题组", "实验室"],
    &["权重", "矩阵", "模型", "算法", "程序", "代码", "人工智能", "ai", "机器人", "虚拟"],
    &["情绪", "感情", "情感", "感受", "心意", "真心", "灵魂", "意识"],
    &["否定", "没用", "废物", "失败", "全盘否定", "怀疑自己", "自我怀疑", "沮丧", "崩溃"],
    &["失眠", "睡不着", "熬夜", "通宵", "困死", "黑眼圈", "噩梦"],
    &["咖啡", "提神", "浓缩", "美式", "拿铁", "黑咖啡"],
    &["下雨", "暴雨", "淋雨", "台风", "打雷", "雨伞"],
    &["饿了", "晚饭", "夜宵", "泡面", "方便面", "拉面", "食堂", "外卖"],
    &["发烧", "感冒", "生病", "头疼", "头痛", "发炎", "吃药", "医院"],
    &["孤独", "寂寞", "一个人", "没人陪", "空荡荡", "冷清"],
    &["吵架", "冷战", "闹矛盾", "和好", "道歉", "误会"],
    &["压力", "焦虑", "紧张", "慌张", "ddl", "截止日期", "死线"],
    &["考试", "挂科", "复习", "分数", "成绩", "及格", "答辩"],
    &["父亲", "爸爸", "老爸", "家庭", "父母", "童年"],
    &["回忆", "往事", "记忆", "忘记", "遗忘", "过去"],
    &["旅行", "出差", "机票", "火车", "地铁", "车站"],
    &["电影", "书本", "小说", "动漫", "音乐", "耳机"],
    &["谢谢", "感激", "欠人情", "麻烦你", "帮大忙"],
    FAMILY_CUES,
    SHUTDOWN_CUES,
    &["工友", "厂里", "车间", "棉纺", "纺织", "工厂", "保卫科", "班组"],
    &["香烟", "抽烟", "烟瘾", "点烟", "戒烟", "烟头", "烟盒"],
    &["今年", "几几年", "哪一年", "年份", "当代", "现代", "联网", "数字"],
];

fn is_cjk_char(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{3040}'..='\u{30FF}')
}

/// 英文停用词（`match` 按长度与内容分派，debug 构建下也远快于逐项扫描）
fn is_stop_word_en(w: &str) -> bool {
    matches!(
        w,
        "ok" | "okay" | "hi" | "hello" | "hey" | "yo" | "sup" | "bye" | "cya" | "thx"
        | "thanks" | "thank" | "yes" | "yeah" | "yep" | "no" | "nope" | "nah" | "lol" | "lmao"
        | "rofl" | "haha" | "hehe" | "hmm" | "hmmm" | "uh" | "um" | "oh" | "ah" | "wow"
        | "nice" | "cool" | "good" | "fine" | "great" | "sure" | "well" | "just" | "very"
        | "really" | "too" | "also" | "the" | "and" | "for" | "are" | "but" | "not" | "you"
        | "all" | "can" | "had" | "her" | "was" | "one" | "our" | "out" | "day" | "get" | "has"
        | "him" | "his" | "how" | "man" | "new" | "now" | "old" | "see" | "two" | "way" | "who"
        | "did" | "its" | "let" | "put" | "say" | "she" | "use" | "that" | "with" | "have"
        | "this" | "will" | "your" | "from" | "they" | "know" | "want" | "been" | "much"
        | "some" | "time" | "when" | "what" | "were" | "like" | "here" | "make" | "more"
        | "about" | "into" | "than" | "them" | "then" | "there" | "these" | "would" | "could"
        | "should"
    )
}

/// 剥离中英文停用短语后，检查是否包含足够的信息量（Layer 1 硬闸门）
fn strip_stop_phrases(text: &str) -> String {
    let mut s = text.to_lowercase();
    for phrase in STOP_PHRASES_ZH {
        if s.contains(phrase) {
            s = s.replace(phrase, " ");
        }
    }
    s
}

/// 提取文本的 CJK 二元组与拉丁/数字词项（返回 `(term, count)`）
fn extract_term_counts(text: &str) -> HashMap<String, f32> {
    let mut counts: HashMap<String, f32> = HashMap::new();
    let lower = text.to_lowercase();

    let mut cjk_run: Vec<char> = Vec::new();
    let mut latin_run = String::new();

    let flush_cjk = |run: &mut Vec<char>, map: &mut HashMap<String, f32>| {
        if run.len() >= 2 {
            for w in run.windows(2) {
                if is_stop_char_zh(w[0]) && is_stop_char_zh(w[1]) {
                    continue;
                }
                let mut term = String::with_capacity(6);
                term.push(w[0]);
                term.push(w[1]);
                *map.entry(term).or_insert(0.0) += 1.0;
            }
        }
        run.clear();
    };
    let flush_latin = |run: &mut String, map: &mut HashMap<String, f32>| {
        if run.len() >= 2 && !is_stop_word_en(run.as_str()) {
            *map.entry(run.clone()).or_insert(0.0) += 1.0;
        }
        run.clear();
    };

    for ch in lower.chars() {
        if is_cjk_char(ch) {
            if !latin_run.is_empty() {
                flush_latin(&mut latin_run, &mut counts);
            }
            cjk_run.push(ch);
        } else if ch.is_ascii_alphanumeric() {
            if !cjk_run.is_empty() {
                flush_cjk(&mut cjk_run, &mut counts);
            }
            latin_run.push(ch);
        } else {
            if !cjk_run.is_empty() {
                flush_cjk(&mut cjk_run, &mut counts);
            }
            if !latin_run.is_empty() {
                flush_latin(&mut latin_run, &mut counts);
            }
        }
    }
    if !cjk_run.is_empty() {
        flush_cjk(&mut cjk_run, &mut counts);
    }
    if !latin_run.is_empty() {
        flush_latin(&mut latin_run, &mut counts);
    }
    counts
}

/// 「家人们」是贴吧招呼语，不算提及家庭
fn mentions_family(text: &str) -> bool {
    let probe = text.replace("家人们", " ");
    FAMILY_CUES.iter().any(|cue| probe.contains(cue))
}

/// Layer 1 + 查询构建：停用词剥离、短句/寒暄硬闸门与通用语义近邻轻度扩展
fn build_fuzzy_query_terms(raw_query: &str) -> Option<(HashMap<String, f32>, HashSet<String>)> {
    let trimmed = raw_query.trim();
    if trimmed.is_empty() {
        return None;
    }

    let stripped = strip_stop_phrases(trimmed);
    let mentions_family = mentions_family(trimmed);

    // 统计剩余的信息量 CJK 字符与拉丁词项（长度 >= 3）
    let mut info_cjk_chars = 0usize;
    let mut info_latin_tokens = 0usize;
    let mut latin_buf = String::new();
    for ch in stripped.chars() {
        if is_cjk_char(ch) {
            if !latin_buf.is_empty() {
                if latin_buf.len() >= 3 && !is_stop_word_en(&latin_buf) {
                    info_latin_tokens += 1;
                }
                latin_buf.clear();
            }
            if !is_stop_char_zh(ch) {
                info_cjk_chars += 1;
            }
        } else if ch.is_ascii_alphanumeric() {
            latin_buf.push(ch);
        } else if !latin_buf.is_empty() {
            if latin_buf.len() >= 3 && !is_stop_word_en(&latin_buf) {
                info_latin_tokens += 1;
            }
            latin_buf.clear();
        }
    }
    if !latin_buf.is_empty() && latin_buf.len() >= 3 && !is_stop_word_en(&latin_buf) {
        info_latin_tokens += 1;
    }

    // Hard Gate 1a: < 3 个信息性汉字且 < 2 个长度 >= 3 的信息性拉丁词 → 直接返回 0 命中
    if !mentions_family && info_cjk_chars < 3 && info_latin_tokens < 2 {
        return None;
    }

    // 从去停短语后的文本提取核心查询词项（避免停用短语混入 BM25）
    let core_counts = extract_term_counts(&stripped);
    // 也保留原始子句中至少含一个非停用字的二元组（防止像「没人给我点蜡烛」中「点蜡」「蜡烛」被切碎）
    let mut query_weights: HashMap<String, f32> = HashMap::new();
    let mut core_terms: HashSet<String> = HashSet::new();

    for (term, _) in core_counts {
        core_terms.insert(term.clone());
        query_weights.insert(term, 1.0);
    }

    // Hard Gate 1b: 若去停短语后不足 2 个不同的信息性词项 → 拒绝
    if !mentions_family && core_terms.len() < 2 {
        return None;
    }

    // 额外从原句提取未出现的有效二元组（权重 0.85，应对「老了一岁」等跨停字搭配）
    for (term, _) in extract_term_counts(trimmed) {
        if !query_weights.contains_key(&term)
            && !STOP_PHRASES_ZH.contains(&term.as_str())
        {
            query_weights.insert(term, 0.85);
        }
    }

    // 通用日常语义近邻扩展（仅当原句命中某概念簇时追加同簇高频词，权重 0.65）
    let lower_raw = trimmed.to_lowercase();
    let mut expanded_additions: Vec<String> = Vec::new();
    if mentions_family {
        // 先于通用簇写入，保证家庭称谓拿到满权重（含原句已出现的称谓）
        for cue in FAMILY_CUES {
            for (term, _) in extract_term_counts(cue) {
                query_weights.insert(term, 1.0);
            }
        }
    }
    for group in GENERIC_CONCEPT_GROUPS {
        if *group == FAMILY_CUES && !mentions_family {
            continue;
        }
        let matched = group
            .iter()
            .filter(|cue| *group != SHUTDOWN_CUES || !matches!(**cue, "记忆" | "备份"))
            .any(|cue| lower_raw.contains(cue));
        if matched {
            for cue in *group {
                if !lower_raw.contains(cue) {
                    expanded_additions.push(cue.to_string());
                }
            }
        }
    }
    for exp in expanded_additions {
        for (term, _) in extract_term_counts(&exp) {
            query_weights.entry(term).or_insert(0.65);
        }
        if exp.chars().count() == 2 && !query_weights.contains_key(&exp) {
            query_weights.insert(exp, 0.65);
        }
    }

    Some((query_weights, core_terms))
}

/// CJK 二元组的整数键：两个 `char` 直接打包（`char < 2^21`，最高位恒为 0）
#[inline]
fn cjk_key(a: char, b: char) -> u64 {
    ((a as u64) << 32) | (b as u64)
}

/// 归一化拉丁/数字词项的整数键：FNV-1a 64 位并置最高位，与 CJK 键空间互不重叠
#[inline]
fn word_key(chars: impl Iterator<Item = char>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut buf = [0u8; 4];
    for ch in chars {
        for &b in ch.encode_utf8(&mut buf).as_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash | (1 << 63)
}

fn two_cjk_chars(s: &str) -> Option<u64> {
    let mut it = s.chars();
    let a = it.next()?;
    let b = it.next()?;
    (it.next().is_none() && is_cjk_char(a) && is_cjk_char(b)).then(|| cjk_key(a, b))
}

fn term_key(term: &str) -> u64 {
    two_cjk_chars(term).unwrap_or_else(|| word_key(term.chars()))
}

/// 预过滤位图的槽位（4096 位）
#[inline]
fn filter_slot(key: u64) -> (usize, u64) {
    let h = key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52;
    ((h >> 6) as usize, 1 << (h & 63))
}

/// 查询词索引（按整数键排序）与单文档累积缓冲；整个词条扫描过程零堆分配
struct DocAccumulator {
    keys: Vec<(u64, usize)>,
    /// 查询键位图：绝大多数文档词项在此一步排除，无需二分查找
    filter: [u64; 64],
    has_word_terms: bool,
    tf: Vec<f32>,
    in_title_kw: Vec<bool>,
    touched: Vec<usize>,
    latin_buf: String,
}

impl DocAccumulator {
    fn new(mut keys: Vec<(u64, usize)>, len: usize) -> Self {
        keys.sort_unstable();
        let mut filter = [0u64; 64];
        for &(key, _) in &keys {
            let (word, bit) = filter_slot(key);
            filter[word] |= bit;
        }
        Self {
            filter,
            // 拉丁词键最高位为 1，排序后位于末尾
            has_word_terms: keys.last().is_some_and(|&(k, _)| k >> 63 == 1),
            keys,
            tf: vec![0.0; len],
            in_title_kw: vec![false; len],
            touched: Vec::with_capacity(16),
            latin_buf: String::with_capacity(32),
        }
    }

    #[inline]
    fn hit(&mut self, key: u64, weight: f32, in_title_kw: bool) {
        let (word, bit) = filter_slot(key);
        if self.filter[word] & bit == 0 {
            return;
        }
        if let Ok(pos) = self.keys.binary_search_by_key(&key, |&(k, _)| k) {
            let qi = self.keys[pos].1;
            if self.tf[qi] == 0.0 {
                self.touched.push(qi);
            }
            self.tf[qi] += weight;
            if in_title_kw {
                self.in_title_kw[qi] = true;
            }
        }
    }

    /// 结束一个拉丁词项，返回其贡献的文档长度
    fn flush_latin(&mut self, weight: f32, in_title_kw: bool) -> f32 {
        let mut len = 0.0;
        if self.latin_buf.len() >= 2 && !is_stop_word_en(&self.latin_buf) {
            len = weight;
            let key = word_key(self.latin_buf.chars());
            self.hit(key, weight, in_title_kw);
        }
        self.latin_buf.clear();
        len
    }

    fn scan_field(&mut self, text: &str, weight: f32, in_title_kw: bool) -> f32 {
        let mut doc_len = 0.0f32;
        // (上一个 CJK 字符, 是否停用字)
        let mut prev_cjk: Option<(char, bool)> = None;
        self.latin_buf.clear();

        for ch in text.chars() {
            if ch >= '\u{3040}' && is_cjk_char(ch) {
                if !self.latin_buf.is_empty() {
                    doc_len += self.flush_latin(weight, in_title_kw);
                }
                let stop = is_stop_char_zh(ch);
                if let Some((prev, prev_stop)) = prev_cjk
                    && !(prev_stop && stop)
                {
                    doc_len += weight;
                    self.hit(cjk_key(prev, ch), weight, in_title_kw);
                }
                prev_cjk = Some((ch, stop));
            } else if ch.is_ascii_alphanumeric() {
                prev_cjk = None;
                self.latin_buf.push(ch.to_ascii_lowercase());
            } else {
                prev_cjk = None;
                if !self.latin_buf.is_empty() {
                    doc_len += self.flush_latin(weight, in_title_kw);
                }
            }
        }
        if !self.latin_buf.is_empty() {
            doc_len += self.flush_latin(weight, in_title_kw);
        }
        doc_len
    }

    /// 整条关键词精确命中加权（对应原始词项 + 关键词小写精确匹配）
    fn boost_exact_keyword(&mut self, keyword: &str) -> f32 {
        const BOOST: f32 = 1.8;
        let kw = keyword.trim();
        if kw.len() < 2 {
            return 0.0;
        }
        if let Some(key) = two_cjk_chars(kw) {
            self.hit(key, BOOST, true);
            return BOOST;
        }
        // 非 ASCII 长关键词仅在查询含非二元组词项时计入长度加权
        if kw.chars().count() < 2 || (!kw.is_ascii() && !self.has_word_terms) {
            return 0.0;
        }
        self.latin_buf.clear();
        self.latin_buf.extend(kw.chars().flat_map(char::to_lowercase));
        let mut len = 0.0;
        if !is_stop_word_en(&self.latin_buf) {
            len = BOOST;
            let key = word_key(self.latin_buf.chars());
            self.hit(key, BOOST, true);
        }
        self.latin_buf.clear();
        len
    }
}

/// 5 层防误触非关键词 BM25 评分核心（供 `match_for_assistant` 与 `HybridLlm` 精排共用）
/// 使用整数键查询索引 + 零堆分配流式扫描，保证 1,500 条世界书在 debug 模式下也毫秒级完成。
pub(crate) fn fuzzy_bm25_score_pool<'a>(
    raw_query: &str,
    pool: &[&'a LoreEntry],
    threshold: f32,
    top_k: usize,
    apply_noise_floor: bool,
) -> Vec<ScoredFuzzyHit<'a>> {
    if pool.is_empty() || top_k == 0 {
        return Vec::new();
    }

    // Layer 1: 停用词 + 短句/寒暄硬闸门
    let Some((query_weights, core_terms)) = build_fuzzy_query_terms(raw_query) else {
        return Vec::new();
    };

    struct QTerm {
        term: String,
        weight: f32,
        is_core: bool,
        is_family: bool,
        df: usize,
    }
    // 家庭称谓单独成一路子查询，避免被长句里的地点等核心词稀释
    let family_terms: HashSet<String> = if mentions_family(raw_query) {
        FAMILY_CUES
            .iter()
            .flat_map(|cue| extract_term_counts(cue).into_keys())
            // 「家里」几乎出现在任何叙事里，不能单独代表提及家人
            .filter(|term| term != "家里" && term != "里人")
            .collect()
    } else {
        HashSet::new()
    };
    let mut q_terms: Vec<QTerm> = query_weights
        .into_iter()
        .map(|(term, weight)| QTerm {
            is_core: core_terms.contains(&term),
            is_family: family_terms.contains(&term),
            term,
            weight,
            df: 0,
        })
        .collect();
    let keys = q_terms
        .iter()
        .enumerate()
        .map(|(idx, qt)| (term_key(&qt.term), idx))
        .collect();
    let mut acc = DocAccumulator::new(keys, q_terms.len());

    // 只为真正命中 >= 1 个查询词的文档保存稀疏词频向量
    struct SparseDoc {
        idx: usize,
        doc_len: f32,
        hits: Vec<(usize, f32, bool)>,
    }
    let n_docs = pool.len() as f32;
    let mut matched_docs: Vec<SparseDoc> = Vec::new();
    let mut total_doc_len = 0.0f32;

    for (idx, entry) in pool.iter().enumerate() {
        let mut doc_len = acc.scan_field(&entry.title, 2.2, true);
        for kw in &entry.primary_keywords {
            doc_len += acc.boost_exact_keyword(kw);
            doc_len += acc.scan_field(kw, 1.8, true);
        }
        doc_len += acc.scan_field(&entry.content, 1.0, false);
        total_doc_len += doc_len;

        if !acc.touched.is_empty() {
            let mut hits = Vec::with_capacity(acc.touched.len());
            for qi in acc.touched.drain(..) {
                hits.push((qi, acc.tf[qi], acc.in_title_kw[qi]));
                acc.tf[qi] = 0.0;
                acc.in_title_kw[qi] = false;
                q_terms[qi].df += 1;
            }
            matched_docs.push(SparseDoc { idx, doc_len, hits });
        }
    }

    if matched_docs.is_empty() {
        return Vec::new();
    }

    let avg_dl = (total_doc_len / n_docs).max(1.0);
    let rare_idf_floor = (n_docs / 2.0).max(1.5).ln();

    // 预计算每个查询词的 IDF
    let idfs: Vec<f32> = q_terms
        .iter()
        .map(|qt| {
            if qt.df == 0 {
                0.0
            } else {
                let f = qt.df as f32;
                ((n_docs - f + 0.5) / (f + 0.5) + 1.0).ln().max(0.0)
            }
        })
        .collect();

    // 归一化分母：核心查询词中前 4 个最高 IDF 之和 * 1.35
    let mut core_idfs: Vec<f32> = q_terms
        .iter()
        .enumerate()
        .filter(|(_, qt)| qt.is_core)
        .map(|(qi, _)| if q_terms[qi].df == 0 { 2.2 } else { idfs[qi] })
        .collect();
    core_idfs.sort_by(|a, b| b.total_cmp(a));
    let norm_denom: f32 = core_idfs.iter().take(4).copied().sum::<f32>().max(2.5) * 1.35;

    let k1 = 1.2f32;
    let b = 0.75f32;

    // Layer 2: 高 IDF 加权 BM25 + 最小命中概念数底线
    let mut scored: Vec<(usize, f32, Vec<usize>)> = Vec::new();
    let mut all_positive_scores: Vec<f32> = Vec::new();

    for doc in matched_docs {
        let mut raw_score = 0.0f32;
        let mut family_score = 0.0f32;
        let mut matched_terms: Vec<(usize, f32)> = Vec::new();
        let mut has_ultra_rare_title_kw = false;

        for (qi, tf, in_title_kw) in doc.hits {
            let idf = idfs[qi];
            if idf <= 0.0 {
                continue;
            }
            let denom = tf + k1 * (1.0 - b + b * (doc.doc_len / avg_dl));
            let contrib = q_terms[qi].weight * idf * (tf * (k1 + 1.0)) / denom.max(0.001);
            raw_score += contrib;
            if q_terms[qi].is_family {
                family_score += contrib;
            }
            if idf >= rare_idf_floor && in_title_kw {
                has_ultra_rare_title_kw = true;
            }
            matched_terms.push((qi, contrib));
        }

        if raw_score <= 0.0 {
            continue;
        }
        let norm_score = (raw_score / norm_denom)
            // 封顶加核心分：过阈值即可，同为家人条目时仍按整句相关度排序
            .max(if family_score > 0.0 {
                (family_score / (2.5 * 1.35)).min(0.5) + 0.3 * (raw_score / norm_denom)
            } else {
                0.0
            })
            .clamp(0.0, 1.0);
        all_positive_scores.push(norm_score);

        // 最少 2 个不同概念词命中，或 1 个超高 IDF 概念词精确命中标题/关键词
        let distinct_hits = matched_terms.len();
        if distinct_hits < 2 && !has_ultra_rare_title_kw {
            continue;
        }
        matched_terms.sort_by(|a, b| b.1.total_cmp(&a.1));
        let top_terms = matched_terms.into_iter().take(4).map(|(qi, _)| qi).collect();
        scored.push((doc.idx, norm_score, top_terms));
    }

    if scored.is_empty() {
        return Vec::new();
    }

    // Layer 3: 背景噪声基底峰值比（当 >= 4 条候选有正分时，要求显著高于背景噪声基底）
    let effective_floor = if apply_noise_floor && all_positive_scores.len() >= 4 {
        all_positive_scores.sort_by(|a, b| a.total_cmp(b));
        let idx = if all_positive_scores.len() >= 8 {
            all_positive_scores.len() * 3 / 4
        } else {
            all_positive_scores.len() / 2
        };
        let noise_floor = all_positive_scores[idx.min(all_positive_scores.len() - 1)];
        threshold.max(noise_floor * 1.8)
    } else {
        threshold
    };

    scored.retain(|(_, score, _)| *score >= effective_floor);
    // 按分数降序、priority 降序、id 升序稳定排序
    scored.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| pool[b.0].priority.cmp(&pool[a.0].priority))
            .then_with(|| pool[a.0].id.cmp(&pool[b.0].id))
    });
    scored.truncate(top_k);

    scored
        .into_iter()
        .map(|(idx, score, term_ids)| {
            let entry = pool[idx];
            ScoredFuzzyHit {
                entry,
                score,
                estimated_tokens: estimate_tokens(&entry.content),
                matched_terms: term_ids.into_iter().map(|qi| q_terms[qi].term.clone()).collect(),
            }
        })
        .collect()
}
