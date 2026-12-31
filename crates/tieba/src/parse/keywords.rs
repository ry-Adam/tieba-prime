use super::*;

/// 解析 `/mo/q/bawu/getKeywordsResultList` 与 `getKeywordsHistoryList` 响应。
pub fn keyword_identify_page(v: &Value, page: u32) -> Result<KeywordIdentifyPage> {
    let data = &v["data"];
    if !data.is_object() {
        return Err(TiebaError::Protocol("关键词识别结果"));
    }
    let list = data["match_list"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let mut items = Vec::with_capacity(list.len());
    for row in list {
        let raw_type = num(&row["type"]) as i32;
        let is_floor = num(&row["is_floor"]) != 0;
        let item_type = if raw_type == 2 && is_floor {
            3
        } else {
            raw_type
        };
        let thread_info = &row["thread_info"];
        let post_info = &row["post_info"];
        let sub_post_info = &row["sub_post_info"];
        let thread_id = num(&row["thread_id"]).max(num(&thread_info["id"]));
        let post_id = num(&row["post_id"]).max(num(&post_info["id"]));
        let sub_post_id = num(&row["sub_post_id"]).max(num(&sub_post_info["id"]));
        let title = string(&thread_info["title"]);
        let content = match item_type {
            3 => first_text(&[
                &sub_post_info["abstract"],
                &sub_post_info["content"],
                &post_info["abstract"],
                &thread_info["abstract"],
            ]),
            2 => first_text(&[
                &post_info["abstract"],
                &post_info["content"],
                &thread_info["abstract"],
            ]),
            _ => first_text(&[&thread_info["abstract"], &thread_info["content"]]),
        };
        let author_name = match item_type {
            3 => first_text(&[
                &sub_post_info["user_name"],
                &post_info["user_name"],
                &thread_info["user_name"],
            ]),
            2 => first_text(&[&post_info["user_name"], &thread_info["user_name"]]),
            _ => first_text(&[&thread_info["user_name"], &row["user_name"]]),
        };
        let author_portrait = clean_portrait(&first_text(&[
            &sub_post_info["portrait"],
            &post_info["portrait"],
            &thread_info["portrait"],
            &row["portrait"],
        ]));
        let keywords = row["keywords"]
            .as_array()
            .into_iter()
            .flatten()
            .map(string)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let deal_obj = &row["deal_info"];
        let raw_deal_info = if deal_obj.is_null() {
            String::new()
        } else if let Some(s) = deal_obj.as_str() {
            s.to_string()
        } else {
            serde_json::to_string(deal_obj).unwrap_or_default()
        };
        let deal_status = num(&row["deal_status"]).max(num(&deal_obj["deal_status"])) as i32;
        let deal_type = num(&row["deal_type"]).max(num(&deal_obj["deal_type"])) as i32;
        let operator_name = first_text(&[
            &row["operator_name"],
            &row["operate_man"],
            &deal_obj["operator_name"],
            &deal_obj["operate_man"],
            &deal_obj["user_name"],
        ]);
        items.push(KeywordIdentifyItem {
            thread_id,
            post_id,
            sub_post_id,
            item_type,
            title,
            content,
            author_name,
            author_portrait,
            create_time: first_text(&[&row["time"], &row["create_time"]]),
            keywords,
            deal_status,
            deal_type,
            operator_name,
            raw_deal_info,
        });
    }
    let tbs = {
        let s = string(&data["tbs"]);
        (!s.trim().is_empty()).then_some(s)
    };
    let parsed_total = num(&data["total"]).max(0);
    let total = parsed_total.max(items.len() as i64);
    Ok(KeywordIdentifyPage {
        items,
        has_more: num(&data["has_more"]) != 0,
        total,
        page,
        tbs,
    })
}

/// 解析 `/mo/q/bawu/autoManagementInfo` 响应。
pub fn keyword_auto_config(v: &Value) -> Result<KeywordAutoConfig> {
    let data = &v["data"];
    if !data.is_object() {
        return Err(TiebaError::Protocol("关键词配置"));
    }
    let parse_list = |arr: &Value| -> Vec<String> {
        arr.as_array()
            .into_iter()
            .flatten()
            .map(string)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    Ok(KeywordAutoConfig {
        keywords_list: parse_list(&data["keywords_list"]),
        low_keywords_list: parse_list(&data["low_keywords_list"]),
    })
}

