use super::*;

/// 解析 `/c/f/forum/getforumlist` 返回的全量关注吧与签到状态快照。
pub fn sign_forum_list(v: &Value) -> Result<SignForumListSnapshot> {
    if let Some(raw_code) = v.get("error_code") {
        let code = string(raw_code)
            .parse::<i64>()
            .map_err(|_| TiebaError::Protocol("签到关注列表状态码"))?;
        if code != 0 {
            return Err(TiebaError::remote(code));
        }
    }
    let raw_step = num(&v["msign_step_num"]);
    let msign_step_num = if raw_step <= 0 {
        50
    } else {
        raw_step.clamp(1, 50) as u32
    };
    let mut forums = Vec::new();
    let collect_item = |item: &Value, out: &mut Vec<SignForumItem>| {
        if !item.is_object() {
            return;
        }
        let fid = num(&item["forum_id"]).max(num(&item["fid"])).max(num(&item["id"]));
        let fname = ["forum_name", "fname", "name"]
            .into_iter()
            .map(|k| string(&item[k]))
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        if fid <= 0 || fname.is_empty() {
            return;
        }
        let is_sign_in = ["is_sign_in", "is_sign", "is_signed", "signed"]
            .into_iter()
            .any(|k| num(&item[k]) != 0);
        let user_level = ["user_level", "level_id", "level"]
            .into_iter()
            .map(|k| num(&item[k]))
            .find(|&n| n > 0)
            .unwrap_or(0)
            .max(0) as u32;
        let user_exp = ["user_exp", "cur_score"]
            .into_iter()
            .map(|k| num(&item[k]))
            .find(|&n| n > 0)
            .unwrap_or(0)
            .max(0);
        let need_exp = ["need_exp", "levelup_score"]
            .into_iter()
            .map(|k| num(&item[k]))
            .find(|&n| n > 0)
            .unwrap_or(0)
            .max(0);
        let cont_sign_num = ["cont_sign_num", "sign_days", "c_sign_num"]
            .into_iter()
            .map(|k| num(&item[k]))
            .find(|&n| n > 0)
            .unwrap_or(0)
            .max(0) as u32;
        let user_level_name = ["user_level_name", "level_name"]
            .into_iter()
            .map(|k| string(&item[k]))
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        out.push(SignForumItem {
            fid,
            fname,
            is_sign_in,
            user_level,
            user_exp,
            need_exp,
            cont_sign_num,
            avatar: string(&item["avatar"]),
            user_level_name,
        });
    };
    match v.get("forum_info") {
        Some(Value::Array(list)) => {
            for item in list {
                collect_item(item, &mut forums);
            }
        }
        Some(Value::Object(map)) => {
            // 兼容真实上游返回对象形态：单吧对象，或 {"non-gconforum": [...], "gconforum": [...]} / 映射表
            if map.contains_key("forum_id") || map.contains_key("fid") {
                collect_item(&v["forum_info"], &mut forums);
            } else {
                for val in map.values() {
                    match val {
                        Value::Array(list) => {
                            for item in list {
                                collect_item(item, &mut forums);
                            }
                        }
                        Value::Object(_) => collect_item(val, &mut forums),
                        _ => {}
                    }
                }
            }
        }
        _ => {}
    }
    Ok(SignForumListSnapshot {
        can_use: num(&v["can_use"]) != 0,
        msign_step_num,
        svip_is_sign: num(&v["svip_is_sign"]) != 0,
        today_exp: num(&v["today_exp"]).max(0),
        forums,
    })
}

/// 解析 `/c/c/forum/msign` 批量签到响应，返回领域层 `tieba_prime_domain::sign::SignForumOutcome`。
pub fn msign_outcomes(
    v: &Value,
    requested_fids: &[i64],
) -> Result<Vec<tieba_prime_domain::sign::SignForumOutcome>> {
    let top_code = v
        .get("error_code")
        .or_else(|| v.get("no"))
        .or_else(|| v.get("errno"))
        .map(string)
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let info_list = v["info"].as_array();
    if top_code != 0 && info_list.is_none_or(Vec::is_empty) {
        return Err(TiebaError::remote(top_code));
    }

    let mut seen = std::collections::HashSet::new();
    let mut outcomes = Vec::new();
    if let Some(list) = info_list {
        for item in list {
            let fid = num(&item["forum_id"]).max(num(&item["fid"]));
            if fid <= 0 {
                continue;
            }
            seen.insert(fid);
            let fname = {
                let s = string(&item["forum_name"]);
                if !s.is_empty() {
                    s
                } else {
                    string(&item["fname"])
                }
            };
            let err_obj = &item["error"];
            let err_no = if err_obj.is_object() {
                string(&err_obj["errno"]).parse::<i64>().unwrap_or(0)
            } else {
                0
            };
            let err_text = if err_obj.is_object() {
                let usermsg = string(&err_obj["usermsg"]);
                if !usermsg.is_empty() {
                    usermsg
                } else {
                    string(&err_obj["errmsg"])
                }
            } else {
                String::new()
            };
            let signed = num(&item["signed"]) != 0;
            let is_on = item.get("is_on").map(|x| num(x) != 0).unwrap_or(true);
            let is_filter = num(&item["is_filter"]) != 0;
            let exp_gained = [
                num(&item["exp_gained"]),
                num(&item["sign_bonus_point"]),
                num(&item["user_info"]["sign_bonus_point"]),
                num(&item["cur_score_add"]),
            ]
            .into_iter()
            .find(|&x| x > 0)
            .unwrap_or(0);
            let lower_msg = err_text.to_ascii_lowercase();
            let marked_already = num(&item["already_signed"]) != 0
                || err_no == 160002
                || err_text.contains("已签")
                || lower_msg.contains("already");

            let (ok, already_signed, message) = if marked_already {
                (true, true, "今日已签到".to_string())
            } else if err_no == 0 && signed {
                (true, false, "签到成功".to_string())
            } else if err_no == 0 && is_filter {
                (false, false, "该吧暂不参与批量签到".to_string())
            } else if err_no == 0 && !is_on {
                (false, false, "该吧暂不支持一键签到".to_string())
            } else if err_no != 0 {
                let msg = if !err_text.is_empty() {
                    format!("签到未能完成：{err_text}（错误码 {err_no}）")
                } else {
                    format!("签到未能完成（错误码 {err_no}）")
                };
                (false, false, msg)
            } else {
                let msg = if !err_text.is_empty() {
                    err_text
                } else {
                    "未完成批量签到".to_string()
                };
                (false, false, msg)
            };

            outcomes.push(tieba_prime_domain::sign::SignForumOutcome {
                fid,
                fname,
                ok,
                already_signed,
                exp_gained,
                message,
            });
        }
    }

    for &fid in requested_fids {
        if fid > 0 && seen.insert(fid) {
            outcomes.push(tieba_prime_domain::sign::SignForumOutcome {
                fid,
                fname: String::new(),
                ok: false,
                already_signed: false,
                exp_gained: 0,
                message: "接口未返回该吧签到结果".to_string(),
            });
        }
    }
    Ok(outcomes)
}

