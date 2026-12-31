//! Rule, lore, cleaner, patrol, notification, bump, knowledge, and invoke_app_api assistant tool dispatch.

use super::*;

impl ServerAssistantExecutor {
    pub(super) async fn dispatch_config(&self, tool_name: &str, args: Value) -> Result<(String, Value)> {
        let s = &self.state;
        match tool_name {
            "upsert_rule_preset" => {
                let patch = args.get("preset").unwrap_or(&args);
                let mut preset: RulePreset = match serde_json::from_value(patch.clone()) {
                    Ok(full) => full,
                    // 只给出要改的部分：以已有方案（或默认的演练方案）为底合并
                    Err(_) => {
                        let id = patch
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| Uuid::new_v4().to_string());
                        let base = s.store.get_rule_preset(&id).await?.unwrap_or_else(|| {
                            let mut base = default_rule_presets().remove(0);
                            base.id = id;
                            base.quick_condition.keywords.clear();
                            base
                        });
                        merge_rule_preset(&base, patch)?
                    }
                };
                if preset.id.is_empty() {
                    preset.id = Uuid::new_v4().to_string();
                }
                validate_preset_regexes(&preset).map_err(|e| anyhow!(e))?;
                // D2-01: 禁用吧务写入时，禁止 AI 规则工具创建或启用自动删帖/自动封禁规则
                let is_auto_mod = matches!(
                    preset.action.moderation_action.as_str(),
                    "delete" | "delete_and_block" | "block_only" | "add_loop_ban"
                );
                if preset.enabled && !preset.dry_run && is_auto_mod {
                    let perms = s
                        .assistant_permissions
                        .read()
                        .map(|p| p.clone())
                        .unwrap_or_else(|e| e.into_inner().clone());
                    if tieba_prime_engine::effective_policy(
                        &perms,
                        tieba_prime_domain::AssistantPermissionDomain::ModerationWrite,
                    ) == tieba_prime_domain::PermissionPolicy::Disabled
                    {
                        return Err(anyhow!(
                            "当前已禁用「吧务写入」权限，不能通过 AI 创建或启用自动删帖/自动封禁规则（可设为演练模式 dry_run=true）"
                        ));
                    }
                }
                preset.updated_at = Utc::now();
                s.store.upsert_rule_preset(&preset).await?;
                Ok((
                    format!("已保存策略方案：{}", preset.name),
                    serde_json::to_value(preset)?,
                ))
            }
            "toggle_rule_preset" => {
                let id = args
                    .get("preset_id")
                    .or_else(|| args.get("id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少方案 ID"))?;
                let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let mut preset = s
                    .store
                    .get_rule_preset(id)
                    .await?
                    .ok_or_else(|| anyhow!("未找到策略方案"))?;
                // D2-01: 禁用吧务写入时，禁止 AI 启用自动删帖/自动封禁规则
                let is_auto_mod = matches!(
                    preset.action.moderation_action.as_str(),
                    "delete" | "delete_and_block" | "block_only" | "add_loop_ban"
                );
                if enabled && !preset.dry_run && is_auto_mod {
                    let perms = s
                        .assistant_permissions
                        .read()
                        .map(|p| p.clone())
                        .unwrap_or_else(|e| e.into_inner().clone());
                    if tieba_prime_engine::effective_policy(
                        &perms,
                        tieba_prime_domain::AssistantPermissionDomain::ModerationWrite,
                    ) == tieba_prime_domain::PermissionPolicy::Disabled
                    {
                        return Err(anyhow!(
                            "当前已禁用「吧务写入」权限，不能通过 AI 启用自动删帖/自动封禁规则"
                        ));
                    }
                }
                preset.enabled = enabled;
                preset.updated_at = Utc::now();
                s.store.upsert_rule_preset(&preset).await?;
                Ok((
                    format!("已{}策略方案：{}", if enabled { "启用" } else { "停用" }, preset.name),
                    serde_json::to_value(preset)?,
                ))
            }
            "delete_rule_preset" => {
                let id = args
                    .get("preset_id")
                    .or_else(|| args.get("id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少方案 ID"))?;
                let deleted = s.store.delete_rule_preset(id).await?;
                Ok(("已处理策略方案删除".to_string(), json!({ "deleted": deleted })))
            }
            "upsert_lore_entry" => {
                let patch = args.get("entry").unwrap_or(&args);
                let mut entry: LoreEntry = match serde_json::from_value(patch.clone()) {
                    Ok(full) => full,
                    Err(_) => {
                        let id = patch
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| Uuid::new_v4().to_string());
                        let base = s.store.list_lore_entries().await?.into_iter().find(|e| e.id == id).unwrap_or(LoreEntry {
                            id,
                            title: String::new(),
                            category: "通用".to_string(),
                            enabled: true,
                            always_active: false,
                            primary_keywords: Vec::new(),
                            secondary_keywords: Vec::new(),
                            secondary_logic: LoreSecondaryLogic::AndAny,
                            is_regex: false,
                            priority: 50,
                            content: String::new(),
                            shared_with_assistant: true,
                            updated_at: Utc::now(),
                            ..Default::default()
                        });
                        let mut merged = serde_json::to_value(&base)?;
                        if let (Some(dst), Some(src)) = (merged.as_object_mut(), patch.as_object()) {
                            for (k, v) in src {
                                if dst.contains_key(k) {
                                    dst.insert(k.clone(), v.clone());
                                }
                            }
                        }
                        serde_json::from_value(merged).context("吧规词条格式无效")?
                    }
                };
                if entry.title.trim().is_empty() || entry.content.trim().is_empty() {
                    return Err(anyhow!("吧规词条必须包含标题（title）与正文内容（content）"));
                }
                if entry.id.is_empty() {
                    entry.id = Uuid::new_v4().to_string();
                }
                if let Some(prev) = s
                    .store
                    .list_lore_entries()
                    .await?
                    .into_iter()
                    .find(|e| e.id == entry.id)
                {
                    if prev.pack_id.is_some() {
                        if entry.pack_id.is_none() {
                            entry.pack_id = prev.pack_id;
                        }
                        if entry.builtin_version == 0 {
                            entry.builtin_version = prev.builtin_version;
                        }
                        entry.user_modified = true;
                    }
                } else if entry.pack_id.is_some() {
                    entry.user_modified = true;
                }
                entry.updated_at = Utc::now();
                s.store.upsert_lore_entry(&entry).await?;
                s.clear_decision_caches();
                Ok((
                    format!("已保存吧规词条：{}", entry.title),
                    serde_json::to_value(entry)?,
                ))
            }
            "delete_lore_entry" => {
                let id = args
                    .get("id")
                    .or_else(|| args.get("entry_id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少词条 ID"))?;
                let deleted = s.store.delete_lore_entry(id).await?;
                s.clear_decision_caches();
                Ok(("已处理吧规词条删除".to_string(), json!({ "deleted": deleted })))
            }
            "upsert_text_cleaner" => {
                let patch = args.get("cleaner").unwrap_or(&args);
                let mut cleaner: TextCleaner = match serde_json::from_value(patch.clone()) {
                    Ok(full) => full,
                    Err(_) => {
                        let id = patch
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| Uuid::new_v4().to_string());
                        let base = s.store.list_text_cleaners().await?.into_iter().find(|c| c.id == id).unwrap_or(TextCleaner {
                            id,
                            name: String::new(),
                            enabled: true,
                            stage: TextCleanerStage::PreMatch,
                            pattern: String::new(),
                            replacement: String::new(),
                            is_regex: false,
                            order: 0,
                            trim_strings: Vec::new(),
                            min_depth: None,
                            max_depth: None,
                            pack_id: None,
                        });
                        let mut merged = serde_json::to_value(&base)?;
                        if let (Some(dst), Some(src)) = (merged.as_object_mut(), patch.as_object()) {
                            for (k, v) in src {
                                if dst.contains_key(k) {
                                    dst.insert(k.clone(), v.clone());
                                }
                            }
                        }
                        serde_json::from_value(merged).context("文本清洗规则格式无效")?
                    }
                };
                if cleaner.name.trim().is_empty() || cleaner.pattern.is_empty() {
                    return Err(anyhow!("文本清洗规则必须包含名称（name）与匹配表达式（pattern）"));
                }
                if cleaner.is_regex {
                    tieba_prime_engine::validate_user_regex(&cleaner.pattern)
                        .map_err(|e| anyhow!("文本清洗正则无效：{e}"))?;
                }
                if cleaner.id.is_empty() {
                    cleaner.id = Uuid::new_v4().to_string();
                }
                s.store.upsert_text_cleaner(&cleaner).await?;
                s.clear_decision_caches();
                Ok((
                    format!("已保存文本清洗规则：{}", cleaner.name),
                    serde_json::to_value(cleaner)?,
                ))
            }
            "delete_text_cleaner" => {
                let id = args
                    .get("id")
                    .or_else(|| args.get("cleaner_id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少清洗规则 ID"))?;
                let deleted = s.store.delete_text_cleaner(id).await?;
                s.clear_decision_caches();
                Ok(("已处理文本清洗规则删除".to_string(), json!({ "deleted": deleted })))
            }
            "trigger_patrol" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let summary = s.run_patrol_isolated(fid).await?;
                Ok((
                    format!(
                        "已完成 {}吧 巡检：扫描 {} 条，待审 {} 条",
                        summary.fname, summary.scanned, summary.review_added
                    ),
                    serde_json::to_value(summary)?,
                ))
            }

            // --- NotificationConfig ---
            "control_patrol" => {
                let action = args
                    .get("action")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少控制动作 action"))?;
                match action {
                    "pause" => {
                        let res = unwrap_api_result(
                            crate::routes::rules::pause_patrol(
                                axum::extract::State(s.clone()),
                                axum::Json(crate::routes::rules::PausePatrolRequest {
                                    paused: true,
                                }),
                            )
                            .await,
                        )?;
                        Ok(("已暂停全局自动巡检".to_string(), res))
                    }
                    "resume" => {
                        let res = unwrap_api_result(
                            crate::routes::rules::pause_patrol(
                                axum::extract::State(s.clone()),
                                axum::Json(crate::routes::rules::PausePatrolRequest {
                                    paused: false,
                                }),
                            )
                            .await,
                        )?;
                        Ok(("已恢复全局自动巡检".to_string(), res))
                    }
                    "reset_circuit_breaker" => {
                        let fid = args
                            .get("fid")
                            .and_then(Value::as_i64)
                            .ok_or_else(|| anyhow!("重置熔断需要提供贴吧编号 fid"))?;
                        let res = unwrap_api_result(
                            crate::routes::rules::reset_patrol_circuit_breaker(
                                axum::extract::State(s.clone()),
                                axum::extract::Path(fid),
                            )
                            .await,
                        )?;
                        Ok((format!("已重置贴吧 #{fid} 的巡检熔断状态"), res))
                    }
                    "update_forum" => {
                        let fid = args
                            .get("fid")
                            .and_then(Value::as_i64)
                            .ok_or_else(|| anyhow!("更新本吧巡检设置需要提供贴吧编号 fid"))?;
                        let patrol_enabled = args.get("patrol_enabled").and_then(Value::as_bool);
                        let patrol_interval_secs =
                            args.get("patrol_interval_secs").and_then(Value::as_u64);
                        let active_preset_id = args.get("active_preset_id").map(|v| {
                            v.as_str()
                                .map(str::trim)
                                .filter(|id| !id.is_empty())
                                .map(str::to_string)
                        });
                        let res = unwrap_api_result(
                            crate::routes::forums::patch_forum(
                                axum::extract::State(s.clone()),
                                axum::extract::Path(fid),
                                axum::Json(crate::routes::forums::PatchForumRequest {
                                    is_pinned: None,
                                    patrol_enabled,
                                    patrol_interval_secs,
                                    active_preset_id,
                                    managed_by_account_id: None,
                                }),
                            )
                            .await,
                        )?;
                        Ok((format!("已更新贴吧 #{fid} 的巡检配置"), res))
                    }
                    other => Err(anyhow!("不支持的巡检控制动作：{other}")),
                }
            }

            "replay_forum_rules" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let preset_id = args
                    .get("preset_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(str::to_string);
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|v| (v as usize).clamp(1, 20))
                    .or(Some(20));
                let run_llm = args
                    .get("run_llm")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let forum_name = s
                    .store
                    .get_forum(fid)
                    .await?
                    .map(|f| f.fname)
                    .unwrap_or_default();
                let res = unwrap_api_result(
                    crate::routes::rules::replay_forum(
                        axum::extract::State(s.clone()),
                        axum::Json(ReplayForumRequest {
                            fid,
                            forum_name,
                            preset_id,
                            preset_override: None,
                            baseline_preset_id: None,
                            baseline_preset_override: None,
                            limit,
                            run_model_for_changed: run_llm,
                            max_model_calls: None,
                            items: Vec::new(),
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!(
                        "规则回放完成（共回放 {} 帖，自动命中 {}，待复核 {}，新增拦截 {}）",
                        res.items.len(),
                        res.summary.auto_count,
                        res.summary.review_count,
                        res.summary.newly_caught
                    ),
                    serde_json::to_value(res)?,
                ))
            }

            "upsert_notification_channel" => {
                let mut ch: NotificationChannel = if let Some(obj) = args.get("channel") {
                    serde_json::from_value(obj.clone())?
                } else {
                    serde_json::from_value(args)?
                };
                if ch.id.is_empty() {
                    ch.id = Uuid::new_v4().to_string();
                }
                let saved = s.store.upsert_notification_channel(&ch).await?;
                Ok((
                    format!("已保存提醒渠道：{}", saved.name),
                    serde_json::to_value(saved)?,
                ))
            }
            "upsert_notification_route" => {
                let mut route: NotificationRoute = if let Some(obj) = args.get("route") {
                    serde_json::from_value(obj.clone())?
                } else {
                    serde_json::from_value(args)?
                };
                if route.id.is_empty() {
                    route.id = Uuid::new_v4().to_string();
                }
                s.store.upsert_notification_route(&route).await?;
                Ok((
                    format!("已保存推送路由：{}", route.name),
                    serde_json::to_value(route)?,
                ))
            }
            "send_test_notification" | "test_notification_channel" => {
                let id = args
                    .get("id")
                    .or_else(|| args.get("channel_id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少渠道 ID"))?;
                let ch = s
                    .store
                    .get_resolved_channel(id)
                    .await?
                    .ok_or_else(|| anyhow!("未找到提醒渠道"))?;
                let payload = NotificationPayload {
                    event_type: NotificationEventType::ReviewPending,
                    fid: 0,
                    fname: "系统测试".to_string(),
                    title: "贴吧 Prime 测试提醒".to_string(),
                    body: "这是一条来自全局 AI 助手的提醒渠道测试消息。".to_string(),
                    deep_link: None,
                    review_item_id: None,
                    created_at: Utc::now(),
                };
                s.notifier.send_to_channel(&ch, &payload).await?;
                Ok(("测试提醒已发送".to_string(), json!({ "sent": true })))
            }

            // --- Round 7 Tools ---
            "create_thread_bump" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let tid = args
                    .get("tid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少帖子编号 tid"))?;
                let interval_hours = {
                    let raw = args
                        .get("interval_hours")
                        .and_then(Value::as_u64)
                        .unwrap_or(u64::from(
                            crate::automation_store::THREAD_BUMP_DEFAULT_INTERVAL_HOURS,
                        ));
                    u32::try_from(raw)
                        .map_err(|_| anyhow!("定时维护间隔小时数超出允许范围"))?
                };
                let max_rounds = match args.get("max_rounds") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let raw = v
                            .as_u64()
                            .ok_or_else(|| anyhow!("执行轮次上限必须为非负整数"))?;
                        Some({
                            let parsed_max = u32::try_from(raw)
                                .map_err(|_| anyhow!("执行轮次上限超出允许范围"))?;
                            if parsed_max == 0 || parsed_max > 365 {
                                return Err(anyhow!("执行轮次上限必须在 1 至 365 之间"));
                            }
                            parsed_max
                        })
                    }
                };
                let messages: Vec<String> = args
                    .get("messages")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let acc_id = args.get("account_id").and_then(Value::as_str);
                let acc = if let Some(id) = acc_id.filter(|v| !v.trim().is_empty()) {
                    s.store
                        .get_account_with_secrets(id)
                        .await?
                        .ok_or_else(|| anyhow!("未找到指定账号"))?
                } else {
                    let list = s.store.list_accounts().await?;
                    let first = list
                        .iter()
                        .find(|a| a.is_default)
                        .or_else(|| list.first())
                        .ok_or_else(|| anyhow!("请先登录贴吧账号"))?;
                    s.store
                        .get_account_with_secrets(&first.id)
                        .await?
                        .ok_or_else(|| anyhow!("当前账号信息已失效"))?
                };
                let interval_hours = crate::bump::validate_bump_interval(interval_hours)
                    .map_err(|(_, m)| anyhow!(m))?;
                let messages = crate::bump::validate_bump_messages(&messages, &[])
                    .map_err(|(_, m)| anyhow!(m))?;
                if s.store
                    .find_thread_bump_by_target(&acc.account.id, fid, tid)
                    .await?
                    .is_some()
                {
                    return Err(anyhow!("该帖子已存在定时维护计划"));
                }
                if s.store.count_active_thread_bumps(&acc.account.id).await?
                    >= crate::automation_store::THREAD_BUMP_MAX_ACTIVE
                {
                    return Err(anyhow!("单账号最多同时启用 5 条定时维护计划"));
                }
                let (fname, thread_title) = s
                    .verify_bump_target_ownership(&acc, fid, tid)
                    .await
                    .map_err(|(_, m)| anyhow!(m))?;
                let now = Utc::now();
                let task = ThreadBumpTask {
                    id: Uuid::new_v4().to_string(),
                    account_id: acc.account.id,
                    fid,
                    fname,
                    tid,
                    thread_title,
                    interval_hours,
                    daily_cap: crate::automation_store::THREAD_BUMP_DAILY_CAP,
                    max_rounds,
                    executed_rounds: 0,
                    today_executed: 0,
                    messages,
                    next_msg_index: 0,
                    status: ThreadBumpStatus::Active,
                    last_run_at: None,
                    next_run_at: Some(checked_next_run_at(now, interval_hours)?),
                    last_error: None,
                    created_at: now,
                    updated_at: now,
                };
                s.store.create_thread_bump_task(&task).await?;
                s.ws.publish(WsEvent::ThreadBumpUpdated(task.clone()));
                s.thread_bump_notify.notify_one();
                Ok((
                    format!("已创建定时维护计划：{}", task.thread_title),
                    json!({ "task": task }),
                ))
            }

            "update_thread_bump" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少任务编号 id"))?;
                let account_id = args.get("account_id").and_then(Value::as_str);
                let interval_hours = match args.get("interval_hours") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let raw = v
                            .as_u64()
                            .ok_or_else(|| anyhow!("执行间隔须为有效的正整数小时"))?;
                        let hours = u32::try_from(raw)
                            .map_err(|_| anyhow!("执行间隔超出允许范围"))?;
                        Some(hours)
                    }
                };
                let max_rounds = match args.get("max_rounds") {
                    None => None,
                    Some(Value::Null) => Some(None),
                    Some(v) => {
                        let raw = v
                            .as_u64()
                            .ok_or_else(|| anyhow!("执行轮次上限须为有效的正整数"))?;
                        let rounds = u32::try_from(raw)
                            .map_err(|_| anyhow!("执行轮次上限超出允许范围"))?;
                        Some(Some(rounds))
                    }
                };
                let messages: Option<Vec<String>> = match args.get("messages") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_array()
                            .ok_or_else(|| anyhow!("维护文案列表格式无效"))?
                            .iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect(),
                    ),
                };
                let status = match args.get("status").and_then(Value::as_str) {
                    None => None,
                    Some("paused") => Some(ThreadBumpStatus::Paused),
                    Some("active") => Some(ThreadBumpStatus::Active),
                    Some(_) => return Err(anyhow!("仅支持 active 或 paused")),
                };
                let task = s
                    .update_thread_bump_task_checked(
                        id,
                        account_id,
                        interval_hours,
                        max_rounds,
                        messages.as_deref(),
                        status,
                    )
                    .await
                    .map_err(|(_, m)| anyhow!(m))?;
                Ok((
                    format!("已更新定时维护计划：{}", task.thread_title),
                    json!({ "task": task }),
                ))
            }

            "run_thread_bump_now" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少任务编号 id"))?;
                let log = s
                    .execute_thread_bump_task(id, true)
                    .await
                    .map_err(|(_, m)| anyhow!(m))?;
                Ok((
                    format!("已执行定时维护任务（状态：{}）", log.status),
                    json!({ "log": log }),
                ))
            }

            "draft_forum_analysis_profile" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let fname = args.get("fname").and_then(Value::as_str).unwrap_or("");
                let instruction = args
                    .get("instruction")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少分析说明 instruction"))?;
                let sample_portraits: Vec<String> = args
                    .get("sample_portraits")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let draft = crate::history_analysis::draft_profile_from_instruction(
                    s,
                    fid,
                    fname,
                    instruction,
                    &sample_portraits,
                )
                .await?;
                Ok((draft.preview.rationale.clone(), serde_json::to_value(draft)?))
            }

            "save_forum_analysis_profile" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let profile_val = args
                    .get("profile")
                    .cloned()
                    .ok_or_else(|| anyhow!("缺少口径内容 profile"))?;
                let profile: tieba_prime_domain::ForumAnalysisProfile =
                    serde_json::from_value(profile_val)?;
                let cleaned = crate::history_analysis::sanitize_profile(fid, profile);
                s.store.upsert_forum_analysis_profile(&cleaned).await?;
                Ok((
                    format!("已保存贴吧 {fid} 的本吧分析口径"),
                    serde_json::to_value(cleaned)?,
                ))
            }

            "sync_account_forums" => {
                let account_id_opt = args.get("account_id").and_then(Value::as_str);
                let (acc_id, _, _) = s.auth_tuple(account_id_opt, false).await?;
                let report = s.sync_account_forums(&acc_id).await?;
                Ok((
                    format!(
                        "已同步 {} 个关注贴吧（其中管辖吧 {} 个）",
                        report.followed, report.managed
                    ),
                    json!({
                        "account_id": acc_id,
                        "followed": report.followed,
                        "imported": report.imported,
                        "managed": report.managed,
                    }),
                ))
            }

            // =================================================================
            // Wave 10H: 分层黑话词库包与「教 AI 一句」 (4)
            // =================================================================
            "toggle_knowledge_pack" => {
                let pack_id = args
                    .get("pack_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| anyhow!("缺少词库包编号 pack_id"))?
                    .to_string();
                let enabled = args
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| anyhow!("缺少 enabled 参数"))?;
                let fid = args.get("fid").and_then(Value::as_i64);
                let res = unwrap_api_result(
                    crate::routes::knowledge::toggle_knowledge_pack(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(pack_id.clone()),
                        axum::Json(ToggleKnowledgePackRequest { fid, enabled }),
                    )
                    .await,
                )?;
                let verb = if enabled { "启用" } else { "停用" };
                Ok((
                    format!("已{verb}内置黑话词库包「{pack_id}」"),
                    serde_json::to_value(res)?,
                ))
            }

            "reset_knowledge_pack" => {
                let pack_id = args
                    .get("pack_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| anyhow!("缺少词库包编号 pack_id"))?
                    .to_string();
                let fid = args.get("fid").and_then(Value::as_i64);
                let res = unwrap_api_result(
                    crate::routes::knowledge::reset_knowledge_pack(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(pack_id.clone()),
                        axum::extract::Query(crate::routes::knowledge::KnowledgePacksQuery { fid }),
                    )
                    .await,
                )?;
                Ok((
                    format!("已将内置词库包「{pack_id}」恢复为默认词条"),
                    serde_json::to_value(res)?,
                ))
            }

            "teach_knowledge" => {
                let instruction = args
                    .get("instruction")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| anyhow!("缺少教学或纠偏说明 instruction"))?
                    .to_string();
                let fid = args.get("fid").and_then(Value::as_i64);
                let sample_text = args
                    .get("sample_text")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let res = unwrap_api_result(
                    crate::routes::knowledge::teach_knowledge(
                        axum::extract::State(s.clone()),
                        axum::Json(TeachKnowledgeRequest {
                            fid,
                            instruction,
                            sample_text,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!(
                        "已起草 {} 条黑话/语境词条草稿（未写库，待确认后保存）",
                        res.drafts.len()
                    ),
                    serde_json::to_value(res)?,
                ))
            }

            // --- Wave 10I: 应用内统一能力动态发现与受控调用 ---
            "invoke_app_api" => {
                let method_str = args
                    .get("method")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少请求方法"))?
                    .trim()
                    .to_ascii_uppercase();
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少接口路径"))?
                    .trim();

                // 纵深防御：执行前再次复核能力注册表与安全黑名单
                let cap = crate::capability_registry::match_capability(&method_str, path)
                    .ok_or_else(|| anyhow!("该内部接口未对助手开放或受安全限制"))?;

                let mut uri = path.to_string();
                if let Some(query_obj) = args.get("query").and_then(Value::as_object) {
                    let mut pairs = Vec::new();
                    for (k, v) in query_obj {
                        let val_str = match v {
                            Value::Null => continue,
                            Value::String(s) => s.clone(),
                            Value::Bool(b) => b.to_string(),
                            Value::Number(n) => n.to_string(),
                            other => other.to_string(),
                        };
                        pairs.push(format!(
                            "{}={}",
                            encode_query_component(k),
                            encode_query_component(&val_str)
                        ));
                    }
                    if !pairs.is_empty() {
                        uri.push('?');
                        uri.push_str(&pairs.join("&"));
                    }
                }

                let http_method: axum::http::Method = method_str
                    .parse()
                    .map_err(|_| anyhow!("不支持的请求方法：{method_str}"))?;
                let mut req_builder = axum::http::Request::builder()
                    .method(http_method)
                    .uri(&uri);

                let req_body = if let Some(body_val) = args.get("body")
                    && !body_val.is_null()
                {
                    req_builder = req_builder.header(
                        axum::http::header::CONTENT_TYPE,
                        "application/json",
                    );
                    axum::body::Body::from(serde_json::to_vec(body_val)?)
                } else {
                    axum::body::Body::empty()
                };

                let mut request = req_builder
                    .body(req_body)
                    .map_err(|e| anyhow!("构造内部接口请求失败：{e}"))?;
                request
                    .extensions_mut()
                    .insert(crate::auth::InternalAssistantDispatch);

                let router = crate::routes::build_router(self.state.clone());
                let response = tower::ServiceExt::oneshot(router, request)
                    .await
                    .map_err(|e| anyhow!("派发内部接口失败：{e}"))?;
                let status = response.status();
                let raw_bytes =
                    axum::body::to_bytes(response.into_body(), INVOKE_APP_API_MAX_READ_BYTES)
                        .await
                        .map_err(|e| anyhow!("读取接口响应体失败：{e}"))?;
                let raw_text = String::from_utf8_lossy(&raw_bytes);
                let (safe_text, truncated) =
                    truncate_utf8_bytes(&raw_text, INVOKE_APP_API_MAX_RESPONSE_BYTES);

                let parsed_body = if !truncated {
                    serde_json::from_str::<Value>(safe_text)
                        .unwrap_or_else(|_| Value::String(safe_text.to_string()))
                } else {
                    Value::String(format!("{safe_text}\n...(响应内容已按 12KB 安全截断)"))
                };

                if !status.is_success() {
                    let err_msg = parsed_body
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("接口返回异常状态");
                    return Err(anyhow!(
                        "{}失败（HTTP {}）：{}",
                        cap.title_zh,
                        status.as_u16(),
                        err_msg
                    ));
                }

                Ok((
                    format!(
                        "已调用「{}」（{} {}，HTTP {}）",
                        cap.title_zh,
                        cap.method,
                        path,
                        status.as_u16()
                    ),
                    json!({
                        "capability_id": cap.id,
                        "status": status.as_u16(),
                        "truncated": truncated,
                        "response": parsed_body
                    }),
                ))
            }


            other => Err(anyhow!("未识别的工具动作：{other}")),
        }
    }
}
