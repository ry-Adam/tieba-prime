//! Moderation, loop/batch ban, blacklist, review queue, and thread-op assistant tool dispatch.

use super::*;

impl ServerAssistantExecutor {
    pub(super) async fn dispatch_moderation(&self, tool_name: &str, args: Value) -> Result<(String, Value)> {
        let s = &self.state;
        match tool_name {
            "set_user_note" => {
                let portrait = args
                    .get("portrait")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少用户标识"))?;
                let mut note = s.store.get_user_note(portrait).await?.unwrap_or_else(|| {
                    UserLocalNote {
                        portrait: portrait.to_string(),
                        alias: String::new(),
                        tags: Vec::new(),
                        color: "#64748b".to_string(),
                        is_whitelisted: false,
                        memo: String::new(),
                        violation_count: 0,
                        updated_at: Utc::now(),
                    }
                });
                if let Some(a) = args.get("alias").and_then(Value::as_str) {
                    note.alias = a.to_string();
                }
                if let Some(m) = args.get("memo").and_then(Value::as_str) {
                    note.memo = m.to_string();
                }
                if let Some(tags) = args.get("tags").and_then(Value::as_array) {
                    note.tags = tags
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect();
                }
                note.updated_at = Utc::now();
                s.store.upsert_user_note(&note).await?;
                s.user_card_cache.invalidate_user(&note.portrait, None);
                Ok(("已更新用户备注".to_string(), serde_json::to_value(note)?))
            }
            "toggle_whitelist" => {
                let portrait = args
                    .get("portrait")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少用户标识"))?;
                let enabled = args
                    .get("is_whitelisted")
                    .or_else(|| args.get("enabled"))
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let mut note = s.store.get_user_note(portrait).await?.unwrap_or_else(|| {
                    UserLocalNote {
                        portrait: portrait.to_string(),
                        alias: String::new(),
                        tags: Vec::new(),
                        color: "#10b981".to_string(),
                        is_whitelisted: false,
                        memo: String::new(),
                        violation_count: 0,
                        updated_at: Utc::now(),
                    }
                });
                note.is_whitelisted = enabled;
                note.updated_at = Utc::now();
                s.store.upsert_user_note(&note).await?;
                s.user_card_cache.invalidate_user(&note.portrait, None);
                Ok((
                    if enabled {
                        "已加入本地白名单"
                    } else {
                        "已移出本地白名单"
                    }
                    .to_string(),
                    serde_json::to_value(note)?,
                ))
            }
            "block_user" => {
                let target = args
                    .get("target")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少目标用户"))?
                    .to_string();
                let fids: Vec<i64> = if let Some(arr) = args.get("fids").and_then(Value::as_array) {
                    arr.iter().filter_map(Value::as_i64).collect()
                } else if let Some(fid) = args.get("fid").and_then(Value::as_i64) {
                    vec![fid]
                } else {
                    Vec::new()
                };
                let day = args.get("day").and_then(Value::as_u64).unwrap_or(1) as u32;
                let reason = args
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("违反吧规")
                    .to_string();
                let req = BlockRequest {
                    account_id: None,
                    fids,
                    target,
                    day,
                    reason,
                    flag_mode: None,
                    also_add_loop_ban: args.get("also_add_loop_ban").and_then(Value::as_bool),
                    loop_interval_hours: None,
                };
                let res = s.execute_block_request(&req, "assistant").await?;
                let ok_count = res.iter().filter(|r| r.ok).count();
                let summary = format!("封禁执行结果：{ok_count}/{} 个贴吧成功", res.len());
                if ok_count == 0 {
                    // CR-73: 全败必须返回错误，严禁伪装为成功回执
                    let reasons = res
                        .iter()
                        .map(|r| format!("{}：{}", r.fname, r.message))
                        .collect::<Vec<_>>()
                        .join("；");
                    return Err(anyhow!("{summary}（{reasons}）"));
                }
                Ok((summary, serde_json::to_value(res)?))
            }
            "unblock_user" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少 fid"))?;
                let user_id_opt = args.get("user_id").and_then(Value::as_i64);
                let target_opt = args
                    .get("target")
                    .or_else(|| args.get("portrait"))
                    .and_then(Value::as_str);
                let (_, bduss, stoken) = s.auth_tuple(None, true).await?;
                let (uid, portrait, label) = if let Some(target) = target_opt {
                    let user = s.tieba.resolve_user(target, &bduss).await?;
                    if let Some(explicit_uid) = user_id_opt
                        && explicit_uid > 0
                        && user.user_id > 0
                        && explicit_uid != user.user_id
                    {
                        return Err(anyhow!("目标 user_id 与 target 解析结果不一致，已拒绝解封"));
                    }
                    (user.user_id, user.portrait, user.nick_name)
                } else if let Some(uid) = user_id_opt.filter(|v| *v > 0) {
                    (uid, String::new(), uid.to_string())
                } else {
                    return Err(anyhow!("缺少目标用户标识（target / portrait / user_id）"));
                };
                s.tieba
                    .unblock(&bduss, stoken.as_deref(), fid, uid, &portrait)
                    .await?;
                s.record_audit("assistant", "unblock_user", &label, true, "解封成功")
                    .await;
                Ok((format!("已解封 {label}"), json!({ "unblocked": true })))
            }
            "delete_thread" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let tid = args.get("tid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 tid"))?;
                let (_, bduss, stoken) = s.auth_tuple(None, true).await?;
                s.tieba
                    .del_thread(&bduss, stoken.as_deref(), fid, tid)
                    .await?;
                s.record_audit("assistant", "delete_thread", &tid.to_string(), true, "已删帖")
                    .await;
                Ok((format!("已删除主题帖 {tid}"), json!({ "deleted": true })))
            }
            "delete_post" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let tid = args.get("tid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 tid"))?;
                let pid = args.get("pid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 pid"))?;
                if args
                    .get("also_block_days")
                    .and_then(Value::as_u64)
                    .is_some_and(|d| d > 0)
                {
                    // CR-72: 禁止静默忽略 also_block_days 导致仅删楼却回执全成
                    return Err(anyhow!(
                        "助手 delete_post 暂不支持同时封禁（also_block_days），请分别执行删楼与封禁操作"
                    ));
                }
                let (_, bduss, stoken) = s.auth_tuple(None, true).await?;
                s.tieba
                    .del_post(&bduss, stoken.as_deref(), fid, tid, pid)
                    .await?;
                s.record_audit("assistant", "delete_post", &pid.to_string(), true, "已删楼")
                    .await;
                Ok((format!("已删除回复 {pid}"), json!({ "deleted": true })))
            }
            "recover_content" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let tid = args.get("tid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 tid"))?;
                let pid = args.get("pid").and_then(Value::as_i64);
                let (_, bduss, stoken) = s.auth_tuple(None, true).await?;
                if let Some(pid) = pid {
                    s.tieba
                        .recover_post(&bduss, stoken.as_deref(), fid, tid, pid)
                        .await?;
                } else {
                    s.tieba
                        .recover_thread(&bduss, stoken.as_deref(), fid, tid)
                        .await?;
                }
                Ok(("已恢复内容".to_string(), json!({ "recovered": true })))
            }
            "handle_appeal" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let mut ids: Vec<i64> = args
                    .get("appeal_ids")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                if ids.is_empty()
                    && let Some(single) = args.get("appeal_id").and_then(Value::as_i64)
                {
                    ids.push(single);
                }
                if ids.is_empty() {
                    return Err(anyhow!("缺少申诉单 ID（appeal_id 或 appeal_ids）"));
                }
                let refuse = if let Some(r) = args.get("refuse").and_then(Value::as_bool) {
                    r
                } else if let Some(approve) = args.get("approve").and_then(Value::as_bool) {
                    !approve
                } else {
                    false
                };
                let (_, bduss, stoken) = s.auth_tuple(None, true).await?;
                s.tieba
                    .handle_unblock_appeals(&bduss, stoken.as_deref(), fid, &ids, refuse)
                    .await?;
                s.invalidate_moderation_reminders_async().await;
                Ok(("已处理解封申诉".to_string(), json!({ "handled": ids.len() })))
            }
            "create_batch_ban" => {
                let also_add_loop_ban = args
                    .get("also_add_loop_ban")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if also_add_loop_ban {
                    let mut merged = args.clone();
                    if let Some(obj) = merged.as_object_mut() {
                        obj.insert("also_block_now".to_string(), Value::Bool(true));
                    }
                    s.execute_batch_loop_ban(&merged, 1).await
                } else {
                    let fid = args
                        .get("fid")
                        .and_then(Value::as_i64)
                        .ok_or_else(|| anyhow!("缺少 fid"))?;
                    let day = args.get("day").and_then(Value::as_u64).unwrap_or(1) as u32;
                    let reason = args
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("批量违规处置")
                        .to_string();
                    let parsed_targets = parse_batch_loop_ban_targets(&args)?;
                    let total_requested = parsed_targets.len();
                    let excluded_matcher = extract_excluded_targets(&args);
                    let mut raw_targets: Vec<String> = Vec::with_capacity(parsed_targets.len());
                    let mut excluded_count: usize = 0;
                    for item in parsed_targets {
                        if is_target_excluded(
                            &item.target,
                            item.nick_name.as_deref(),
                            &excluded_matcher,
                        ) {
                            excluded_count += 1;
                        } else {
                            raw_targets.push(item.target);
                        }
                    }
                    if raw_targets.is_empty() {
                        return Ok((
                            format!("已剔除全部 {} 个目标，未创建批量封禁任务", total_requested),
                            json!({
                                "fid": fid,
                                "total_requested": total_requested,
                                "excluded_count": excluded_count,
                                "skipped": true,
                            }),
                        ));
                    }
                    // D2-03: 批量封禁必须校验本账号对该贴吧的吧务管辖权
                    let ctx = s
                        .forum_mod_auth(fid, BawuRole::Manager)
                        .await
                        .map_err(|e| anyhow!("{}", e.message))?;
                    let acc_id = ctx.account.account.id.clone();
                    let (bduss, stoken) = (
                        ctx.account.bduss.clone(),
                        ctx.account.stoken.clone(),
                    );
                    let forum = s.resolve_forum_by_fid(fid, &bduss, stoken.as_deref()).await;
                    let strict_portrait = !s.config.fixture_mode;
                    let mut validated_targets: Vec<String> = Vec::with_capacity(raw_targets.len());
                    for raw in raw_targets {
                        if tieba_prime_engine::is_suspicious_tb1_portrait(&raw) {
                            let input = BatchLoopTargetInput {
                                target: raw.clone(),
                                nick_name: None,
                            };
                            if let Ok(card) = s
                                .resolve_batch_target_card(&input, &bduss, strict_portrait)
                                .await
                            {
                                let clean_p = tieba_prime_tieba::clean_portrait(&card.portrait);
                                if !clean_p.is_empty()
                                    && (!strict_portrait
                                        || !tieba_prime_engine::is_suspicious_tb1_portrait(
                                            &clean_p,
                                        ))
                                {
                                    validated_targets.push(clean_p);
                                }
                            }
                        } else {
                            validated_targets.push(raw);
                        }
                    }
                    if validated_targets.is_empty() {
                        return Err(anyhow!(
                            "targets 中不包含可解析的真实用户，请先调用 harvest_forum_candidates 或 search_users 获取真实 portrait"
                        ));
                    }
                    let raw_targets = validated_targets;
                    let now = Utc::now();
                    let items: Vec<BatchBanItem> = raw_targets
                        .into_iter()
                        .map(|raw| BatchBanItem {
                            id: Uuid::new_v4().to_string(),
                            raw_input: raw,
                            portrait: String::new(),
                            nick_name: String::new(),
                            status: "pending".to_string(),
                            error: None,
                        })
                        .collect();
                    let job = BatchBanJob {
                        id: Uuid::new_v4().to_string(),
                        account_id: acc_id,
                        fid,
                        fname: forum.fname,
                        day,
                        reason,
                        status: BatchJobStatus::Pending,
                        total: items.len() as u32,
                        completed: 0,
                        failed: 0,
                        items,
                        created_at: now,
                        updated_at: now,
                    };
                    s.store.upsert_batch_job(&job).await?;
                    s.spawn_batch_job(job.id.clone());
                    Ok((
                        format!("已创建批量封禁任务（{} 人）", job.total),
                        serde_json::to_value(job)?,
                    ))
                }
            }
            "create_batch_loop_ban" => s.execute_batch_loop_ban(&args, 90).await,

            // --- LoopBanWrite ---
            "create_loop_ban" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let target = args
                    .get("target")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少目标用户"))?;
                let (day, interval_hours, _total_rounds) = validate_ban_schedule_params(
                    args.get("day").and_then(Value::as_i64),
                    args.get("interval_hours").and_then(Value::as_i64),
                    args.get("total_rounds").and_then(Value::as_i64),
                    10,
                    i64::from(default_loop_interval(
                        u32::try_from(args.get("day").and_then(Value::as_i64).unwrap_or(10))
                            .unwrap_or(10)
                            .clamp(1, 90),
                    )),
                )?;
                let reason = args
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("循环封禁")
                    .to_string();
                let (acc_id, bduss, stoken) = s.auth_tuple(None, true).await?;
                let forum = s.resolve_forum_by_fid(fid, &bduss, stoken.as_deref()).await;
                // Wave 3C (R5-P3): 创建循环封禁前核验本账号对该贴吧的吧务管辖权
                if let Some(local_forum) = s.store.get_forum(fid).await?
                    && local_forum.managed_by_account_id.as_deref() != Some(acc_id.as_str())
                {
                    let acc_opt = s.store.get_account_with_secrets(&acc_id).await?;
                    let is_bawu = if let Some(acc) = acc_opt {
                        s.tieba
                            .get_bawu_info(fid)
                            .await
                            .map(|members| {
                                members.iter().any(|m| {
                                    (!acc.account.portrait.is_empty()
                                        && m.portrait == acc.account.portrait)
                                        || (acc.account.user_id > 0
                                            && m.user_id == acc.account.user_id)
                                })
                            })
                            .unwrap_or(false)
                    } else {
                        false
                    };
                    if !is_bawu {
                        return Err(anyhow!(
                            "当前账号在「{}」吧无已确认的吧务管理权限，已阻止创建循环封禁任务",
                            if forum.fname.is_empty() {
                                fid.to_string()
                            } else {
                                forum.fname.clone()
                            }
                        ));
                    }
                }
                let user = s.tieba.resolve_user(target, &bduss).await?;
                if let Some(reason) = s
                    .protected_target_reason(fid, &user.portrait, user.user_id)
                    .await?
                {
                    return Err(anyhow!(reason));
                }
                if s.find_active_loop_ban(&acc_id, fid, &user.portrait)
                    .await?
                    .is_some()
                {
                    return Err(anyhow!("该用户在此贴吧已有运行中的循环封禁任务，未重复创建"));
                }
                let now = Utc::now();
                let task = LoopBanTask {
                    id: Uuid::new_v4().to_string(),
                    account_id: acc_id,
                    fid,
                    fname: forum.fname,
                    portrait: user.portrait,
                    user_id: user.user_id,
                    nick_name: user.nick_name,
                    day,
                    interval_hours,
                    reason,
                    total_rounds: args.get("total_rounds").and_then(Value::as_u64).map(|v| v as u32),
                    executed_rounds: 0,
                    status: LoopBanStatus::Active,
                    last_run_at: None,
                    next_run_at: checked_next_run_at(now, interval_hours)?,
                    last_error: None,
                    consecutive_failures: 0,
                    created_at: now,
                    updated_at: now,
                };
                s.store.upsert_loop_ban(&task).await?;
                s.loop_ban_notify.notify_one();
                Ok(("已创建循环封禁任务".to_string(), serde_json::to_value(task)?))
            }
            "pause_loop_ban" => {
                let id = args
                    .get("id")
                    .or_else(|| args.get("task_id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少任务 ID"))?;
                let mut task = s
                    .store
                    .get_loop_ban(id)
                    .await?
                    .ok_or_else(|| anyhow!("未找到任务"))?;
                task.status = LoopBanStatus::Paused;
                task.updated_at = Utc::now();
                s.store.upsert_loop_ban(&task).await?;
                Ok(("已暂停循环封禁任务".to_string(), serde_json::to_value(task)?))
            }
            "resume_loop_ban" => {
                let id = args
                    .get("id")
                    .or_else(|| args.get("task_id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少任务 ID"))?;
                let mut task = s
                    .store
                    .get_loop_ban(id)
                    .await?
                    .ok_or_else(|| anyhow!("未找到任务"))?;
                task.status = LoopBanStatus::Active;
                task.updated_at = Utc::now();
                s.store.upsert_loop_ban(&task).await?;
                s.loop_ban_notify.notify_one();
                Ok(("已恢复循环封禁任务".to_string(), serde_json::to_value(task)?))
            }
            "delete_loop_ban" => {
                let id = args
                    .get("id")
                    .or_else(|| args.get("task_id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少任务 ID"))?;
                let deleted = s.store.delete_loop_ban(id).await?;
                Ok((
                    if deleted {
                        "已删除循环封禁任务"
                    } else {
                        "未找到对应任务"
                    }
                    .to_string(),
                    json!({ "deleted": deleted }),
                ))
            }

            // --- RuleManagement ---
            "process_review_item" => {
                let id = args
                    .get("item_id")
                    .or_else(|| args.get("id"))
                    .or_else(|| args.get("review_id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少待审项 ID"))?;
                let decision = args
                    .get("decision")
                    .or_else(|| args.get("action"))
                    .and_then(Value::as_str)
                    .unwrap_or("dismiss");
                let mut item = s
                    .store
                    .get_review(id)
                    .await?
                    .ok_or_else(|| anyhow!("未找到待审项"))?;
                // D2-04: 拒绝重复处置已决议的待审项
                if item.status != ReviewItemStatus::Pending {
                    return Err(anyhow!(
                        "该待审项已处理（当前状态：{:?}），请勿重复操作",
                        item.status
                    ));
                }
                match decision {
                    "dismiss" | "ignore" => {
                        item.status = ReviewItemStatus::Dismissed;
                        s.store.upsert_review(&item).await?;
                        Ok(("已忽略该待审项".to_string(), json!({ "ok": true, "item": item })))
                    }
                    "approve_execute" | "execute" | "approve" => {
                        // D2-03: AI 复核处置必须校验本账号对该贴吧的吧务管辖权
                        let ctx = s
                            .forum_mod_auth(item.fid, BawuRole::Manager)
                            .await
                            .map_err(|e| anyhow!("{}", e.message))?;
                        let managed_by = Some(ctx.account.account.id.clone());
                        let (bduss, stoken) = ctx.auth_tuple();
                        let (do_delete, do_block) = parse_patrol_action(&item.suggested_action);
                        let mut any_ok = false;
                        if do_delete {
                            // W5 Bug #1: 删除前同样校验受保护目标（白名单/自己账号/本吧吧务）
                            match s
                                .protected_target_reason(item.fid, &item.portrait, 0)
                                .await
                            {
                                Ok(Some(reason)) => return Err(anyhow!(reason)),
                                Ok(None) => {}
                                Err(err) => {
                                    return Err(anyhow!("受保护目标核验失败，已拒绝删除：{err}"));
                                }
                            }
                            // D3-01: 楼中楼记录必须优先删除 cid，避免误删无辜父楼层 pid
                            let del_res = if let Some(target_pid) = item.cid.or(item.pid) {
                                s.tieba
                                    .del_post(
                                        bduss,
                                        stoken,
                                        item.fid,
                                        item.tid,
                                        target_pid,
                                    )
                                    .await
                            } else {
                                s.tieba
                                    .del_thread(bduss, stoken, item.fid, item.tid)
                                    .await
                            };
                            if del_res.is_ok() {
                                any_ok = true;
                            }
                        }
                        if do_block {
                            let days = item.suggested_block_days.unwrap_or(1).clamp(1, 90);
                            // 与界面复核走同一条封禁路径：保护名单与吧务成员不会被封
                            let banned = s
                                .execute_block_request(
                                    &BlockRequest {
                                        account_id: managed_by.clone(),
                                        fids: vec![item.fid],
                                        target: item.portrait.clone(),
                                        day: days,
                                        reason: item.reason.clone(),
                                        flag_mode: None,
                                        also_add_loop_ban: None,
                                        loop_interval_hours: None,
                                    },
                                    "assistant",
                                )
                                .await;
                            if banned.is_ok_and(|list| list.iter().any(|r| r.ok))
                            {
                                any_ok = true;
                            }
                        }
                        if !any_ok {
                            return Err(anyhow!("待审项远端执行失败或无可执行动作，已保留在待审队列中"));
                        }
                        item.status = ReviewItemStatus::Approved;
                        s.store.upsert_review(&item).await?;
                        Ok(("已批准并执行待审项".to_string(), json!({ "ok": true, "item": item })))
                    }
                    other => Err(anyhow!("不支持的处理动作：{other}")),
                }
            }
            "preview_purge_user" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let target = args
                    .get("target")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少目标用户"))?
                    .to_string();
                let req = PurgeUserPreviewRequest {
                    target,
                    include_threads: true,
                    include_posts: true,
                    max_pages: Some(2),
                };
                let preview = crate::routes::ops::preview_purge_user(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(fid),
                    axum::Json(req),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!(
                        "已生成清理预览计划（主题 {} 条，回复 {} 条）",
                        preview.threads_count, preview.posts_count
                    ),
                    serde_json::to_value(preview)?,
                ))
            }
            "purge_user_execute" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let plan_id = args
                    .get("plan_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少 plan_id"))?
                    .to_string();
                let progress = crate::routes::ops::execute_purge_user(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(fid),
                    axum::Json(PurgeUserExecuteRequest { plan_id }),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("已执行清空历史计划：成功 {}，失败 {}", progress.succeeded, progress.failed),
                    serde_json::to_value(progress)?,
                ))
            }
            "set_thread_good" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let tid = args.get("tid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 tid"))?;
                let cancel = args.get("cancel").and_then(Value::as_bool).unwrap_or(false);
                let data = crate::routes::ops::set_thread_good(
                    axum::extract::State(s.clone()),
                    axum::extract::Path((fid, tid)),
                    axum::Json(ThreadModFlagRequest { cancel }),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    if cancel { "已取消加精" } else { "已设为精华" }.to_string(),
                    data,
                ))
            }
            "set_thread_top" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let tid = args.get("tid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 tid"))?;
                let cancel = args.get("cancel").and_then(Value::as_bool).unwrap_or(false);
                let data = crate::routes::ops::set_thread_top(
                    axum::extract::State(s.clone()),
                    axum::extract::Path((fid, tid)),
                    axum::Json(ThreadModFlagRequest { cancel }),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    if cancel { "已取消置顶" } else { "已设为置顶" }.to_string(),
                    data,
                ))
            }
            "recover_recycle_bin" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let items: Vec<RecycleBinRecoverItem> = serde_json::from_value(
                    args.get("items").cloned().unwrap_or_else(|| json!([])),
                )?;
                let data = crate::routes::ops::recover_recycle_bin(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(fid),
                    axum::Json(RecycleBinRecoverRequest { items }),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok(("已完成回收站恢复操作".to_string(), serde_json::to_value(data)?))
            }
            "export_thread_archive" => {
                let tid = args.get("tid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 tid"))?;
                let format: ThreadExportFormat = serde_json::from_value(
                    args.get("format").cloned().unwrap_or_else(|| json!("markdown")),
                )?;
                let req = ThreadExportRequest {
                    format,
                    lz_only: args.get("lz_only").and_then(Value::as_bool).unwrap_or(false),
                    include_comments: args
                        .get("include_comments")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    inline_images: false,
                    max_pages: Some(5),
                };
                let res = crate::routes::ops::export_thread(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(tid),
                    axum::Json(req),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("已导出帖子存档：{}", res.filename),
                    serde_json::to_value(res)?,
                ))
            }
            "quick_mute_browse" => {
                let req: QuickMuteRequest = serde_json::from_value(args)?;
                let res = crate::routes::ops::quick_mute_browse(
                    axum::extract::State(s.clone()),
                    axum::Json(req),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("已添加逛吧屏蔽项：{}", res.value),
                    serde_json::to_value(res)?,
                ))
            }
            "manage_forum_blacklist" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let action = args
                    .get("action")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少操作类型 action"))?;
                let target = args
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| anyhow!("缺少目标用户 target"))?
                    .to_string();
                let req = ForumBlacklistModifyRequest {
                    target: target.clone(),
                    portrait: None,
                    user_id: None,
                };
                let res = match action {
                    "add" => unwrap_api_result(
                        crate::routes::ops::add_forum_blacklist(
                            axum::extract::State(s.clone()),
                            axum::extract::Path(fid),
                            axum::Json(req),
                        )
                        .await,
                    )?,
                    "remove" => unwrap_api_result(
                        crate::routes::ops::remove_forum_blacklist(
                            axum::extract::State(s.clone()),
                            axum::extract::Path(fid),
                            axum::Json(req),
                        )
                        .await,
                    )?,
                    other => return Err(anyhow!("不支持的黑名单操作：{other}")),
                };
                let verb = if action == "remove" {
                    "移出黑名单"
                } else {
                    "加入黑名单"
                };
                Ok((format!("已将「{target}」{verb}"), res))
            }

            "preview_blacklist_sync" => {
                let source_fid = args
                    .get("source_fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少源贴吧编号 source_fid"))?;
                let target_fids: Vec<i64> = args
                    .get("target_fids")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                let res = unwrap_api_result(
                    crate::routes::ops::preview_blacklist_sync(
                        axum::extract::State(s.clone()),
                        axum::Json(BlacklistSyncPreviewRequest {
                            source_fid,
                            target_fids,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!(
                        "已生成跨吧黑名单同步计划（源吧 {} 人 → {} 个目标吧，plan_id={}）",
                        res.source_count,
                        res.targets.len(),
                        res.plan_id
                    ),
                    serde_json::to_value(res)?,
                ))
            }

            "execute_blacklist_sync" => {
                let plan_id = args
                    .get("plan_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| anyhow!("缺少同步计划编号 plan_id"))?
                    .to_string();
                let results = unwrap_api_result(
                    crate::routes::ops::execute_blacklist_sync(
                        axum::extract::State(s.clone()),
                        axum::Json(BlacklistSyncExecuteRequest { plan_id }),
                    )
                    .await,
                )?;
                let total_added: u32 = results.iter().map(|r| r.added).sum();
                let total_failed: u32 = results.iter().map(|r| r.failed).sum();
                Ok((
                    format!(
                        "跨吧黑名单同步已完成（覆盖 {} 个贴吧，成功 {}，失败 {}）",
                        results.len(),
                        total_added,
                        total_failed
                    ),
                    json!({ "results": results }),
                ))
            }

            "retry_batch_job" => {
                let job_id = args
                    .get("job_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| anyhow!("缺少批量任务编号 job_id"))?
                    .to_string();
                let job = unwrap_api_result(
                    crate::routes::moderation::retry_batch_failed(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(job_id),
                    )
                    .await,
                )?;
                Ok((
                    format!("已重新排队重试失败目标（任务 {}）", job.id),
                    serde_json::to_value(job)?,
                ))
            }

            "sync_thread_archive" => {
                let tid = args
                    .get("tid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少帖子编号 tid"))?;
                let max_pages = args.get("max_pages").and_then(Value::as_u64).unwrap_or(5).clamp(1, 30) as u32;
                let prev = s.store.get_archive_sync_state(tid).await?;
                let start_page = prev.as_ref().map(|p| p.last_synced_page.max(1)).unwrap_or(1);
                let mut cursor_floor = prev.as_ref().map(|p| p.last_synced_floor).unwrap_or(0);
                let mut synced = 0u32;
                let bduss = s
                    .store
                    .list_accounts()
                    .await
                    .ok()
                    .and_then(|l| l.into_iter().next())
                    .map(|a| a.id);
                let bduss_val = match bduss {
                    Some(id) => s
                        .store
                        .get_account_with_secrets(&id)
                        .await
                        .ok()
                        .flatten()
                        .map(|a| a.bduss)
                        .unwrap_or_default(),
                    None => String::new(),
                };
                for offset in 0..max_pages {
                    let page = start_page + offset;
                    let Ok(detail) = s.tieba.get_posts(tid, page, false, &bduss_val).await else {
                        break;
                    };
                    for post in &detail.posts {
                        if post.floor <= cursor_floor && prev.is_some() {
                            continue;
                        }
                        let snap = ContentSnapshot {
                            id: format!("{}:{tid}:{}", detail.thread.fid, post.pid),
                            fid: detail.thread.fid,
                            fname: detail.thread.fname.clone(),
                            tid,
                            pid: Some(post.pid),
                            cid: None,
                            floor: Some(post.floor),
                            portrait: post.author.portrait.clone(),
                            author_name: post.author.nick_name.clone(),
                            title: detail.thread.title.clone(),
                            content: post.content.clone(),
                            images: post.images.iter().map(|i| i.origin_url.clone()).collect(),
                            source: "archive_sync".to_string(),
                            created_at: timestamp_or_now(post.create_time),
                        };
                        s.store
                            .archive_post(&snap, post.create_time, &post.author.ip_location)
                            .await?;
                        synced += 1;
                        if post.floor > cursor_floor {
                            cursor_floor = post.floor;
                        }
                    }
                    s.store
                        .upsert_archive_sync_state(
                            tid,
                            detail.thread.fid,
                            &detail.thread.fname,
                            &detail.thread.title,
                            &detail.thread.author.nick_name,
                            cursor_floor,
                            page,
                            Utc::now(),
                        )
                        .await?;
                    if !detail.has_more || page >= detail.total_pages {
                        break;
                    }
                }
                Ok((
                    format!("已同步 {synced} 条新楼层到本地存档"),
                    json!({ "tid": tid, "new_posts": synced, "last_synced_floor": cursor_floor }),
                ))
            }


            other => Err(anyhow!("未识别的工具动作：{other}")),
        }
    }
}
