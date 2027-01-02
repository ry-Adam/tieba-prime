//! Text normalization, Tieba emoticon/stopword filtering, and dossier keyword extraction.

use super::*;

pub(super) fn is_cjk_char(ch: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&ch)
}

pub(super) fn is_cjk_leading_stop_char(ch: char) -> bool {
    matches!(
        ch,
        '的' | '了'
            | '是'
            | '在'
            | '我'
            | '你'
            | '他'
            | '她'
            | '它'
            | '也'
            | '就'
            | '都'
            | '和'
            | '与'
            | '这'
            | '那'
            | '有'
            | '不'
            | '很'
            | '真'
            | '把'
            | '被'
            | '给'
            | '对'
            | '从'
            | '到'
            | '啊'
            | '呢'
            | '吗'
            | '呀'
            | '哦'
            | '嘛'
            | '嗯'
            | '哈'
            | '呵'
            | '而'
            | '但'
            | '却'
            | '又'
            | '再'
            | '还'
            | '更'
            | '最'
            | '让'
            | '使'
            | '将'
            | '向'
            | '往'
            | '跟'
            | '比'
            | '为'
            | '以'
            | '于'
            | '之'
            | '其'
            | '所'
            | '个'
            | '些'
            | '着'
            | '过'
            | '得'
            | '地'
            | '里'
            | '中'
            | '上'
            | '下'
            | '前'
            | '后'
            | '来'
            | '去'
            | '能'
            | '会'
            | '要'
            | '想'
            | '说'
            | '看'
            | '一'
            | '两'
            | '几'
            | '每'
    )
}

pub(super) fn is_cjk_trailing_stop_char(ch: char) -> bool {
    ch == '吧' || is_cjk_leading_stop_char(ch)
}

pub(super) fn is_cjk_stopword(word: &str) -> bool {
    matches!(
        word,
        "回复"
            | "图片"
            | "视频"
            | "语音"
            | "表情"
            | "链接"
            | "楼主"
            | "层主"
            | "关于"
            | "这个"
            | "那个"
            | "什么"
            | "怎么"
            | "为什么"
            | "一个"
            | "不是"
            | "就是"
            | "可以"
            | "没有"
            | "自己"
            | "我们"
            | "你们"
            | "他们"
            | "她们"
            | "已经"
            | "因为"
            | "所以"
            | "如果"
            | "但是"
            | "还是"
            | "或者"
            | "这样"
            | "那样"
            | "现在"
            | "知道"
            | "觉得"
            | "感觉"
            | "真的"
            | "确实"
            | "其实"
            | "应该"
            | "可能"
            | "东西"
            | "时候"
            | "问题"
            | "一下"
            | "一点"
            | "有点"
            | "很多"
            | "这么"
            | "那么"
            | "不过"
            | "而且"
            | "然后"
            | "只是"
            | "一直"
            | "大家"
            | "地方"
            | "事情"
            | "办法"
            | "意思"
            | "以为"
            | "认为"
            | "希望"
            | "需要"
            | "开始"
            | "出来"
            | "起来"
            | "下去"
            | "过来"
            | "过去"
            | "回来"
            | "回去"
            | "不了"
            | "不能"
            | "不会"
            | "不用"
            | "不要"
            | "不得"
            | "不管"
            | "无论"
            | "虽然"
            | "至少"
            | "完全"
            | "基本"
            | "大概"
            | "肯定"
            | "直接"
            | "居然"
            | "竟然"
            | "难道"
            | "以及"
            | "另外"
            | "其他"
            | "别人"
            | "人家"
            | "本身"
            | "的话"
            | "来说"
            | "而言"
            | "之后"
            | "之前"
            | "以后"
            | "以前"
            | "当时"
            | "目前"
            | "今天"
            | "明天"
            | "昨天"
            | "今年"
            | "去年"
            | "天天"
            | "每天"
            | "从来"
            | "根本"
            | "到底"
            | "究竟"
            | "反正"
            | "总之"
            | "哈哈"
            | "哈哈哈"
            | "呵呵"
            | "分享图片"
            | "分享视频"
            | "图片评论"
            | "贴吧"
    )
}

pub(super) fn is_ascii_stopword(word: &str) -> bool {
    matches!(
        word,
        "id" | "no"
            | "ok"
            | "yes"
            | "http"
            | "https"
            | "www"
            | "com"
            | "cn"
            | "net"
            | "org"
            | "html"
            | "htm"
            | "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "mp4"
            | "tieba"
            | "baidu"
            | "img"
            | "url"
            | "pic"
            | "uid"
            | "pid"
            | "tid"
            | "fid"
            | "lz"
            | "up"
            | "vs"
            | "pc"
            | "app"
            | "ios"
            | "web"
    )
}

/// 剥离贴吧回复前缀（`回复 某用户 :`、`回复 @某用户:`、`回复：`）、`@提及`、`[图片]`/`#(滑稽)`、URL 与系统占位文案。
pub(super) fn clean_tieba_post_text(raw: &str) -> String {
    let mut s = raw.trim().to_string();

    // 1) 循环剥离开头的楼中楼/回复客体前缀：
    //    `回复 用户名 :` / `回复 @用户名 :` / `回复用户名:` / `回复：` / `回复:`
    loop {
        let trimmed = s.trim_start();
        let Some(rest) = trimmed.strip_prefix("回复") else {
            break;
        };
        // 直接是 `回复：` / `回复:`
        if let Some(after_colon) = rest
            .trim_start()
            .strip_prefix('：')
            .or_else(|| rest.trim_start().strip_prefix(':'))
        {
            s = after_colon.trim_start().to_string();
            continue;
        }
        // `回复 <昵称> :` / `回复 <昵称>：`（昵称长度合理限制在 32 字符内，防止误吞整段话）
        let mut colon_byte_idx = None;
        for (i, (byte_idx, ch)) in rest.char_indices().enumerate() {
            if i > 36 {
                break;
            }
            if ch == ':' || ch == '：' {
                colon_byte_idx = Some(byte_idx + ch.len_utf8());
                break;
            }
            if ch == '\n' || ch == '\r' || ch == '。' || ch == '！' || ch == '？' {
                break;
            }
        }
        if let Some(end_idx) = colon_byte_idx {
            s = rest[end_idx..].trim_start().to_string();
            continue;
        }
        break;
    }

    // 2) 剥离 URL (`http://...`, `https://...`)
    let mut no_url = String::with_capacity(s.len());
    let mut idx = 0usize;
    while idx < s.len() {
        let slice = &s[idx..];
        if slice.starts_with("http://") || slice.starts_with("https://") {
            let skip = slice
                .find(|c: char| c.is_whitespace() || matches!(c, '，' | '。' | '）' | ')' | ']' | '>'))
                .unwrap_or(slice.len());
            no_url.push(' ');
            idx += skip;
        } else {
            let Some(ch) = slice.chars().next() else {
                break;
            };
            no_url.push(ch);
            idx += ch.len_utf8();
        }
    }

    // 3) 剥离 `[图片]`/`[视频]`/`[表情]` 等方括号占位符与 `#(滑稽)` 贴吧表情与 `@用户名` 提及
    let mut out = String::with_capacity(no_url.len());
    let chars: Vec<char> = no_url.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        // `[...]` 贴吧媒体/表情占位符（如 [吐舌] / [滑稽] / [图片]）
        if chars[i] == '['
            && let Some(close_rel) = chars[i + 1..].iter().take(16).position(|&c| c == ']')
        {
            out.push(' ');
            i += close_rel + 2;
            continue;
        }
        // `#(...)` / `#（...）` / `＃(...)` / `＃（...）` 贴吧颜文字/气泡表情（如 #(吐舌) / #(滑稽)）
        if (chars[i] == '#' || chars[i] == '＃')
            && i + 1 < chars.len()
            && (chars[i + 1] == '(' || chars[i + 1] == '（')
            && let Some(close_rel) = chars[i + 2..]
                .iter()
                .take(16)
                .position(|&c| c == ')' || c == '）')
        {
            out.push(' ');
            i += close_rel + 3;
            continue;
        }
        // `@用户名` 提及
        if chars[i] == '@' {
            i += 1;
            let mut eaten = 0usize;
            while i < chars.len()
                && eaten < 28
                && !chars[i].is_whitespace()
                && !matches!(
                    chars[i],
                    ':' | '：' | ',' | '，' | '.' | '。' | '!' | '！' | '?' | '？' | '[' | ']' | '(' | ')' | '@'
                )
            {
                i += 1;
                eaten += 1;
            }
            out.push(' ');
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }

    // 剥离未转译的原始表情代码（如 image_emoticon3）
    while let Some(pos) = out.find("image_emoticon") {
        let rest = &out[pos + "image_emoticon".len()..];
        let digits_len = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'_')
            .count();
        let end = pos + "image_emoticon".len() + digits_len;
        out.replace_range(pos..end, " ");
    }

    // 4) 剥离系统默认占位词与贴吧官方表情名（避免“吐舌”“滑稽”“阴险”等污染高频词）
    for placeholder in [
        "分享图片",
        "分享视频",
        "图片评论",
        "(_ImageToUpload_)",
        "(_VideoToUpload_)",
        // 贴吧常见官方表情名（长词优先，避免部分截断残留）
        "暗中观察",
        "懒得理你",
        "星星月亮",
        "委屈巴巴",
        "不高兴",
        "太开心",
        "捂嘴笑",
        "斜眼笑",
        "大拇指",
        "红领巾",
        "三道杠",
        "呀咩爹",
        "你懂的",
        "鄙视你",
        "呵呵哒",
        "吐舌",
        "滑稽",
        "阴险",
        "笑眼",
        "狂汗",
        "惊哭",
        "委屈",
        "黑线",
        "鄙视",
        "花心",
        "勉强",
        "吃瓜",
        "狗头",
        "笑尿",
        "吐血",
        "玫瑰",
        "爱心",
        "心碎",
        "礼物",
        "彩虹",
        "太阳",
        "月亮",
        "星星",
        "微笑",
        "开心",
        "呵呵",
        "哈哈",
        "喷水",
        "捂脸",
        "睡觉",
        "真棒",
        "点赞",
        "疑问",
        "惊讶",
        "生气",
        "菜刀",
        "炸弹",
        "便便",
        "咖啡",
        "灯泡",
        "茶杯",
        "蛋糕",
        "音乐",
        "胜利",
        "抱拳",
        "勾引",
        "拳头",
        "差劲",
        "爱你",
        "好的",
        "沙发",
        "手纸",
        "香蕉",
        "药丸",
        "蜡烛",
        "摊手",
        "抠鼻",
        "流泪",
        "大哭",
        "调皮",
        "白眼",
        "傲慢",
        "惊恐",
        "流汗",
        "憨笑",
        "悠闲",
        "奋斗",
        "咒骂",
        "敲打",
        "再见",
        "擦汗",
        "鼓掌",
        "坏笑",
        "可怜",
        "亲亲",
        "握手",
        "钱币",
        "小乖",
        "升起",
    ] {
        if out.contains(placeholder) {
            out = out.replace(placeholder, " ");
        }
    }
    out
}

pub(super) fn is_tieba_emoticon_name(word: &str) -> bool {
    matches!(
        word,
        "吐舌"
            | "滑稽"
            | "捂嘴笑"
            | "笑眼"
            | "阴险"
            | "太开心"
            | "酷"
            | "泪"
            | "喷"
            | "汗"
            | "怒"
            | "惊哭"
            | "狂汗"
            | "不高兴"
            | "乖"
            | "勉强"
            | "花心"
            | "黑线"
            | "鄙视"
            | "钱"
            | "吃瓜"
            | "狗头"
            | "呵呵"
            | "呵呵哒"
            | "哈哈"
            | "委屈"
            | "委屈巴巴"
            | "开心"
            | "生气"
            | "喷水"
            | "爱心"
            | "心碎"
            | "玫瑰"
            | "礼物"
            | "彩虹"
            | "太阳"
            | "月亮"
            | "星星"
            | "星星月亮"
            | "笑尿"
            | "暗中观察"
            | "捂脸"
            | "点赞"
            | "真棒"
            | "菜刀"
            | "炸弹"
            | "便便"
            | "咖啡"
            | "蛋糕"
            | "音乐"
            | "灯泡"
            | "睡觉"
            | "惊恐"
            | "疑问"
            | "呀咩爹"
            | "呼"
            | "冷"
            | "茶杯"
            | "弱"
            | "胜利"
            | "抱拳"
            | "勾引"
            | "拳头"
            | "差劲"
            | "爱你"
            | "好的"
            | "懒得理你"
            | "微笑"
            | "大拇指"
            | "斜眼笑"
            | "吐血"
            | "惊讶"
            | "沙发"
            | "手纸"
            | "香蕉"
            | "药丸"
            | "红领巾"
            | "蜡烛"
            | "三道杠"
            | "摊手"
            | "抠鼻"
            | "流泪"
            | "大哭"
            | "调皮"
            | "白眼"
            | "傲慢"
            | "流汗"
            | "憨笑"
            | "悠闲"
            | "奋斗"
            | "咒骂"
            | "敲打"
            | "再见"
            | "擦汗"
            | "鼓掌"
            | "坏笑"
            | "可怜"
            | "亲亲"
            | "握手"
            | "钱币"
            | "小乖"
            | "你懂的"
            | "鄙视你"
            | "升起"
            | "吐"
            | "啊"
            | "咦"
            | "耶"
            | "噗"
            | "哼"
            | "haha"
            | "ok"
    )
}

pub(super) fn has_prefix_suffix_overlap(a: &str, b: &str, min_overlap_chars: usize) -> bool {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let max_k = ac.len().min(bc.len()).saturating_sub(1);
    if max_k < min_overlap_chars {
        return false;
    }
    for k in min_overlap_chars..=max_k {
        if ac[ac.len() - k..] == bc[..k] || bc[bc.len() - k..] == ac[..k] {
            return true;
        }
    }
    false
}

/// 从用户时间线中提取真正有统计意义的高频常用词：
/// - 仅主帖计入 `title`，回复/楼中楼严禁混入他人主帖标题；
/// - 清洗回复前缀、`@提及`、媒体占位符、贴吧表情名与 URL；
/// - CJK 按 2..=5 字提取候选词并通过**左右边界极大性（Closed Frequent Substring）**
///   彻底消灭复读长句的断头断尾滑窗碎片（如 `古巴穷是自`/`巴穷是自己`/`穷是自己造`/`候觉得右派`/`时候觉得右`）；
/// - 按发言文档频次（每条发言最多计 1 次）统计，硬性要求 `count >= 2`；
/// - 对重叠子串与高度共现的字符重叠候选做去重。
pub(super) fn extract_dossier_top_keywords(
    timeline: &[ContentSnapshot],
    limit: usize,
) -> Vec<KeywordFrequency> {
    let mut doc_sets: HashMap<String, HashSet<usize>> = HashMap::new();
    let mut cjk_left_neighbors: HashMap<String, HashMap<Option<char>, u32>> = HashMap::new();
    let mut cjk_right_neighbors: HashMap<String, HashMap<Option<char>, u32>> = HashMap::new();
    let mut cjk_total_occ: HashMap<String, u32> = HashMap::new();

    for (doc_idx, item) in timeline.iter().enumerate() {
        let raw_text = if is_main_thread_snapshot(item) {
            if item.title.trim().is_empty() {
                item.content.clone()
            } else if item.content.trim().is_empty() {
                item.title.clone()
            } else {
                format!("{} {}", item.title, item.content)
            }
        } else {
            item.content.clone()
        };

        let cleaned = clean_tieba_post_text(&raw_text);
        let mut seen_in_doc: HashSet<String> = HashSet::new();

        // 将清洗后的文本拆分为连续 CJK 片段与连续 ASCII 字母数字片段
        let mut cjk_seg: Vec<char> = Vec::new();
        let mut ascii_seg = String::new();

        let flush_cjk = |seg: &mut Vec<char>,
                         seen: &mut HashSet<String>,
                         left_map: &mut HashMap<String, HashMap<Option<char>, u32>>,
                         right_map: &mut HashMap<String, HashMap<Option<char>, u32>>,
                         total_map: &mut HashMap<String, u32>| {
            let len = seg.len();
            if len >= 2 {
                let max_n = len.min(5);
                for n in 2..=max_n {
                    for start in 0..=len - n {
                        let win = &seg[start..start + n];
                        if is_cjk_leading_stop_char(win[0])
                            || is_cjk_trailing_stop_char(win[n - 1])
                        {
                            continue;
                        }
                        if win.iter().all(|&c| c == win[0]) {
                            continue;
                        }
                        let gram: String = win.iter().collect();
                        if !is_cjk_stopword(&gram) && !is_tieba_emoticon_name(&gram) {
                            let left = if start > 0 { Some(seg[start - 1]) } else { None };
                            let right = if start + n < len {
                                Some(seg[start + n])
                            } else {
                                None
                            };
                            *left_map.entry(gram.clone()).or_default().entry(left).or_insert(0) +=
                                1;
                            *right_map
                                .entry(gram.clone())
                                .or_default()
                                .entry(right)
                                .or_insert(0) += 1;
                            *total_map.entry(gram.clone()).or_insert(0) += 1;
                            seen.insert(gram);
                        }
                    }
                }
            }
            seg.clear();
        };

        let flush_ascii = |seg: &mut String, seen: &mut HashSet<String>| {
            let len = seg.len();
            if (2..=16).contains(&len)
                && seg.bytes().any(|b| b.is_ascii_alphabetic())
                && !is_ascii_stopword(seg)
                && !is_tieba_emoticon_name(seg)
            {
                seen.insert(seg.clone());
            }
            seg.clear();
        };

        for ch in cleaned.chars() {
            if is_cjk_char(ch) {
                if !ascii_seg.is_empty() {
                    flush_ascii(&mut ascii_seg, &mut seen_in_doc);
                }
                cjk_seg.push(ch);
            } else if ch.is_ascii_alphanumeric() {
                if !cjk_seg.is_empty() {
                    flush_cjk(
                        &mut cjk_seg,
                        &mut seen_in_doc,
                        &mut cjk_left_neighbors,
                        &mut cjk_right_neighbors,
                        &mut cjk_total_occ,
                    );
                }
                ascii_seg.push(ch.to_ascii_lowercase());
            } else {
                if !cjk_seg.is_empty() {
                    flush_cjk(
                        &mut cjk_seg,
                        &mut seen_in_doc,
                        &mut cjk_left_neighbors,
                        &mut cjk_right_neighbors,
                        &mut cjk_total_occ,
                    );
                }
                if !ascii_seg.is_empty() {
                    flush_ascii(&mut ascii_seg, &mut seen_in_doc);
                }
            }
        }
        flush_cjk(
            &mut cjk_seg,
            &mut seen_in_doc,
            &mut cjk_left_neighbors,
            &mut cjk_right_neighbors,
            &mut cjk_total_occ,
        );
        flush_ascii(&mut ascii_seg, &mut seen_in_doc);

        for tok in seen_in_doc {
            doc_sets.entry(tok).or_default().insert(doc_idx);
        }
    }

    // 硬性要求在 >= 2 条不同发言中出现，并用左右边界极大性过滤复读句的断头断尾切片
    let mut candidates: Vec<(String, u32)> = doc_sets
        .iter()
        .filter_map(|(word, docs)| {
            let doc_freq = docs.len() as u32;
            if doc_freq < 2 || is_tieba_emoticon_name(word) {
                return None;
            }
            if let Some(&total) = cjk_total_occ.get(word)
                && total >= 2
            {
                let char_len = word.chars().count();
                let is_locked_left = cjk_left_neighbors.get(word).is_some_and(|m| {
                    m.iter().any(|(ch_opt, &cnt)| {
                        ch_opt.is_some_and(|ch| {
                            cnt * 5 >= total * 4
                                && (char_len >= 4 || !is_cjk_leading_stop_char(ch))
                        })
                    })
                });
                let is_locked_right = cjk_right_neighbors.get(word).is_some_and(|m| {
                    m.iter().any(|(ch_opt, &cnt)| {
                        ch_opt.is_some_and(|ch| {
                            cnt * 5 >= total * 4
                                && (char_len >= 4 || !is_cjk_trailing_stop_char(ch))
                        })
                    })
                });
                if is_locked_left || is_locked_right {
                    return None;
                }
            }
            Some((word.clone(), doc_freq))
        })
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }

    // 按词长降序、频次降序排列，执行最大子串合并与高度共现重叠切片去重
    candidates.sort_by(|a, b| {
        b.0.chars()
            .count()
            .cmp(&a.0.chars().count())
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.cmp(&b.0))
    });

    let mut kept: Vec<(String, u32)> = Vec::new();
    for (word, count) in candidates {
        let word_docs = doc_sets.get(&word);
        let suppressed = kept.iter().any(|(longer, longer_count)| {
            if longer.contains(&word)
                && (*longer_count >= count || count.saturating_sub(*longer_count) < 2)
            {
                return true;
            }
            if has_prefix_suffix_overlap(longer, &word, 2)
                && let (Some(d1), Some(d2)) = (doc_sets.get(longer), word_docs)
            {
                let inter = d1.intersection(d2).count();
                let min_len = d1.len().min(d2.len()).max(1);
                if inter * 10 >= min_len * 7 {
                    return true;
                }
            }
            false
        });
        if !suppressed {
            kept.push((word, count));
        }
    }

    // 最终按频次降序、词长降序、字典序排序
    kept.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.0.chars().count().cmp(&a.0.chars().count()))
            .then_with(|| a.0.cmp(&b.0))
    });
    kept.truncate(limit);

    kept.into_iter()
        .map(|(word, count)| KeywordFrequency { word, count })
        .collect()
}

