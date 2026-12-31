use std::collections::{BTreeMap, HashSet};

use chrono::{Duration, Utc};
use tieba_prime_domain::{
    AnalysisDimension, AnalysisExemption, AnalysisHintLevel, ContentSnapshot, DimensionScoreItem,
    ForumAnalysisProfile,
    HistoryAnalysisEvidence, HistoryAnalysisLayer, HistoryAnalysisResult,
};

use super::profile::{
    display_forum_name, hint_cn, is_general_mode, sanitize_untrusted_text, score_to_hint,
};
use super::timezone::{TimezoneInference, infer_timezone_from_ip_location, summarize_activity_window};
use super::{L1_CACHE_TTL_HOURS, MAX_EVIDENCE_SNIPPET_CHARS};

pub(super) fn has_link_or_promo_signal(lower_text: &str) -> bool {
    let normalized = lower_text
        .replace("hxxps://", "https://")
        .replace("hxxp://", "http://")
        .replace("[.]", ".")
        .replace("[dot]", ".")
        .replace("(dot)", ".");
    // 先移除合法的贴吧站内/官方图片链接（含 tieba.baidu.com/p/... 等），避免站内分享被误判为外链引流
    let remainder = tieba_prime_engine::rules::strip_internal_tieba_urls(&normalized);
    const MARKERS: &[&str] = &[
        "http://",
        "https://",
        "www.",
        ".com/",
        ".cn/",
        "t.me/",
        "t.cn/",
        "dwz.cn",
        "suo.im",
        "bit.ly",
        "tinyurl.com",
        "b23.tv",
        "pan.baidu.com",
        "pan.quark.cn",
        "123pan.com",
        "alipan.com",
        "pan.xunlei.com",
        "lanzou",
        "加微",
        "加v",
        "加vx",
        "vx:",
        "vx：",
        "vx号",
        "v信",
        "微信号",
        "加q",
        "qq群",
        "电报",
        "telegram",
        "私聊领",
        "私信领",
        "二维码",
        "扫码",
        "进群",
    ];
    MARKERS.iter().any(|m| remainder.contains(m))
}


pub(super) fn has_heated_signal(lower_text: &str) -> bool {
    const MARKERS: &[&str] = &[
        "傻逼",
        "脑残",
        "智障",
        "弱智",
        "nmsl",
        "去死",
        "废物",
        "滚蛋",
        "滚出去",
        "妈的",
        "狗东西",
        "嘴臭",
    ];
    if MARKERS.iter().any(|m| lower_text.contains(m)) {
        return true;
    }
    let mut burst = 0u32;
    for ch in lower_text.chars() {
        if matches!(ch, '!' | '！' | '?' | '？') {
            burst += 1;
            if burst >= 3 {
                return true;
            }
        } else {
            burst = 0;
        }
    }
    false
}

pub(super) fn normalize_for_dup(text: &str) -> String {
    sanitize_untrusted_text(text, 200).to_lowercase()
}

pub(super) struct GeneralAnalysisStats {
    pub(super) top_forums: Vec<(String, u32, u32)>,
    pub(super) forum_count: usize,
    pub(super) thread_count: usize,
    pub(super) reply_count: usize,
    pub(super) avg_chars: usize,
    pub(super) peak_hour_cst: Option<u32>,
    pub(super) local_activity_note: String,
    pub(super) timezone: TimezoneInference,
    pub(super) cadence_note: String,
    pub(super) ratio_note: String,
    pub(super) promo_count: usize,
    pub(super) dup_count: usize,
    pub(super) heated_count: usize,
    pub(super) flagged_count: usize,
    risk_hint: AnalysisHintLevel,
    summary: String,
    dimension_scores: Vec<DimensionScoreItem>,
    evidences: Vec<HistoryAnalysisEvidence>,
}

/// 纯客观、零群体/吧名偏见的通用查成分统计速览计算（结合用户 IP 属地推断时区与活动时段）。
pub(super) fn compute_general_stats(posts: &[ContentSnapshot], ip_location: &str) -> GeneralAnalysisStats {
    let timezone = infer_timezone_from_ip_location(ip_location);
    let total = posts.len();
    if total == 0 {
        return GeneralAnalysisStats {
            top_forums: Vec::new(),
            forum_count: 0,
            thread_count: 0,
            reply_count: 0,
            avg_chars: 0,
            peak_hour_cst: None,
            local_activity_note: "暂无有效发言记录".to_string(),
            timezone,
            cadence_note: "暂无发言记录".to_string(),
            ratio_note: "暂无发帖/回复数据".to_string(),
            promo_count: 0,
            dup_count: 0,
            heated_count: 0,
            flagged_count: 0,
            risk_hint: AnalysisHintLevel::None,
            summary: "暂未拉取到近期公开发言记录（对方可能开启了隐私保护或暂无历史动态），可点击「问助手深挖成分」结合其他线索查看。"
                .to_string(),
            dimension_scores: Vec::new(),
            evidences: Vec::new(),
        };
    }

    let mut forum_counts: BTreeMap<String, u32> = BTreeMap::new();
    let mut thread_count = 0usize;
    let mut reply_count = 0usize;
    let mut total_chars = 0usize;
    let mut min_ts = i64::MAX;
    let mut max_ts = i64::MIN;
    let mut norm_freq: BTreeMap<String, usize> = BTreeMap::new();
    let mut norm_texts: Vec<String> = Vec::with_capacity(total);

    for p in posts {
        let name = p.fname.trim();
        if !name.is_empty() {
            *forum_counts.entry(name.to_string()).or_insert(0) += 1;
        }
        let is_thread = p.pid.is_none() || p.floor == Some(1);
        if is_thread {
            thread_count += 1;
        } else {
            reply_count += 1;
        }
        let body = if !p.content.trim().is_empty() {
            &p.content
        } else {
            &p.title
        };
        let norm = normalize_for_dup(body);
        total_chars += norm.chars().count();
        if !norm.is_empty() {
            *norm_freq.entry(norm.clone()).or_insert(0) += 1;
        }
        norm_texts.push(norm);

        let ts = p.created_at.timestamp();
        if ts > 0 {
            min_ts = min_ts.min(ts);
            max_ts = max_ts.max(ts);
        }
    }

    let (peak_hour_cst, _peak_local_est, local_night_pct, local_activity_note) =
        summarize_activity_window(posts, &timezone);

    let forum_count = forum_counts.len();
    let known_forum_total: usize = forum_counts.values().map(|&c| c as usize).sum();
    let mut sorted_forums: Vec<(String, u32)> = forum_counts.into_iter().collect();
    sorted_forums.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top_forums: Vec<(String, u32, u32)> = sorted_forums
        .into_iter()
        .map(|(name, count)| {
            let pct = if known_forum_total > 0 {
                ((count as f64 / known_forum_total as f64) * 100.0).round() as u32
            } else {
                0
            };
            (name, count, pct)
        })
        .collect();

    let avg_chars = (total_chars as f64 / total as f64).round() as usize;
    let reply_pct = ((reply_count as f64 / total as f64) * 100.0).round() as u32;
    let thread_pct = ((thread_count as f64 / total as f64) * 100.0).round() as u32;

    let ratio_note = if reply_pct >= 70 {
        format!("以回复互动为主（{reply_pct}%）")
    } else if thread_pct >= 70 {
        format!("以发主题帖为主（{thread_pct}%）")
    } else {
        format!("发帖 {thread_count} 条、回复 {reply_count} 条")
    };

    let span_hours = if max_ts > min_ts && min_ts != i64::MAX {
        (max_ts - min_ts) as f64 / 3600.0
    } else {
        f64::INFINITY
    };
    let is_burst = (span_hours <= 2.0 && total >= 6) || (span_hours <= 24.0 && total >= 10);
    let high_local_night = total >= 4
        && local_night_pct.is_some_and(|pct| pct >= 40)
        && matches!(timezone.kind, "cst" | "overseas_single");
    let cadence_note = if span_hours <= 2.0 && total >= 6 {
        "短时集中发言".to_string()
    } else if span_hours <= 24.0 && total >= 10 {
        "近期发言节奏集中".to_string()
    } else if high_local_night {
        if timezone.kind == "cst" {
            "估算夜间活跃占比偏高（UTC+8）".to_string()
        } else {
            format!("估算{}当地夜间活跃占比偏高（{}）", timezone.region_label, timezone.tz_label)
        }
    } else if forum_count >= 5 {
        "多吧串门活跃".to_string()
    } else if forum_count == 1 && known_forum_total >= 3 && known_forum_total == total {
        "活动集中在单一贴吧".to_string()
    } else {
        "发言节奏相对平稳".to_string()
    };

    let mut seen_norm = HashSet::new();
    let mut promo_count = 0usize;
    let mut dup_count = 0usize;
    let mut heated_count = 0usize;
    let mut flagged_count = 0usize;
    let mut flagged_evidences: Vec<HistoryAnalysisEvidence> = Vec::new();
    let mut sample_evidences: Vec<HistoryAnalysisEvidence> = Vec::new();

    for (idx, p) in posts.iter().enumerate() {
        let norm = &norm_texts[idx];
        let body = if !p.content.trim().is_empty() {
            &p.content
        } else {
            &p.title
        };
        let snippet = sanitize_untrusted_text(body, MAX_EVIDENCE_SNIPPET_CHARS);
        let lower_haystack = format!("{} {}", p.title, p.content).to_lowercase();

        let mut tags: Vec<String> = Vec::new();
        if has_link_or_promo_signal(&lower_haystack) {
            promo_count += 1;
            tags.push("外链/引流线索".to_string());
        }
        let freq = norm_freq.get(norm).copied().unwrap_or(0);
        let len_chars = norm.chars().count();
        let is_dup_candidate = (len_chars >= 6 && freq >= 2) || (len_chars >= 1 && freq >= 3);
        if is_dup_candidate && !seen_norm.insert(norm.clone()) {
            dup_count += 1;
            tags.push("重复文本".to_string());
        } else if is_dup_candidate {
            seen_norm.insert(norm.clone());
        }
        if has_heated_signal(&lower_haystack) {
            heated_count += 1;
            tags.push("情绪化表达".to_string());
        }

        if !tags.is_empty() {
            flagged_count += 1;
            if flagged_evidences.len() < 6 && !snippet.is_empty() {
                flagged_evidences.push(HistoryAnalysisEvidence {
                    fid: p.fid,
                    fname: sanitize_untrusted_text(&p.fname, 48),
                    tid: p.tid,
                    pid: p.pid,
                    snippet,
                    matched_terms: tags,
                    created_at: p.created_at.timestamp(),
                });
            }
        } else if sample_evidences.len() < 3 && !snippet.is_empty() {
            sample_evidences.push(HistoryAnalysisEvidence {
                fid: p.fid,
                fname: sanitize_untrusted_text(&p.fname, 48),
                tid: p.tid,
                pid: p.pid,
                snippet,
                matched_terms: vec!["近期发言样本".to_string()],
                created_at: p.created_at.timestamp(),
            });
        }
    }

    let evidences = if !flagged_evidences.is_empty() {
        flagged_evidences
    } else {
        sample_evidences
    };

    let weighted_signals =
        promo_count as f64 * 0.45 + dup_count as f64 * 0.25 + heated_count as f64 * 0.35;
    let risk_score = (weighted_signals / 1.5).clamp(0.0, 1.0);
    let risk_hint = if flagged_count == 0 {
        AnalysisHintLevel::None
    } else if promo_count >= 2 || dup_count >= 3 || heated_count >= 3 || risk_score >= 0.72 {
        AnalysisHintLevel::High
    } else if promo_count >= 1 || dup_count >= 2 || heated_count >= 2 || risk_score >= 0.42 {
        AnalysisHintLevel::Medium
    } else {
        AnalysisHintLevel::Low
    };

    let top_text = if top_forums.is_empty() {
        "暂无可识别贴吧".to_string()
    } else {
        let joined = top_forums
            .iter()
            .take(3)
            .map(|(name, _, pct)| format!("{}({pct}%)", display_forum_name(name)))
            .collect::<Vec<_>>()
            .join("、");
        if forum_count > 3 {
            format!("{joined} 等 {forum_count} 个贴吧")
        } else if forum_count > 1 {
            format!("{joined}（共 {forum_count} 个贴吧）")
        } else {
            joined
        }
    };

    let mut signal_parts: Vec<String> = Vec::new();
    if promo_count > 0 {
        signal_parts.push(format!("外链/引流线索 {promo_count} 条"));
    }
    if dup_count > 0 {
        signal_parts.push(format!("重复文本 {dup_count} 条"));
    }
    if heated_count > 0 {
        signal_parts.push(format!("情绪化表达 {heated_count} 条"));
    }
    let risk_note = if signal_parts.is_empty() {
        "未见明显外链、刷屏或冲突信号".to_string()
    } else {
        format!("初筛发现 {}", signal_parts.join("、"))
    };

    let summary = format!(
        "近期采样 {total} 条发言，主要活跃在 {top_text}；{ratio_note}，{cadence_note}（{risk_note}），建议结合下方关键言论进一步查看。"
    );

    let top_forum_ratio = top_forums
        .first()
        .map(|(_, c, _)| (*c as f64 / total as f64).clamp(0.0, 1.0))
        .unwrap_or(0.0);
    let forum_keywords: Vec<String> = top_forums
        .iter()
        .take(5)
        .map(|(n, _, pct)| format!("{}({pct}%)", display_forum_name(n)))
        .collect();

    let mut activity_keywords = vec![ratio_note.clone(), format!("平均 {avg_chars} 字")];
    if let Some(peak) = peak_hour_cst {
        activity_keywords.push(format!("北京时间峰值 {peak:02}:00"));
    }
    if high_local_night && let Some(pct) = local_night_pct {
        if timezone.kind == "cst" {
            activity_keywords.push(format!("夜间活跃 {pct}%（UTC+8）"));
        } else {
            activity_keywords.push(format!("估算{}当地夜间 {pct}%", timezone.region_label));
        }
    } else if matches!(timezone.kind, "multi_timezone" | "unknown") {
        activity_keywords.push(format!("IP时区：{}", timezone.tz_label));
    }
    if forum_count >= 5 {
        activity_keywords.push(format!("多吧串门（{forum_count}个）"));
    } else if is_burst {
        activity_keywords.push(cadence_note.clone());
    } else if forum_count == 1 && total >= 3 {
        activity_keywords.push("单一贴吧集中".to_string());
    }

    let cadence_score: f64 = if is_burst {
        0.75
    } else if forum_count >= 5 || high_local_night {
        0.5
    } else {
        0.25
    };
    let signal_keywords = if signal_parts.is_empty() {
        vec!["未见明显外链、刷屏或冲突信号".to_string()]
    } else {
        signal_parts
    };

    let dimension_scores = vec![
        DimensionScoreItem {
            dimension_id: "general_forums".to_string(),
            label: "主逛圈层".to_string(),
            score: (top_forum_ratio * 100.0).round() / 100.0,
            hit_count: forum_count as u32,
            hint_level: AnalysisHintLevel::None,
            matched_keywords: forum_keywords,
        },
        DimensionScoreItem {
            dimension_id: "general_activity".to_string(),
            label: "活跃特征".to_string(),
            score: (cadence_score * 100.0).round() / 100.0,
            hit_count: total as u32,
            hint_level: if is_burst {
                AnalysisHintLevel::Low
            } else {
                AnalysisHintLevel::None
            },
            matched_keywords: activity_keywords,
        },
        DimensionScoreItem {
            dimension_id: "general_signals".to_string(),
            label: "风险初筛".to_string(),
            score: (risk_score * 100.0).round() / 100.0,
            hit_count: flagged_count as u32,
            hint_level: risk_hint,
            matched_keywords: signal_keywords,
        },
    ];

    GeneralAnalysisStats {
        top_forums,
        forum_count,
        thread_count,
        reply_count,
        avg_chars,
        peak_hour_cst,
        local_activity_note,
        timezone,
        cadence_note,
        ratio_note,
        promo_count,
        dup_count,
        heated_count,
        flagged_count,
        risk_hint,
        summary,
        dimension_scores,
        evidences,
    }
}

/// 第一层纯规则初筛（零模型额度、完全确定性、无任何硬编码群体或吧名偏见）。
/// 当本吧尚未配置专属口径时，自动输出开箱即用的「通用查成分」统计速览。
pub fn run_quick_analysis_pure(
    portrait: &str,
    fid: i64,
    fname: &str,
    profile: &ForumAnalysisProfile,
    posts: &[ContentSnapshot],
) -> HistoryAnalysisResult {
    run_quick_analysis_pure_with_ip(portrait, fid, fname, profile, posts, "")
}

/// 携带目标用户 IP 属地的第一层纯规则初筛，避免未获取 IP 或海外 IP 时误判熬夜作息。
pub fn run_quick_analysis_pure_with_ip(
    portrait: &str,
    fid: i64,
    fname: &str,
    profile: &ForumAnalysisProfile,
    posts: &[ContentSnapshot],
    ip_location: &str,
) -> HistoryAnalysisResult {
    let now = Utc::now();
    let profile_hash = profile.compute_hash();
    let effective_fname = if !fname.trim().is_empty() {
        fname.trim().to_string()
    } else {
        profile.fname.clone()
    };

    if is_general_mode(profile) {
        let general = compute_general_stats(posts, ip_location);
        return HistoryAnalysisResult {
            portrait: portrait.to_string(),
            fid,
            fname: effective_fname,
            profile_hash,
            layer: HistoryAnalysisLayer::Statistical,
            overall_hint: general.risk_hint,
            summary: general.summary,
            dimension_scores: general.dimension_scores,
            evidences: general.evidences,
            exempted_notes: Vec::new(),
            matched_slang_notes: Vec::new(),
            sampled_posts: posts.len() as u32,
            cached: false,
            analyzed_at: now,
            expires_at: now + Duration::hours(L1_CACHE_TTL_HOURS),
        };
    }

    // 统计贴吧活跃分布（按发帖数倒序）
    let mut forum_counts: BTreeMap<String, u32> = BTreeMap::new();
    for p in posts {
        let name = p.fname.trim();
        if !name.is_empty() {
            *forum_counts.entry(name.to_string()).or_insert(0) += 1;
        }
    }
    let mut top_forums: Vec<(String, u32)> = forum_counts.into_iter().collect();
    top_forums.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let enabled_dims: Vec<&AnalysisDimension> =
        profile.dimensions.iter().filter(|d| d.enabled).collect();
    let enabled_exemptions: Vec<&AnalysisExemption> =
        profile.exemptions.iter().filter(|e| e.enabled).collect();

    let mut evidences: Vec<HistoryAnalysisEvidence> = Vec::new();
    let mut dimension_scores: Vec<DimensionScoreItem> = Vec::new();
    let mut exempted_notes: Vec<String> = Vec::new();
    let mut matched_exemption_count = 0usize;

    // 先检查豁免条款命中（纯字面量，不区分大小写）
    let mut exempted_post_indices = HashSet::new();
    for ex in &enabled_exemptions {
        let ex_keywords: Vec<String> = ex
            .keywords
            .iter()
            .map(|k| k.trim().to_lowercase())
            .filter(|k| !k.is_empty())
            .collect();
        if ex_keywords.is_empty() {
            continue;
        }
        let mut ex_hits = 0u32;
        for (idx, p) in posts.iter().enumerate() {
            let haystack = format!("{} {} {}", p.fname, p.title, p.content).to_lowercase();
            if ex_keywords.iter().any(|kw| haystack.contains(kw.as_str())) {
                ex_hits += 1;
                exempted_post_indices.insert(idx);
            }
        }
        if ex_hits > 0 {
            matched_exemption_count += ex_hits as usize;
            let label = if !ex.label.is_empty() {
                ex.label.as_str()
            } else {
                ex.description.as_str()
            };
            exempted_notes.push(format!("命中豁免情形「{label}」（{ex_hits} 条，已适当降权）"));
        }
    }

    // 逐维度统计特征词纯字面量命中
    let mut weighted_sum = 0.0f64;
    let mut total_weight = 0.0f64;
    for dim in &enabled_dims {
        let weight = dim.weight.max(0.1);
        total_weight += weight;
        let keywords: Vec<String> = dim
            .keywords
            .iter()
            .map(|k| k.trim().to_lowercase())
            .filter(|k| !k.is_empty())
            .collect();

        let mut hit_count = 0u32;
        let mut effective_hits = 0.0f64;
        let mut matched_terms: Vec<String> = Vec::new();

        for (idx, p) in posts.iter().enumerate() {
            if keywords.is_empty() {
                break;
            }
            let haystack = format!("{} {} {}", p.fname, p.title, p.content).to_lowercase();
            let mut post_matched_terms: Vec<String> = Vec::new();
            for kw in &keywords {
                if haystack.contains(kw.as_str()) {
                    post_matched_terms.push(kw.clone());
                    if !matched_terms.iter().any(|m| m.eq_ignore_ascii_case(kw)) {
                        matched_terms.push(kw.clone());
                    }
                }
            }
            if !post_matched_terms.is_empty() {
                hit_count += 1;
                let factor = if exempted_post_indices.contains(&idx) {
                    0.35
                } else {
                    1.0
                };
                effective_hits += factor;
                if evidences.len() < 12 {
                    let snippet = sanitize_untrusted_text(
                        if !p.content.trim().is_empty() {
                            &p.content
                        } else {
                            &p.title
                        },
                        MAX_EVIDENCE_SNIPPET_CHARS,
                    );
                    let mut terms_out = post_matched_terms;
                    if exempted_post_indices.contains(&idx) {
                        terms_out.push("豁免降权".to_string());
                    }
                    evidences.push(HistoryAnalysisEvidence {
                        fid: p.fid,
                        fname: sanitize_untrusted_text(&p.fname, 48),
                        tid: p.tid,
                        pid: p.pid,
                        snippet,
                        matched_terms: terms_out,
                        created_at: p.created_at.timestamp(),
                    });
                }
            }
        }

        // 单维度归一化分值（3 次有效命中接近饱和，避免长历史刷分）
        let raw_score = (effective_hits / 3.0).min(1.0);
        let hint_level = score_to_hint(raw_score);
        weighted_sum += raw_score * weight;
        dimension_scores.push(DimensionScoreItem {
            dimension_id: dim.id.clone(),
            label: dim.label.clone(),
            score: (raw_score * 100.0).round() / 100.0,
            hit_count,
            hint_level,
            matched_keywords: matched_terms.into_iter().take(8).collect(),
        });
    }

    let base_score = if total_weight > 0.0 {
        (weighted_sum / total_weight).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let overall_score = if matched_exemption_count > 0 && !posts.is_empty() {
        let exemption_ratio = (matched_exemption_count as f64 / posts.len() as f64).min(1.0);
        (base_score * (1.0 - 0.35 * exemption_ratio)).clamp(0.0, 1.0)
    } else {
        base_score
    };
    let overall_hint = score_to_hint(overall_score);

    let forum_dist_text = if top_forums.is_empty() {
        "暂无可统计的活跃贴吧记录".to_string()
    } else {
        let top = top_forums
            .iter()
            .take(5)
            .map(|(n, c)| format!("{n}({c})"))
            .collect::<Vec<_>>()
            .join("、");
        format!("主要活跃贴吧：{top}")
    };

    let summary = if evidences.is_empty() {
        format!(
            "已完成规则初筛（采样 {} 条）：未命中本吧分析口径中的关键词维度，结果仅供参考。{forum_dist_text}。",
            posts.len()
        )
    } else {
        let mut s = format!(
            "已完成规则初筛（采样 {} 条），整体参考等级为「{}」，命中 {} 条特征证据。{forum_dist_text}。",
            posts.len(),
            hint_cn(overall_hint),
            evidences.len()
        );
        if !exempted_notes.is_empty() {
            s.push_str(" 已按豁免条款对部分内容降权。");
        }
        s.push_str(" 仅供吧务人工复核参考。");
        s
    };

    HistoryAnalysisResult {
        portrait: portrait.to_string(),
        fid,
        fname: effective_fname,
        profile_hash,
        layer: HistoryAnalysisLayer::Statistical,
        overall_hint,
        summary,
        dimension_scores,
        evidences,
        exempted_notes,
        matched_slang_notes: Vec::new(),
        sampled_posts: posts.len() as u32,
        cached: false,
        analyzed_at: now,
        expires_at: now + Duration::hours(L1_CACHE_TTL_HOURS),
    }
}

