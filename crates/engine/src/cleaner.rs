//! 文本归一化与可配置前置/后置文本清洗管线

use tieba_prime_domain::{TextCleaner, TextCleanerStage};
use unicode_normalization::UnicodeNormalization;

use crate::safe_regex::{clamp_rule_input, user_regex_replace_all};

/// 零外部依赖繁体转简体常用映射表（严格按 Unicode 码点升序排列，二分查找）
const TRAD_TO_SIMP: &[(char, char)] = &[
    ('丟', '丢'), ('亂', '乱'), ('亞', '亚'), ('來', '来'), ('係', '系'), ('倉', '仓'), ('個', '个'), ('們', '们'),
    ('倫', '伦'), ('偽', '伪'), ('備', '备'), ('傭', '佣'), ('傳', '传'), ('傷', '伤'), ('僅', '仅'), ('價', '价'),
    ('儀', '仪'), ('億', '亿'), ('優', '优'), ('儲', '储'), ('兌', '兑'), ('內', '内'), ('兩', '两'), ('冊', '册'),
    ('別', '别'), ('刪', '删'), ('則', '则'), ('剛', '刚'), ('創', '创'), ('劇', '剧'), ('劑', '剂'), ('動', '动'),
    ('務', '务'), ('勞', '劳'), ('勢', '势'), ('勸', '劝'), ('匯', '汇'), ('區', '区'), ('協', '协'), ('厭', '厌'),
    ('參', '参'), ('吳', '吴'), ('員', '员'), ('問', '问'), ('啟', '启'), ('喪', '丧'), ('單', '单'), ('嚴', '严'),
    ('國', '国'), ('圍', '围'), ('園', '园'), ('圓', '圆'), ('圖', '图'), ('團', '团'), ('報', '报'), ('場', '场'),
    ('塊', '块'), ('壇', '坛'), ('壓', '压'), ('壘', '垒'), ('壞', '坏'), ('夠', '够'), ('奪', '夺'), ('娛', '娱'),
    ('婦', '妇'), ('媽', '妈'), ('學', '学'), ('實', '实'), ('寧', '宁'), ('審', '审'), ('寬', '宽'), ('寵', '宠'),
    ('寶', '宝'), ('將', '将'), ('專', '专'), ('對', '对'), ('導', '导'), ('屆', '届'), ('層', '层'), ('屬', '属'),
    ('師', '师'), ('帳', '账'), ('帶', '带'), ('幣', '币'), ('幫', '帮'), ('幹', '干'), ('幾', '几'), ('庫', '库'),
    ('廠', '厂'), ('廢', '废'), ('廣', '广'), ('廳', '厅'), ('張', '张'), ('強', '强'), ('彈', '弹'), ('彙', '汇'),
    ('後', '后'), ('徑', '径'), ('從', '从'), ('復', '复'), ('徹', '彻'), ('悶', '闷'), ('惡', '恶'), ('愛', '爱'),
    ('態', '态'), ('憑', '凭'), ('應', '应'), ('戀', '恋'), ('戰', '战'), ('戲', '戏'), ('戶', '户'), ('掃', '扫'),
    ('掛', '挂'), ('採', '采'), ('換', '换'), ('損', '损'), ('搶', '抢'), ('擁', '拥'), ('擇', '择'), ('擊', '击'),
    ('擔', '担'), ('擬', '拟'), ('數', '数'), ('斂', '敛'), ('斷', '断'), ('時', '时'), ('暢', '畅'), ('暫', '暂'),
    ('書', '书'), ('會', '会'), ('東', '东'), ('條', '条'), ('業', '业'), ('極', '极'), ('構', '构'), ('樂', '乐'),
    ('標', '标'), ('機', '机'), ('權', '权'), ('歡', '欢'), ('歲', '岁'), ('歷', '历'), ('歸', '归'), ('殘', '残'),
    ('殺', '杀'), ('毀', '毁'), ('氣', '气'), ('沒', '没'), ('涼', '凉'), ('減', '减'), ('測', '测'), ('湧', '涌'),
    ('準', '准'), ('溫', '温'), ('滿', '满'), ('潛', '潜'), ('潤', '润'), ('灣', '湾'), ('為', '为'), ('無', '无'),
    ('熱', '热'), ('燈', '灯'), ('燒', '烧'), ('營', '营'), ('爛', '烂'), ('爭', '争'), ('爾', '尔'), ('獎', '奖'),
    ('獨', '独'), ('現', '现'), ('環', '环'), ('產', '产'), ('畫', '画'), ('異', '异'), ('當', '当'), ('發', '发'),
    ('盜', '盗'), ('盡', '尽'), ('監', '监'), ('盤', '盘'), ('眾', '众'), ('確', '确'), ('碼', '码'), ('禍', '祸'),
    ('禮', '礼'), ('種', '种'), ('稱', '称'), ('穢', '秽'), ('穩', '稳'), ('窩', '窝'), ('窮', '穷'), ('競', '竞'),
    ('筆', '笔'), ('節', '节'), ('簡', '简'), ('簽', '签'), ('約', '约'), ('紅', '红'), ('純', '纯'), ('級', '级'),
    ('細', '细'), ('紹', '绍'), ('終', '终'), ('組', '组'), ('結', '结'), ('絡', '络'), ('給', '给'), ('統', '统'),
    ('絲', '丝'), ('綁', '绑'), ('經', '经'), ('維', '维'), ('網', '网'), ('緊', '紧'), ('線', '线'), ('編', '编'),
    ('練', '练'), ('縣', '县'), ('縮', '缩'), ('總', '总'), ('繫', '系'), ('繳', '缴'), ('罵', '骂'), ('義', '义'),
    ('習', '习'), ('聯', '联'), ('聲', '声'), ('職', '职'), ('聽', '听'), ('腦', '脑'), ('腳', '脚'), ('臨', '临'),
    ('臺', '台'), ('與', '与'), ('興', '兴'), ('舉', '举'), ('莊', '庄'), ('華', '华'), ('萬', '万'), ('葉', '叶'),
    ('藝', '艺'), ('藥', '药'), ('蘭', '兰'), ('處', '处'), ('虛', '虚'), ('號', '号'), ('虧', '亏'), ('衛', '卫'),
    ('裏', '里'), ('補', '补'), ('裝', '装'), ('製', '制'), ('複', '复'), ('見', '见'), ('規', '规'), ('視', '视'),
    ('親', '亲'), ('覺', '觉'), ('覽', '览'), ('觀', '观'), ('訊', '讯'), ('討', '讨'), ('記', '记'), ('設', '设'),
    ('許', '许'), ('訴', '诉'), ('診', '诊'), ('註', '注'), ('評', '评'), ('詞', '词'), ('詢', '询'), ('試', '试'),
    ('話', '话'), ('該', '该'), ('詳', '详'), ('認', '认'), ('語', '语'), ('誤', '误'), ('說', '说'), ('課', '课'),
    ('調', '调'), ('談', '谈'), ('請', '请'), ('論', '论'), ('諮', '咨'), ('證', '证'), ('識', '识'), ('譯', '译'),
    ('議', '议'), ('護', '护'), ('變', '变'), ('讓', '让'), ('豈', '岂'), ('豐', '丰'), ('豬', '猪'), ('貝', '贝'),
    ('負', '负'), ('財', '财'), ('貨', '货'), ('責', '责'), ('買', '买'), ('貸', '贷'), ('費', '费'), ('貼', '贴'),
    ('資', '资'), ('賠', '赔'), ('賣', '卖'), ('賤', '贱'), ('質', '质'), ('賬', '账'), ('賭', '赌'), ('賺', '赚'),
    ('購', '购'), ('賽', '赛'), ('贈', '赠'), ('贊', '赞'), ('贏', '赢'), ('贓', '赃'), ('軍', '军'), ('軟', '软'),
    ('較', '较'), ('載', '载'), ('輔', '辅'), ('輕', '轻'), ('輝', '辉'), ('輸', '输'), ('轄', '辖'), ('轉', '转'),
    ('辦', '办'), ('農', '农'), ('這', '这'), ('連', '连'), ('進', '进'), ('遊', '游'), ('運', '运'), ('過', '过'),
    ('達', '达'), ('違', '违'), ('遠', '远'), ('適', '适'), ('選', '选'), ('還', '还'), ('郵', '邮'), ('鄉', '乡'),
    ('鄰', '邻'), ('醫', '医'), ('釋', '释'), ('針', '针'), ('銀', '银'), ('銷', '销'), ('錄', '录'), ('錢', '钱'),
    ('錯', '错'), ('鍋', '锅'), ('鍵', '键'), ('鎖', '锁'), ('鎮', '镇'), ('鏈', '链'), ('鏡', '镜'), ('鐵', '铁'),
    ('長', '长'), ('門', '门'), ('閃', '闪'), ('開', '开'), ('閒', '闲'), ('間', '间'), ('閱', '阅'), ('關', '关'),
    ('隊', '队'), ('險', '险'), ('隱', '隐'), ('雙', '双'), ('雜', '杂'), ('雞', '鸡'), ('離', '离'), ('難', '难'),
    ('雲', '云'), ('電', '电'), ('靈', '灵'), ('靜', '静'), ('響', '响'), ('頁', '页'), ('項', '项'), ('順', '顺'),
    ('須', '须'), ('預', '预'), ('領', '领'), ('頭', '头'), ('頻', '频'), ('題', '题'), ('額', '额'), ('類', '类'),
    ('顯', '显'), ('風', '风'), ('飛', '飞'), ('飲', '饮'), ('養', '养'), ('餘', '余'), ('館', '馆'), ('騙', '骗'),
    ('騰', '腾'), ('騷', '骚'), ('驗', '验'), ('驚', '惊'), ('髒', '脏'), ('體', '体'), ('魚', '鱼'), ('魯', '鲁'),
    ('鳳', '凤'), ('鴉', '鸦'), ('鵝', '鹅'), ('鷗', '鸥'), ('麗', '丽'), ('黃', '黄'), ('點', '点'), ('黨', '党'),
    ('齊', '齐'),
];

/// 西里尔 / 希腊形近字折叠至 ASCII 拉丁字母，防止混淆绕过词库
#[inline]
fn fold_homoglyph(ch: char) -> char {
    match ch {
        // Cyrillic lowercase & uppercase
        'а' | 'А' => 'a',
        'в' | 'В' => 'b',
        'с' | 'С' => 'c',
        'ԁ' | 'Ԁ' => 'd',
        'е' | 'Е' => 'e',
        'є' | 'Є' => 'e',
        'ɡ' => 'g',
        'һ' | 'Һ' | 'н' | 'Н' => 'h',
        'і' | 'І' | 'ї' | 'Ї' => 'i',
        'ј' | 'Ј' => 'j',
        'к' | 'К' | 'қ' | 'Қ' => 'k',
        'м' | 'М' => 'm',
        'о' | 'О' | 'ө' | 'Ө' => 'o',
        'р' | 'Р' => 'p',
        'ԛ' | 'Ԛ' => 'q',
        'г' => 'r',
        'ѕ' | 'Ѕ' => 's',
        'т' | 'Т' => 't',
        'у' | 'У' | 'ү' | 'Ү' => 'y',
        'х' | 'Х' => 'x',
        'ѵ' | 'Ѵ' => 'v',
        // Greek lookalikes
        'Α' | 'α' => 'a',
        'Β' => 'b',
        'Ε' | 'ε' => 'e',
        'Ζ' => 'z',
        'Η' => 'h',
        'Ι' | 'ι' => 'i',
        'Κ' | 'κ' => 'k',
        'Μ' => 'm',
        'Ν' => 'n',
        'Ο' | 'ο' => 'o',
        'Ρ' | 'ρ' => 'p',
        'Τ' => 't',
        'Υ' | 'υ' | 'ν' => 'v',
        'Χ' | 'χ' => 'x',
        _ => ch,
    }
}

/// 繁体汉字映射至简体
#[inline]
fn fold_trad_to_simp(ch: char) -> char {
    match TRAD_TO_SIMP.binary_search_by_key(&ch, |&(t, _)| t) {
        Ok(idx) => TRAD_TO_SIMP[idx].1,
        Err(_) => ch,
    }
}

/// 汉语数字/大写数字映射（仅在连续 >= 6 位时折叠，避免影响正常中文数量表达）
#[inline]
fn chinese_digit_to_ascii(ch: char) -> Option<char> {
    match ch {
        '零' | '〇' | '洞' => Some('0'),
        '一' | '壹' | '幺' | '腰' => Some('1'),
        '二' | '贰' | '貳' => Some('2'),
        '三' | '叁' | '參' => Some('3'),
        '四' | '肆' => Some('4'),
        '五' | '伍' => Some('5'),
        '六' | '陆' | '陸' => Some('6'),
        '七' | '柒' => Some('7'),
        '八' | '捌' => Some('8'),
        '九' | '玖' => Some('9'),
        _ => None,
    }
}

fn fold_chinese_digit_runs(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chinese_digit_to_ascii(chars[i]).is_some() {
            let mut j = i;
            let mut digits = String::new();
            while j < chars.len() {
                if let Some(d) = chinese_digit_to_ascii(chars[j]) {
                    digits.push(d);
                    j += 1;
                } else {
                    break;
                }
            }
            if digits.len() >= 6 {
                out.push_str(&digits);
            } else {
                for &c in &chars[i..j] {
                    out.push(c);
                }
            }
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// 「威信」「维信」也是正常词语（很有威信、权威信息、运维信息），只在紧邻联系语境时才折叠
fn fold_ambiguous_wechat(input: &str) -> String {
    if !["威信", "维信", "維信"].iter().any(|w| input.contains(w)) {
        return input.to_string();
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut i = 0usize;
    while i < chars.len() {
        let is_pair = matches!(chars[i], '威' | '维' | '維') && chars.get(i + 1) == Some(&'信');
        if !is_pair {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let before = &out[out.len().saturating_sub(3)..];
        let next = chars.get(i + 2).copied();
        let ordinary_word = next == Some('息')
            || before.last().is_some_and(|c| matches!(c, '权' | '運' | '运' | '思' | '树'));
        let contact_before = before
            .iter()
            .any(|c| matches!(c, '加' | '+' | '➕' | '私' | '扫' | '系' | '微'));
        let contact_after = match next {
            Some('号') => true,
            Some(':' | '：') => chars.get(i + 3).is_some_and(char::is_ascii_alphanumeric),
            Some(c) => c.is_ascii_digit(),
            None => false,
        };
        if !ordinary_word && (contact_before || contact_after) {
            out.extend(['微', '信']);
        } else {
            out.extend([chars[i], '信']);
        }
        i += 2;
    }
    out.into_iter().collect()
}

/// 高频谐音变体联系方式归一化
fn fold_contact_homophones(input: &str) -> String {
    let mut s = input.to_string();
    for variant in [
        "微伩", "薇信", "徽信", "惟信", "唯信", "地球号", "綠泡泡", "绿泡泡",
    ] {
        if s.contains(variant) {
            s = s.replace(variant, "微信");
        }
    }
    s = fold_ambiguous_wechat(&s);
    for variant in ["扣扣", "企鹅号", "企鵝號"] {
        if s.contains(variant) {
            s = s.replace(variant, "qq");
        }
    }
    fold_chinese_digit_runs(&s)
}

/// 归一化输入文本：
/// - 执行 Unicode NFKC 归一化（折叠全角字符、兼容性字母与圆圈数字等）
/// - 移除零宽与不可见格式字符
/// - 折叠西里尔/希腊形近字与常见繁体汉字
/// - 统一换行符并折叠连续空白，同时保留有效换行
/// - 归一化高频谐音联系方式变体
pub fn normalize_text(input: &str) -> String {
    let mut cleaned = String::with_capacity(input.len());
    for ch in input.nfkc() {
        if is_invisible_format_char(ch) {
            continue;
        }
        cleaned.push(fold_trad_to_simp(fold_homoglyph(ch)));
    }

    let unified_newlines = cleaned.replace("\r\n", "\n").replace('\r', "\n");

    let mut out = String::with_capacity(unified_newlines.len());
    let mut consecutive_newlines = 0usize;

    for (line_idx, raw_line) in unified_newlines.split('\n').enumerate() {
        let mut line = String::with_capacity(raw_line.len());
        let mut prev_space = false;
        for ch in raw_line.chars() {
            if ch.is_whitespace() {
                if !prev_space && !line.is_empty() {
                    line.push(' ');
                    prev_space = true;
                }
            } else {
                line.push(ch);
                prev_space = false;
            }
        }
        if line.ends_with(' ') {
            line.pop();
        }

        if line_idx > 0 {
            if line.is_empty() {
                consecutive_newlines += 1;
                if consecutive_newlines < 2 {
                    out.push('\n');
                }
                continue;
            } else {
                out.push('\n');
                consecutive_newlines = 0;
            }
        } else if line.is_empty() {
            consecutive_newlines = 1;
        }

        out.push_str(&line);
    }

    fold_contact_homophones(out.trim())
}

fn is_invisible_format_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{034F}' // combining grapheme joiner
            | '\u{0300}'..='\u{036F}' // combining diacritical marks (NFKC already precomposes valid Latin)
            | '\u{061C}' // Arabic letter mark
            | '\u{115F}' // Hangul choseong filler
            | '\u{1160}' // Hangul jungseong filler
            | '\u{17B4}'..='\u{17B5}' // Khmer vowel inherent
            | '\u{180E}' // Mongolian vowel separator
            | '\u{200B}' // zero-width space
            | '\u{200C}' // zero-width non-joiner
            | '\u{200D}' // zero-width joiner
            | '\u{200E}' // left-to-right mark
            | '\u{200F}' // right-to-left mark
            | '\u{202A}'..='\u{202E}' // bidi embedding/override
            | '\u{2060}' // word joiner
            | '\u{2061}'..='\u{2064}' // invisible math operators
            | '\u{2066}'..='\u{2069}' // bidi isolates
            | '\u{2800}' // Braille pattern blank
            | '\u{3164}' // Hangul filler
            | '\u{FEFF}' // byte order mark
            | '\u{FFA0}' // halfwidth Hangul filler
            | '\u{00AD}' // soft hyphen
    )
}

/// 按阶段与顺序执行启用的文本清洗规则。
/// `PreMatch` 阶段会先执行 `normalize_text`；正则非法、过大或回溯超限时记录警告并跳过，不会中断或崩溃。
pub fn apply_cleaners(input: &str, cleaners: &[TextCleaner], stage: TextCleanerStage) -> String {
    apply_cleaners_with_trace(input, cleaners, stage).0
}

/// 执行文本清洗并返回 `(清洗后文本, 实际产生变化的清洗规则名称列表)`。
/// 与 `apply_cleaners` 共用完全同一条管线，确保透视与实时执行严格一致。
pub fn apply_cleaners_with_trace(
    input: &str,
    cleaners: &[TextCleaner],
    stage: TextCleanerStage,
) -> (String, Vec<String>) {
    let mut active: Vec<&TextCleaner> = cleaners
        .iter()
        // `pack_id` 非空表示随角色卡 / 预设导入的正则，只在对应 RP 会话内生效（见 `scope_rp_cleaners`）
        .filter(|c| c.enabled && c.stage == stage && c.pack_id.is_none() && !c.pattern.is_empty())
        .collect();
    active.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));

    // 归一化与匹配前先截断超长外部文本；模型输出与 RP 阶段不截断，避免破坏结构化结果
    let input = match stage {
        TextCleanerStage::PreMatch => clamp_rule_input(input),
        TextCleanerStage::PostModel
        | TextCleanerStage::UserInput
        | TextCleanerStage::AiPrompt
        | TextCleanerStage::AiDisplay => input,
    };
    let mut applied_names = Vec::new();
    let mut current = match stage {
        TextCleanerStage::PreMatch => {
            let normalized = normalize_text(input);
            if normalized != input {
                applied_names.push("基础字符归一化（全角/繁体/隐形字符/谐音）".to_string());
            }
            normalized
        }
        TextCleanerStage::PostModel
        | TextCleanerStage::UserInput
        | TextCleanerStage::AiPrompt
        | TextCleanerStage::AiDisplay => input.to_string(),
    };

    for cleaner in active {
        let next = if cleaner.is_regex {
            match user_regex_replace_all(&cleaner.pattern, &current, &cleaner.replacement) {
                Ok(replaced) => replaced,
                Err(err) => {
                    tracing::warn!(
                        cleaner_id = %cleaner.id,
                        cleaner_name = %cleaner.name,
                        error = %err,
                        "文本清洗规则无效或超出安全上限，已跳过并保留原文"
                    );
                    continue;
                }
            }
        } else {
            current.replace(&cleaner.pattern, &cleaner.replacement)
        };
        if next != current {
            applied_names.push(cleaner.name.clone());
            current = next;
        }
    }

    let final_text = if stage == TextCleanerStage::PreMatch {
        normalize_text(&current)
    } else {
        current
    };
    (final_text, applied_names)
}

/// 内置常见混淆还原清洗规则（实心圆圈数字、拆字引流词、联系方式谐音等）
pub fn default_cleaners() -> Vec<TextCleaner> {
    let mut cleaners = Vec::new();
    let dingbat_nums = [
        ("❶", "1"),
        ("❷", "2"),
        ("❸", "3"),
        ("❹", "4"),
        ("❺", "5"),
        ("❻", "6"),
        ("❼", "7"),
        ("❽", "8"),
        ("❾", "9"),
        ("❿", "10"),
        ("➊", "1"),
        ("➋", "2"),
        ("➌", "3"),
        ("➍", "4"),
        ("➎", "5"),
        ("➏", "6"),
        ("➐", "7"),
        ("➑", "8"),
        ("➒", "9"),
        ("➓", "10"),
    ];
    for (idx, (from, to)) in dingbat_nums.into_iter().enumerate() {
        cleaners.push(TextCleaner {
            id: format!("builtin-dingbat-{idx}"),
            name: format!("实心数字还原 {from}→{to}"),
            enabled: true,
            stage: TextCleanerStage::PreMatch,
            pattern: from.to_string(),
            replacement: to.to_string(),
            is_regex: false,
            order: idx as i32,
            trim_strings: Vec::new(),
            min_depth: None,
            max_depth: None,
            pack_id: None,
        });
    }

    let regex_rules = [
        (
            "builtin-defanged-scheme",
            "混淆协议头还原",
            r"(?i)\bhxxp(s?)://",
            "http$1://",
            90,
        ),
        (
            "builtin-defanged-dot",
            "混淆域名点号还原",
            r"(?i)\[\s*(?:\.|dot)\s*\]|\(\s*dot\s*\)",
            ".",
            92,
        ),
        (
            "builtin-defanged-cn-dot",
            "中文点号域名还原",
            r"(?i)(?<=[a-z0-9])\s*点\s*(?=(?:com|cn|net|org|tv|me|cc|xyz|top|vip|io)\b)",
            ".",
            94,
        ),
        (
            "builtin-wechat-homophone",
            "微信谐音与拆字还原",
            r"(?i)(?:(?:微|薇|威|徽|唯|维)[\s._\-*·•|,，。、!！~＋+]+(?:信|(?<![a-z0-9])x(?![a-z0-9]))|(?<![a-z0-9])[vw][\s._\-*·•|,，。、!！~＋+]+信|(?<![a-z0-9])[vw][_*·•|]+x(?![a-z0-9]))",
            "微信",
            100,
        ),
        (
            "builtin-pinyin-contact",
            "拼音联系方式还原",
            r"(?i)\bwei[\s._\-*·]*xin\b",
            "微信",
            105,
        ),
        (
            "builtin-pinyin-qq",
            "拼音QQ还原",
            r"(?i)\bkou[\s._\-*·]*kou\b",
            "qq",
            106,
        ),
        (
            "builtin-wechat-alias",
            "微信常见替代词还原",
            r"(?i)(?:微伩|薇信|徽信|唯信|地球号|v\s*信|(?:微|薇|徽|唯)[\s._\-*·•|,，。、!！~＋+\p{So}\p{Sk}\u{FE0F}]+信|绿[\s._\-*·\p{So}\p{Sk}\u{FE0F}]*泡[\s._\-*·\p{So}\p{Sk}\u{FE0F}]*泡)",
            "微信",
            110,
        ),
        (
            "builtin-add-v",
            "加微/加V变体还原",
            r"(?i)(?:加|➕|\+|私)\s*(?:我\s*)?(?:v|vx|wx|威|薇|徽)(?![a-z0-9])",
            "加微信",
            120,
        ),
        (
            "builtin-qq-spaced",
            "QQ拆字与代称还原",
            r"(?i)(?:q[\s._\-*·•|]+q|扣[\s._\-*·•|]*扣|企[\s._\-*·•|]*鹅(?=\s*(?:号|群|\d|:|：)))",
            "qq",
            130,
        ),
        (
            "builtin-tg-spaced",
            "TG拆字还原",
            r"(?i)\bt[\s._\-*·•|]+g\b",
            "tg",
            140,
        ),
        (
            "builtin-number-sep",
            "号码分隔符折叠",
            r"(?<=\d)(?:[·•|,_]+|(?!(?:(?<=(?<!\d)(?:19|20)\d{2})[-/](?:0[1-9]|1[0-2])[-/](?:0[1-9]|[12]\d|3[01])(?!\d)|(?<=(?<!\d)(?:19|20)\d{2}[-/](?:0[1-9]|1[0-2]))[-/](?:0[1-9]|[12]\d|3[01])(?!\d)))[-/]+)(?=\d)",
            "",
            150,
        ),
        (
            "builtin-spaced-digits",
            "连续单数字空格折叠",
            r"(?<!\d)(\d)\s+(?=\d(?:\s+\d|\b))",
            "$1",
            160,
        ),
        (
            "builtin-wx-word",
            "单独VX/WX缩写统一",
            r"(?i)\b(?:vx|wx)\b",
            "微信",
            170,
        ),
    ];

    for (id, name, pattern, replacement, order) in regex_rules {
        cleaners.push(TextCleaner {
            id: id.to_string(),
            name: name.to_string(),
            enabled: true,
            stage: TextCleanerStage::PreMatch,
            pattern: pattern.to_string(),
            replacement: replacement.to_string(),
            is_regex: true,
            order,
            trim_strings: Vec::new(),
            min_depth: None,
            max_depth: None,
            pack_id: None,
        });
    }

    cleaners
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_folds_nfkc_and_strips_zero_width() {
        let raw = "　①②③\u{200B}Ｖ\u{200C}Ｘ\u{FEFF}：１２３　\u{00AD}４\r\n\r\n\r\n第二行\t\t内容\u{2060}!";
        let out = normalize_text(raw);
        assert_eq!(out, "123VX:123 4\n\n第二行 内容!");
    }

    #[test]
    fn default_cleaners_fold_common_obfuscations() {
        let cleaners = default_cleaners();
        assert!(apply_cleaners("加 v\u{200B}x：1 2 3 4 5 6", &cleaners, TextCleanerStage::PreMatch).contains("123456"));
        assert!(apply_cleaners("联系 薇·信", &cleaners, TextCleanerStage::PreMatch).contains("微信"));
        assert!(apply_cleaners("加绿泡泡领资料", &cleaners, TextCleanerStage::PreMatch).contains("微信"));
        assert!(apply_cleaners("加 Q.Q 1·2·3·4·5·6", &cleaners, TextCleanerStage::PreMatch).contains("qq"));
        assert!(apply_cleaners("①❷③④", &cleaners, TextCleanerStage::PreMatch).contains("1234"));
    }

    #[test]
    fn invalid_regex_skips_safely_without_panic() {
        let cleaners = vec![
            TextCleaner {
                id: "bad".into(),
                name: "坏正则".into(),
                enabled: true,
                stage: TextCleanerStage::PreMatch,
                pattern: "[unclosed".into(),
                replacement: "x".into(),
                is_regex: true,
                order: 1,
                trim_strings: Vec::new(),
                min_depth: None,
                max_depth: None,
                pack_id: None,
            },
            TextCleaner {
                id: "good".into(),
                name: "正常替换".into(),
                enabled: true,
                stage: TextCleanerStage::PreMatch,
                pattern: "foo".into(),
                replacement: "bar".into(),
                is_regex: false,
                order: 2,
                trim_strings: Vec::new(),
                min_depth: None,
                max_depth: None,
                pack_id: None,
            },
        ];
        assert_eq!(
            apply_cleaners("foo test", &cleaners, TextCleanerStage::PreMatch),
            "bar test"
        );
    }

    #[test]
    fn post_model_cleaner_does_not_run_in_pre_match() {
        let cleaners = vec![TextCleaner {
            id: "post".into(),
            name: "后置清洗".into(),
            enabled: true,
            stage: TextCleanerStage::PostModel,
            pattern: "SECRET".into(),
            replacement: "***".into(),
            is_regex: false,
            order: 0,
            trim_strings: Vec::new(),
            min_depth: None,
            max_depth: None,
            pack_id: None,
        }];
        assert_eq!(
            apply_cleaners("SECRET", &cleaners, TextCleanerStage::PreMatch),
            "SECRET"
        );
        assert_eq!(
            apply_cleaners("SECRET", &cleaners, TextCleanerStage::PostModel),
            "***"
        );
    }

    #[test]
    fn trad_to_simp_table_is_strictly_sorted() {
        for pair in TRAD_TO_SIMP.windows(2) {
            assert!(
                pair[0].0 < pair[1].0,
                "TRAD_TO_SIMP 未严格升序：{:?} >= {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn normalizes_homoglyphs_traditional_chinese_and_contact_homophones() {
        // Cyrillic & Greek homoglyphs
        assert_eq!(normalize_text("hеllо рayраl ΑΒΕ"), "hello paypal abe");
        // Traditional Chinese spam text (NFKC also folds fullwidth comma to ASCII comma)
        assert_eq!(
            normalize_text("兼職賺錢，掃碼聯繫客服領取免費禮包"),
            "兼职赚钱,扫码联系客服领取免费礼包"
        );
        // Obfuscated contact homophones (including Traditional 維信 / 企鵝號)
        assert_eq!(normalize_text("加微伩123"), "加微信123");
        assert_eq!(normalize_text("加薇信/威信/徽信/維信"), "加微信/微信/微信/微信");
        assert_eq!(normalize_text("联系扣扣或企鵝號888"), "联系qq或qq888");
        assert_eq!(normalize_text("免費諮詢專業團隊代練遊戲幣"), "免费咨询专业团队代练游戏币");
        assert_eq!(normalize_text("微\u{3164}信\u{3164}号\u{202E}abc"), "微信号abc");
        assert_eq!(normalize_text("電話：一三八零零一三八零零零"), "电话:13800138000");
        assert_eq!(normalize_text("一二年级不折叠"), "一二年级不折叠");
        let cleaners = default_cleaners();
        assert_eq!(
            apply_cleaners("hxxps://pan[.]baidu[.]com/s/9xYz", &cleaners, TextCleanerStage::PreMatch),
            "https://pan.baidu.com/s/9xYz"
        );
        assert!(apply_cleaners("1-3-8-0-0-1-3-8-0-0-0", &cleaners, TextCleanerStage::PreMatch).contains("13800138000"));
        assert!(apply_cleaners("1,3,9,1,2,3,4,5,6,7,8", &cleaners, TextCleanerStage::PreMatch).contains("13912345678"));
        assert!(apply_cleaners("加\n微\n，\n信\n发你", &cleaners, TextCleanerStage::PreMatch).contains("微信"));
        assert!(apply_cleaners("加 wei xin 或 koukou 776655", &cleaners, TextCleanerStage::PreMatch).contains("微信"));
        assert!(apply_cleaners("加 wei xin 或 koukou 776655", &cleaners, TextCleanerStage::PreMatch).contains("qq"));
        assert!(!apply_cleaners("wxWidgets vxworks", &cleaners, TextCleanerStage::PreMatch).contains("微信"));
    }

    #[test]
    fn pathological_cleaner_is_skipped_and_later_cleaners_still_run() {
        let make = |id: &str, pattern: &str, is_regex: bool, order: i32| TextCleaner {
            id: id.into(),
            name: id.into(),
            enabled: true,
            stage: TextCleanerStage::PreMatch,
            pattern: pattern.into(),
            replacement: "已处理".into(),
            is_regex,
            order,
            trim_strings: Vec::new(),
            min_depth: None,
            max_depth: None,
            pack_id: None,
        };
        let cleaners = vec![
            make("回溯超限", r"(?:(\w)\1*)+!", true, 1),
            make("体积超限", r"(?:\w{100}){100}", true, 2),
            make("正常规则", "尾巴", false, 3),
        ];
        let input = format!("{} 尾巴", "a".repeat(30));
        let (out, applied) =
            apply_cleaners_with_trace(&input, &cleaners, TextCleanerStage::PreMatch);
        assert_eq!(out, format!("{} 已处理", "a".repeat(30)));
        assert_eq!(applied, vec!["正常规则".to_string()]);
    }

    #[test]
    fn builtin_cleaners_compile_within_limits_and_survive_long_input() {
        let cleaners = default_cleaners();
        for c in cleaners.iter().filter(|c| c.is_regex) {
            assert!(
                crate::safe_regex::validate_user_regex(&c.pattern).is_ok(),
                "内置规则 {} 超出安全上限",
                c.id
            );
        }
        let long = "今天去城南散步 1 2 3 加 薇·信 abc ".repeat(4_000);
        let out = apply_cleaners(&long, &cleaners, TextCleanerStage::PreMatch);
        assert!(out.contains("微信"));
        assert!(out.contains("123"), "长文本下内置规则仍需生效");
        assert!(out.chars().count() <= crate::safe_regex::MAX_RULE_INPUT_CHARS);
    }

    #[test]
    fn ordinary_words_are_not_rewritten_as_wechat() {
        let cleaners = default_cleaners();
        for text in ["吧主很有威信", "权威信息", "运维信息", "加强运维信息管理", "思维信号"] {
            assert_eq!(normalize_text(text), text);
            assert!(!apply_cleaners(text, &cleaners, TextCleanerStage::PreMatch).contains("微信"));
        }
        for text in ["加威信聊", "私我维信", "威信号abc", "威信：abc123"] {
            assert!(normalize_text(text).contains("微信"), "{text}");
        }
    }

    #[test]
    fn default_cleaners_avoid_false_positives_on_letters_and_iso_dates() {
        let cleaners = default_cleaners();
        let clean = |s: &str| apply_cleaners(s, &cleaners, TextCleanerStage::PreMatch);

        for safe in [
            "模型参数 v x 对照实验",
            "分支 w-x 已经合并",
            "版本 v.x 发布说明",
            "dev x 测试通过",
            "方程 v + x = 1",
        ] {
            let out = clean(safe);
            assert!(!out.contains("微信"), "误伤普通字母组合: {safe} -> {out}");
        }

        for date_text in [
            "发布日期 2026-12-30",
            "活动时间 2026/12/30 至 2027/01/05",
            "日志 1999-01-01 12:00:00",
        ] {
            let out = clean(date_text);
            assert_eq!(out, date_text, "误折叠日期分隔符: {date_text} -> {out}");
        }

        // 合法混淆仍须正常还原
        assert!(clean("加 薇·信 详聊").contains("微信"));
        assert!(clean("私我 v 信").contains("微信"));
        assert!(clean("加 v·x 进群").contains("微信"));
        assert_eq!(clean("1-3-8-0-0-1-3-8-0-0-0"), "13800138000");
        assert_eq!(clean("138-0013-8000"), "13800138000");
        assert_eq!(clean("1,3,9,1,2,3,4,5,6,7,8"), "13912345678");
    }
}
