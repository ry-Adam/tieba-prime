use chrono::Utc;
use serde::Serialize;
use tieba_prime_domain::ContentSnapshot;

/// 基于 IP 属地推断的时区信息，用于防止将 UTC 误读为北京时间或对海外/跨多时区用户乱判熬夜。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TimezoneInference {
    pub ip_location: String,
    /// "cst" | "overseas_single" | "multi_timezone" | "unknown"
    pub kind: &'static str,
    pub tz_label: String,
    pub region_label: String,
    pub offset_minutes: Option<i32>,
    pub dst_offset_minutes: Option<i32>,
    pub range_min_minutes: Option<i32>,
    pub range_max_minutes: Option<i32>,
    pub can_judge_night_by_cst: bool,
    pub note: String,
}

fn clean_ip_location(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for prefix in ["IP属地：", "IP属地:", "ip属地：", "ip属地:", "属地：", "属地:", "IP:", "ip:"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
        }
    }
    s
}

/// 根据贴吧 IP 属地推断时区类别与偏移范围。
pub fn infer_timezone_from_ip_location(raw_ip_location: &str) -> TimezoneInference {
    let cleaned = clean_ip_location(raw_ip_location);
    if cleaned.is_empty()
        || matches!(
            cleaned.as_str(),
            "未知" | "无" | "暂无" | "-" | "--" | "unknown" | "UNKNOWN"
        )
    {
        return TimezoneInference {
            ip_location: cleaned,
            kind: "unknown",
            tz_label: "未知（按北京时间 UTC+8 统计）".to_string(),
            region_label: "未知地区".to_string(),
            offset_minutes: None,
            dst_offset_minutes: None,
            range_min_minutes: None,
            range_max_minutes: None,
            can_judge_night_by_cst: false,
            note: "以北京时间（UTC+8）统计，未获取有效 IP 属地，无法确定当地时间；需留意跨时区或代理/VPN 偏差，不可直接按北京时间判定熬夜。".to_string(),
        };
    }

    // 跨多时区国家（优先判断，严禁武断给出单一夜间占比）
    const MULTI_ZONES: &[(&str, &str, &str, i32, i32, &str)] = &[
        (
            "美国",
            "美国",
            "UTC-8~UTC-5",
            -480,
            -300,
            "跨多时区（本土标准时 UTC-8~UTC-5，夏令时约 UTC-7~UTC-4，阿拉斯加/夏威夷更西）；不可直接按北京时间判定熬夜，也不可武断给出单一夜间占比。",
        ),
        (
            "加拿大",
            "加拿大",
            "UTC-8~UTC-3.5",
            -480,
            -210,
            "跨多时区（标准时 UTC-8~UTC-3.5，部分地区夏令时再加 1 小时）；不可直接按北京时间判定熬夜，也不可武断给出单一夜间占比。",
        ),
        (
            "澳大利亚",
            "澳大利亚",
            "UTC+8~UTC+11",
            480,
            660,
            "跨多时区（UTC+8~UTC+11，部分州实行夏令时）；不可直接按北京时间判定熬夜，也不可武断给出单一夜间占比。",
        ),
        (
            "澳洲",
            "澳大利亚",
            "UTC+8~UTC+11",
            480,
            660,
            "跨多时区（UTC+8~UTC+11，部分州实行夏令时）；不可直接按北京时间判定熬夜，也不可武断给出单一夜间占比。",
        ),
        (
            "俄罗斯",
            "俄罗斯",
            "UTC+2~UTC+12",
            120,
            720,
            "跨多时区（UTC+2~UTC+12）；不可直接按北京时间判定熬夜，也不可武断给出单一夜间占比。",
        ),
        (
            "巴西",
            "巴西",
            "UTC-5~UTC-3",
            -300,
            -180,
            "跨多时区（UTC-5~UTC-3）；不可直接按北京时间判定熬夜，也不可武断给出单一夜间占比。",
        ),
    ];
    for (kw, region, tz_label, min_m, max_m, detail) in MULTI_ZONES {
        if cleaned.contains(kw) {
            return TimezoneInference {
                ip_location: cleaned,
                kind: "multi_timezone",
                tz_label: (*tz_label).to_string(),
                region_label: (*region).to_string(),
                offset_minutes: None,
                dst_offset_minutes: None,
                range_min_minutes: Some(*min_m),
                range_max_minutes: Some(*max_m),
                can_judge_night_by_cst: false,
                note: format!("IP 属地为{region}，{detail}同时需留意代理/VPN 可能性。"),
            };
        }
    }

    // 单时区 UTC+8（中国大陆各省市、港澳台及新马菲）
    const UTC8_REGIONS: &[&str] = &[
        "北京", "上海", "天津", "重庆", "河北", "山西", "辽宁", "吉林", "黑龙江", "江苏",
        "浙江", "安徽", "福建", "江西", "山东", "河南", "湖北", "湖南", "广东", "海南",
        "四川", "贵州", "云南", "陕西", "甘肃", "青海", "台湾", "内蒙古", "广西", "西藏",
        "宁夏", "新疆", "香港", "澳门", "新加坡", "马来西亚", "菲律宾",
    ];
    if UTC8_REGIONS.iter().any(|r| cleaned.contains(r)) || cleaned == "中国" {
        return TimezoneInference {
            ip_location: cleaned.clone(),
            kind: "cst",
            tz_label: "UTC+8".to_string(),
            region_label: cleaned,
            offset_minutes: Some(480),
            dst_offset_minutes: None,
            range_min_minutes: Some(480),
            range_max_minutes: Some(480),
            can_judge_night_by_cst: true,
            note: "该 IP 属地通常使用 UTC+8（与北京时间一致），仍需留意代理/VPN 或旅居跨时区可能。".to_string(),
        };
    }

    // 海外单/主时区（先匹配「印度尼西亚/印尼」再匹配「印度」，避免子串误伤）
    if cleaned.contains("印度尼西亚") || cleaned.contains("印尼") {
        let is_west_explicit = cleaned.contains("印尼西部") || cleaned.contains("雅加达");
        let note = if is_west_explicit {
            "估算按印尼西部 UTC+7（比北京时间晚 1 小时），不可直接按北京时间判定熬夜；需留意代理/VPN 可能。"
        } else {
            "印尼以西部人口区 UTC+7 为主（中部 UTC+8、东部 UTC+9），估算优先按 UTC+7 换算，不可直接按北京时间判定熬夜；需留意多时区与代理/VPN 可能。"
        };
        return TimezoneInference {
            ip_location: cleaned,
            kind: "overseas_single",
            tz_label: "UTC+7".to_string(),
            region_label: "印尼西部".to_string(),
            offset_minutes: Some(420),
            dst_offset_minutes: None,
            range_min_minutes: Some(420),
            range_max_minutes: Some(420),
            can_judge_night_by_cst: false,
            note: note.to_string(),
        };
    }

    const OVERSEAS_FIXED: &[(&str, &str, &str, i32)] = &[
        ("日本", "日本", "UTC+9", 540),
        ("韩国", "韩国", "UTC+9", 540),
        ("泰国", "泰国", "UTC+7", 420),
        ("越南", "越南", "UTC+7", 420),
        ("柬埔寨", "柬埔寨", "UTC+7", 420),
        ("老挝", "老挝", "UTC+7", 420),
        ("印度", "印度", "UTC+5:30", 330),
        ("阿联酋", "阿联酋", "UTC+4", 240),
        ("迪拜", "迪拜", "UTC+4", 240),
    ];
    for (kw, region, tz_label, offset_m) in OVERSEAS_FIXED {
        if cleaned.contains(kw) {
            return TimezoneInference {
                ip_location: cleaned,
                kind: "overseas_single",
                tz_label: (*tz_label).to_string(),
                region_label: (*region).to_string(),
                offset_minutes: Some(*offset_m),
                dst_offset_minutes: None,
                range_min_minutes: Some(*offset_m),
                range_max_minutes: Some(*offset_m),
                can_judge_night_by_cst: false,
                note: format!(
                    "IP 属地为{region}（{tz_label}），需换算为当地时间理解作息，不可直接按北京时间判定熬夜；同时需留意代理/VPN 可能。"
                ),
            };
        }
    }

    const OVERSEAS_DST: &[(&str, &str, &str, i32, i32)] = &[
        ("英国", "英国", "UTC+0/+1", 0, 60),
        ("爱尔兰", "爱尔兰", "UTC+0/+1", 0, 60),
        ("葡萄牙", "葡萄牙", "UTC+0/+1", 0, 60),
        ("德国", "德国", "UTC+1/+2", 60, 120),
        ("法国", "法国", "UTC+1/+2", 60, 120),
        ("意大利", "意大利", "UTC+1/+2", 60, 120),
        ("西班牙", "西班牙", "UTC+1/+2", 60, 120),
        ("荷兰", "荷兰", "UTC+1/+2", 60, 120),
        ("比利时", "比利时", "UTC+1/+2", 60, 120),
        ("瑞士", "瑞士", "UTC+1/+2", 60, 120),
        ("奥地利", "奥地利", "UTC+1/+2", 60, 120),
        ("瑞典", "瑞典", "UTC+1/+2", 60, 120),
        ("挪威", "挪威", "UTC+1/+2", 60, 120),
        ("丹麦", "丹麦", "UTC+1/+2", 60, 120),
        ("波兰", "波兰", "UTC+1/+2", 60, 120),
        ("捷克", "捷克", "UTC+1/+2", 60, 120),
        ("匈牙利", "匈牙利", "UTC+1/+2", 60, 120),
        ("新西兰", "新西兰", "UTC+12/+13", 720, 780),
    ];
    for (kw, region, tz_label, std_m, dst_m) in OVERSEAS_DST {
        if cleaned.contains(kw) {
            return TimezoneInference {
                ip_location: cleaned,
                kind: "overseas_single",
                tz_label: (*tz_label).to_string(),
                region_label: (*region).to_string(),
                offset_minutes: Some(*std_m),
                dst_offset_minutes: Some(*dst_m),
                range_min_minutes: Some(*std_m),
                range_max_minutes: Some(*dst_m),
                can_judge_night_by_cst: false,
                note: format!(
                    "IP 属地为{region}（{tz_label}，冬/夏令时差异），需按当地时区结合季节判断，不可直接按北京时间判定熬夜；同时需留意代理/VPN 可能。"
                ),
            };
        }
    }

    TimezoneInference {
        ip_location: cleaned.clone(),
        kind: "unknown",
        tz_label: "未收录（按北京时间 UTC+8 统计）".to_string(),
        region_label: cleaned.clone(),
        offset_minutes: None,
        dst_offset_minutes: None,
        range_min_minutes: None,
        range_max_minutes: None,
        can_judge_night_by_cst: false,
        note: format!(
            "IP 属地「{cleaned}」暂无固定时区映射，以北京时间（UTC+8）统计，无法确认当地时间；不可直接按北京时间判定熬夜，并需留意代理/VPN 偏差。"
        ),
    }
}

/// 将 UTC 时间戳显式格式化为北京时间字符串，避免向 LLM 暴露易被误读的裸 `...Z`。
pub fn format_timestamp_cst(ts: chrono::DateTime<Utc>) -> String {
    let offset = chrono::FixedOffset::east_opt(8 * 3600).expect("valid UTC+8 offset");
    format!("{} (UTC+8)", ts.with_timezone(&offset).format("%Y-%m-%d %H:%M"))
}

/// 将 UTC 时间戳格式化为明确北京时间，并在已知海外/多时区 IP 时附注估算当地时间。
pub fn format_timestamp_with_ip(
    ts: chrono::DateTime<Utc>,
    tz: &TimezoneInference,
) -> (String, Option<String>) {
    let cst = format_timestamp_cst(ts);
    let local_note = match tz.kind {
        "overseas_single" => match (tz.offset_minutes, tz.dst_offset_minutes) {
            (Some(std_m), None) => chrono::FixedOffset::east_opt(std_m * 60).map(|off| {
                format!(
                    "估算{}当地 {} ({})",
                    tz.region_label,
                    ts.with_timezone(&off).format("%Y-%m-%d %H:%M"),
                    tz.tz_label
                )
            }),
            (Some(std_m), Some(dst_m)) => {
                match (
                    chrono::FixedOffset::east_opt(std_m * 60),
                    chrono::FixedOffset::east_opt(dst_m * 60),
                ) {
                    (Some(off_std), Some(off_dst)) => Some(format!(
                        "估算{}当地 {}~{} ({})",
                        tz.region_label,
                        ts.with_timezone(&off_std).format("%m-%d %H:%M"),
                        ts.with_timezone(&off_dst).format("%m-%d %H:%M"),
                        tz.tz_label
                    )),
                    _ => None,
                }
            }
            _ => None,
        },
        "multi_timezone" => match (tz.range_min_minutes, tz.range_max_minutes) {
            (Some(min_m), Some(max_m)) => match (
                chrono::FixedOffset::east_opt(min_m * 60),
                chrono::FixedOffset::east_opt(max_m * 60),
            ) {
                (Some(off_min), Some(off_max)) => Some(format!(
                    "估算{}当地 {}~{} ({})",
                    tz.region_label,
                    ts.with_timezone(&off_min).format("%m-%d %H:%M"),
                    ts.with_timezone(&off_max).format("%m-%d %H:%M"),
                    tz.tz_label
                )),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    (cst, local_note)
}

fn shift_hour(cst_hour: u32, delta_minutes: i32) -> u32 {
    let base_minutes = (cst_hour as i32) * 60;
    let target_minutes = (base_minutes + delta_minutes - 480).rem_euclid(1440);
    (target_minutes / 60) as u32
}

/// 汇总发帖列表的北京时间峰值与结合 IP 属地的当地活跃时段说明。
pub fn summarize_activity_window(
    posts: &[ContentSnapshot],
    tz: &TimezoneInference,
) -> (Option<u32>, Option<u32>, Option<u32>, String) {
    let mut cst_hours = [0u32; 24];
    let mut local_night_count = 0usize;
    let mut valid_count = 0usize;
    let single_fixed_offset = match (tz.kind, tz.offset_minutes, tz.dst_offset_minutes) {
        ("cst", Some(m), None) | ("overseas_single", Some(m), None) => Some(m),
        _ => None,
    };

    for p in posts {
        let ts = p.created_at.timestamp();
        if ts <= 0 {
            continue;
        }
        valid_count += 1;
        let cst_h = (ts + 8 * 3600).rem_euclid(86400) / 3600;
        cst_hours[cst_h as usize] += 1;
        if let Some(off_m) = single_fixed_offset {
            let local_h = (ts + (off_m as i64) * 60).rem_euclid(86400) / 3600;
            if !(6..23).contains(&local_h) {
                local_night_count += 1;
            }
        }
    }

    if valid_count == 0 {
        return (None, None, None, "暂无有效发帖时间戳，无法推断活跃时段".to_string());
    }

    let peak_cst = (0u32..24)
        .max_by_key(|&h| (cst_hours[h as usize], 24 - h))
        .unwrap_or(0);
    let local_night_pct = single_fixed_offset
        .map(|_| ((local_night_count as f64 / valid_count as f64) * 100.0).round() as u32);
    let peak_local_est = single_fixed_offset.map(|m| shift_hour(peak_cst, m));

    let note = match tz.kind {
        "cst" => format!(
            "北京时间（UTC+8）峰值约 {peak_cst:02}:00，夜间（23:00-05:59）占比 {}%（按 IP 属地 {} 为 UTC+8，仍需留意代理/VPN 偏差）",
            local_night_pct.unwrap_or(0),
            tz.region_label
        ),
        "overseas_single" => match (tz.offset_minutes, tz.dst_offset_minutes) {
            (Some(std_m), None) => {
                let lp = shift_hour(peak_cst, std_m);
                format!(
                    "北京时间峰值约 {peak_cst:02}:00，换算估算{}当地约 {lp:02}:00（{}）；估算当地夜间占比 {}%（需留意代理/VPN 偏差，不可直接按北京时间判定熬夜）",
                    tz.region_label,
                    tz.tz_label,
                    local_night_pct.unwrap_or(0)
                )
            }
            (Some(std_m), Some(dst_m)) => {
                let h_std = shift_hour(peak_cst, std_m);
                let h_dst = shift_hour(peak_cst, dst_m);
                format!(
                    "北京时间峰值约 {peak_cst:02}:00，换算估算{}当地约 {h_std:02}:00~{h_dst:02}:00（{}）；需结合季节与代理/VPN 偏差判断，不可直接按北京时间判定熬夜",
                    tz.region_label, tz.tz_label
                )
            }
            _ => format!(
                "北京时间峰值约 {peak_cst:02}:00（{}，不可直接按北京时间判定熬夜）",
                tz.tz_label
            ),
        },
        "multi_timezone" => match (tz.range_min_minutes, tz.range_max_minutes) {
            (Some(min_m), Some(max_m)) => {
                let h_min = shift_hour(peak_cst, min_m);
                let h_max = shift_hour(peak_cst, max_m);
                format!(
                    "北京时间峰值约 {peak_cst:02}:00，对应{}各时区约 {h_min:02}:00~{h_max:02}:00（{}）；因跨多时区且可能存在代理/VPN 偏差，不判定单一夜间占比或是否熬夜",
                    tz.region_label, tz.tz_label
                )
            }
            _ => format!(
                "北京时间峰值约 {peak_cst:02}:00（{} 跨多时区，不判定单一夜间占比）",
                tz.region_label
            ),
        },
        _ => format!(
            "以北京时间（UTC+8）统计峰值约 {peak_cst:02}:00（未获取有效或可映射的 IP 属地，无法确定当地时间，不可直接据此判定熬夜）"
        ),
    };

    (Some(peak_cst), peak_local_est, local_night_pct, note)
}

