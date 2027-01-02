//! Read-only assistant tool dispatch (browse, dossier, forum, archive, analysis, status).

use super::*;

impl ServerAssistantExecutor {
    pub(super) async fn dispatch_read(&self, tool_name: &str, args: Value) -> Result<(String, Value)> {
        let s = &self.state;
        match tool_name {
            "web_search" => {
                let query = args
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|v| v as usize)
                    .unwrap_or(6);
                super::assistant_web::run_web_search(query, limit).await
            }
            "fetch_web_page" => {
                let url = args
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let max_chars = args
                    .get("max_chars")
                    .and_then(Value::as_u64)
                    .map(|v| v as usize)
                    .unwrap_or(4000);
                super::assistant_web::run_fetch_web_page(url, max_chars).await
            }
            "search_threads" => {
                let query = args.get("query").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let mut fid = args.get("fid").and_then(Value::as_i64);
                if fid.is_none()
                    && let Some(fname) = args.get("fname").and_then(Value::as_str).filter(|n| !n.trim().is_empty())
                {
                    let (_, bduss, stoken) = s.auth_tuple_or_guest(None).await?;
                    if let Ok(f) = s.tieba.resolve_forum(fname, &bduss, stoken.as_deref()).await {
                        fid = Some(f.fid);
                    }
                }
                let q = crate::routes::ops::SearchThreadsQuery {
                    q: query,
                    fid,
                    sort: args.get("sort").and_then(Value::as_str).map(str::to_string),
                    page: args.get("page").and_then(Value::as_u64).map(|v| v as u32),
                    only_thread: Some(true),
                    include_local: Some(true),
                };
                let resp = crate::routes::ops::search_threads(
                    axum::extract::State(s.clone()),
                    axum::extract::Query(q),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("共找到 {} 条相关帖子（含本地归档 {} 条）", resp.items.len(), resp.local_hits),
                    serde_json::to_value(resp)?,
                ))
            }
            "get_forum_threads" => {
                let raw_fname = args
                    .get("fname")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches('吧')
                    .trim()
                    .to_string();
                let raw_fid = args
                    .get("fid")
                    .and_then(|v| {
                        v.as_i64()
                            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                    })
                    .filter(|&id| id > 0);
                let page = args
                    .get("page")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 500) as u32;
                let sort = if args.get("tab").and_then(Value::as_str) == Some("good") {
                    1
                } else {
                    0
                };
                let (_, bduss, stoken) = s.auth_tuple_or_guest(None).await?;

                let (fid, fname) = if !raw_fname.is_empty() {
                    if let Some(id) = raw_fid {
                        s.tieba.seed_forum_name_cache(id, &raw_fname);
                        (id, raw_fname)
                    } else {
                        let f = s
                            .tieba
                            .resolve_forum(&raw_fname, &bduss, stoken.as_deref())
                            .await?;
                        (f.fid, f.fname)
                    }
                } else if let Some(id) = raw_fid {
                    let resolved = s.resolve_forum_by_fid(id, &bduss, stoken.as_deref()).await;
                    let candidate = resolved.fname.trim();
                    let resolved_name = if !candidate.is_empty()
                        && !candidate.starts_with("fid_")
                        && !candidate.starts_with("贴吧 #")
                    {
                        s.tieba.seed_forum_name_cache(id, candidate);
                        candidate.to_string()
                    } else {
                        String::new()
                    };
                    (id, resolved_name)
                } else {
                    return Err(anyhow!("请提供贴吧名称或贴吧编号"));
                };

                let p = s.tieba.get_threads(fid, &fname, page, sort, &bduss).await?;
                let display_forum = if !fname.trim().is_empty() {
                    format!("{fname}吧")
                } else if let Some(first_fname) = p
                    .items
                    .first()
                    .map(|t| t.fname.trim())
                    .filter(|s| !s.is_empty())
                {
                    format!("{first_fname}吧")
                } else {
                    format!("贴吧 #{fid}")
                };
                Ok((
                    format!(
                        "已读取 {display_forum} 第 {page} 页，共 {} 条主题帖",
                        p.items.len()
                    ),
                    serde_json::to_value(p)?,
                ))
            }
            "harvest_forum_candidates" => s.harvest_forum_candidates(&args).await,
            "get_thread_posts" => {
                let tid = args
                    .get("tid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少帖子 ID"))?;
                let page = args
                    .get("page")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 500) as u32;
                let (_, bduss, _) = s.auth_tuple_or_guest(None).await?;
                let detail = s.tieba.get_posts(tid, page, false, &bduss).await?;
                if detail.thread.fid > 0 && !detail.thread.fname.trim().is_empty() {
                    s.tieba
                        .seed_forum_name_cache(detail.thread.fid, &detail.thread.fname);
                }
                let image_count: usize = detail.posts.iter().map(|p| p.images.len()).sum();
                let summary = if image_count > 0 {
                    format!(
                        "已读取《{}》共 {} 楼（含 {} 张配图，如需查看画面内容请继续查看图片）",
                        detail.thread.title,
                        detail.posts.len(),
                        image_count
                    )
                } else {
                    format!("已读取《{}》共 {} 楼", detail.thread.title, detail.posts.len())
                };
                Ok((summary, serde_json::to_value(detail)?))
            }
            "get_user_profile" => {
                let target = args
                    .get("target")
                    .or_else(|| args.get("portrait"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少目标用户参数"))?;
                let card = s.build_user_card(target).await?;
                let liked_forums = match s.auth_tuple_or_guest(None).await {
                    Ok((_, bduss, _)) => s
                        .tieba
                        .get_user_follow_forums(&card.portrait, card.user_id, &bduss)
                        .await
                        .unwrap_or_default(),
                    Err(_) => Vec::new(),
                };
                let payload = build_user_profile_tool_payload(&card, &liked_forums);
                let ip_hint = if card.ip_location.trim().is_empty() {
                    "未知"
                } else {
                    card.ip_location.trim()
                };
                Ok((
                    format!(
                        "已获取 {} 的自身资料卡片（IP属地：{ip_hint}；公开关注 {} 个吧；已核查 {} 个操作者管辖吧）",
                        card.nick_name,
                        liked_forums.len(),
                        card.managed_forum_statuses.len()
                    ),
                    payload,
                ))
            }
            "get_user_posts" => {
                let target = args
                    .get("target")
                    .or_else(|| args.get("portrait"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少目标用户参数"))?;
                let dossier = s.build_user_dossier(target).await?;
                let summary = if let Some(note) = &dossier.privacy.summary_note {
                    note.clone()
                } else {
                    format!(
                        "已汇总 {} 条历史发言（时间已格式化为 UTC+8 北京时间）",
                        dossier.timeline.len()
                    )
                };
                Ok((summary, build_user_posts_tool_payload(&dossier)))
            }
            "get_managed_forums" => {
                let forums = s.store.list_forums().await?;
                let forums_json: Vec<Value> = forums
                    .iter()
                    .map(|f| {
                        let mut val = serde_json::to_value(f).unwrap_or(Value::Null);
                        if let Some(obj) = val.as_object_mut()
                            && let Some(role) = obj.remove("bawu_role")
                        {
                            obj.insert("operator_role".to_string(), role);
                        }
                        val
                    })
                    .collect();
                Ok((
                    format!("当前登录操作者共绑定 {} 个管辖贴吧", forums.len()),
                    json!({
                        "note": "这是当前登录操作者（你自己）绑定或管辖的贴吧列表；operator_role 表示你自己的吧务身份，绝非任何被查目标用户的身份。",
                        "forums": forums_json,
                    }),
                ))
            }
            "get_bawu_info" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧 ID"))?;
                let (_, bduss, stoken) = s.auth_tuple(None, false).await?;
                let logs = s
                    .tieba
                    .get_bawu_postlogs(&bduss, stoken.as_deref(), fid, 1)
                    .await
                    .unwrap_or_default();
                let members = s.tieba.get_bawu_info(fid).await.unwrap_or_default();
                let members_json: Vec<Value> = members
                    .into_iter()
                    .map(|m| json!({ "user_id": m.user_id, "nick_name": m.nick_name, "role": m.role }))
                    .collect();
                Ok((
                    format!("已获取吧务信息（{} 位成员，{} 条日志）", members_json.len(), logs.len()),
                    json!({ "members": members_json, "logs": logs }),
                ))
            }
            "get_review_queue" => {
                let status = args.get("status").and_then(Value::as_str);
                let fid = args.get("fid").and_then(Value::as_i64);
                let items = s.store.list_reviews(status, fid).await?;
                Ok((
                    format!("待审箱共 {} 条记录", items.len()),
                    serde_json::to_value(items)?,
                ))
            }
            "list_rules" => {
                let presets = s.store.list_rule_presets().await?;
                let lore = s.store.list_lore_entries().await?;
                let cleaners = s.store.list_text_cleaners().await?;
                Ok((
                    format!(
                        "共 {} 个策略方案、{} 条吧规词库、{} 条文本清洗规则",
                        presets.len(),
                        lore.len(),
                        cleaners.len()
                    ),
                    json!({ "presets": presets, "lore": lore, "cleaners": cleaners }),
                ))
            }
            "list_loop_bans" => {
                let fid = args.get("fid").and_then(Value::as_i64);
                let tasks = s.store.list_loop_bans(fid).await?;
                Ok((
                    format!("共 {} 条循环封禁任务", tasks.len()),
                    serde_json::to_value(tasks)?,
                ))
            }
            "list_notification_channels" => {
                let channels = s.store.list_notification_channels().await?;
                let routes = s.store.list_notification_routes().await?;
                Ok((
                    format!("共 {} 个提醒渠道、{} 条推送路由", channels.len(), routes.len()),
                    json!({ "channels": channels, "routes": routes }),
                ))
            }
            "search_past_conversations" => {
                let cfg = s.store.get_assistant_config().await?;
                if !cfg.cross_chat_recall_enabled {
                    return Ok((
                        "用户已关闭跨对话回忆".to_string(),
                        json!({ "enabled": false, "hits": [] }),
                    ));
                }
                let query = args
                    .get("query")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|q| !q.is_empty())
                    .ok_or_else(|| anyhow!("请提供要回忆的关键词"))?;
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(8)
                    .clamp(1, 20) as usize;
                let hits = s
                    .store
                    .search_assistant_messages(query, None, limit)
                    .await?;
                let sanitized_hits: Vec<Value> = hits
                    .into_iter()
                    .map(|h| {
                        json!({
                            "session_id": h.session_id,
                            "session_title": h.session_title,
                            "role": if h.role == "assistant" { "助手" } else { "用户" },
                            "content": h.content,
                            "created_at": h.created_at.to_rfc3339(),
                        })
                    })
                    .collect();
                Ok((
                    if sanitized_hits.is_empty() {
                        format!("历史对话中未找到与「{query}」相关的内容")
                    } else {
                        format!("在历史对话中找到 {} 条相关片段", sanitized_hits.len())
                    },
                    json!({ "enabled": true, "query": query, "hits": sanitized_hits }),
                ))
            }

            // --- LocalAnnotation ---
            "test_rule_preview" => {
                let preset_id = args.get("preset_id").and_then(Value::as_str);
                let presets = s.store.list_rule_presets().await?;
                let preset = preset_id
                    .and_then(|id| presets.iter().find(|p| p.id == id))
                    .or_else(|| presets.first())
                    .cloned()
                    .ok_or_else(|| anyhow!("未找到可用策略方案"))?;
                let cleaners = s.store.list_text_cleaners().await?;
                let lore = s.store.list_lore_entries().await?;
                let req = RuleTestRequest {
                    preset_id: Some(preset.id.clone()),
                    preset_override: None,
                    fid: args.get("fid").and_then(Value::as_i64),
                    forum_name: args
                        .get("forum_name")
                        .and_then(Value::as_str)
                        .unwrap_or("测试")
                        .to_string(),
                    thread_title: args
                        .get("thread_title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    parent_content: None,
                    content: args
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    author_name: args
                        .get("author_name")
                        .and_then(Value::as_str)
                        .unwrap_or("吧友")
                        .to_string(),
                    author_level: args
                        .get("author_level")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                    author_ip: args
                        .get("author_ip")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    run_model: false,
                };
                let res = RuleEngine::test_rule(&req, &preset, &cleaners, &lore, None, None).await?;
                Ok((
                    format!("规则试跑完成，最终建议：{}", format_action_label(&res.final_action)),
                    serde_json::to_value(res)?,
                ))
            }

            // --- ModerationWrite ---
            "get_sign_status" => {
                let q = crate::routes::ops::SignStatusQuery {
                    account_id: args.get("account_id").and_then(Value::as_str).map(str::to_string),
                    date: None,
                };
                let data = crate::routes::ops::get_sign_status(
                    axum::extract::State(s.clone()),
                    axum::extract::Query(q),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("已获取 {} 个账号的今日签到状态", data.len()),
                    serde_json::to_value(data)?,
                ))
            }
            "list_bookmarks" => {
                let items = crate::routes::ops::list_bookmarks(axum::extract::State(s.clone()))
                    .await
                    .map_err(|e| anyhow!("{}", e.message))?
                    .0
                    .data;
                Ok((
                    format!("收藏夹共 {} 条帖子", items.len()),
                    serde_json::to_value(items)?,
                ))
            }
            "list_read_history" => {
                let q = crate::routes::ops::HistoryQuery {
                    limit: args.get("limit").and_then(Value::as_i64),
                };
                let items = crate::routes::ops::list_history(
                    axum::extract::State(s.clone()),
                    axum::extract::Query(q),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("浏览足迹共 {} 条记录", items.len()),
                    serde_json::to_value(items)?,
                ))
            }
            "get_recycle_bin" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let q = crate::routes::ops::SimplePageQuery {
                    page: args.get("page").and_then(Value::as_u64).map(|v| v as u32),
                };
                let page = crate::routes::ops::get_recycle_bin(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(fid),
                    axum::extract::Query(q),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("回收站当前页共 {} 条内容", page.items.len()),
                    serde_json::to_value(page)?,
                ))
            }
            "get_forum_blacklist" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let q = crate::routes::ops::SimplePageQuery {
                    page: args.get("page").and_then(Value::as_u64).map(|v| v as u32),
                };
                let page = crate::routes::ops::get_forum_blacklist(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(fid),
                    axum::extract::Query(q),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("黑名单当前页共 {} 位用户", page.items.len()),
                    serde_json::to_value(page)?,
                ))
            }
            "get_bawu_stats" => {
                let fid = args.get("fid").and_then(Value::as_i64).ok_or_else(|| anyhow!("缺少 fid"))?;
                let q = crate::routes::ops::BawuStatsQuery {
                    pages: None,
                    format: None,
                };
                let stats = crate::routes::ops::get_bawu_stats(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(fid),
                    axum::extract::Query(q),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("已汇总 {} 位吧务近期操作统计", stats.operators.len()),
                    serde_json::to_value(stats)?,
                ))
            }
            "open_browser_url" | "open_embedded_url" | "read_browser_page" | "read_embedded_page_summary" | "browser_act" => {
                s.ws.publish(WsEvent::NativeNotify {
                    title: "浏览器操作请求".to_string(),
                    body: format!("已转发动作 {tool_name} 至桌面浏览器协同通道"),
                    deep_link: Some(json!({ "browser_action": tool_name, "args": args })),
                    sound: false,
                });
                Ok((
                    format!("已下发内嵌网页操作：{tool_name}"),
                    json!({ "dispatched": true, "action": tool_name }),
                ))
            }

            // --- Round 8: 合规定时维护与本地离线存档 ---
            "list_thread_bumps" => {
                let fid = args.get("fid").and_then(Value::as_i64);
                let tid = args.get("tid").and_then(Value::as_i64);
                let status = args
                    .get("status")
                    .and_then(Value::as_str)
                    .filter(|st| !st.trim().is_empty())
                    .map(crate::automation_store::str_to_bump_status);
                let tasks = s.store.list_thread_bump_tasks(None, fid, tid, status).await?;
                Ok((
                    format!("共找到 {} 条定时维护计划", tasks.len()),
                    json!({ "tasks": tasks }),
                ))
            }

            "search_local_archives" => {
                let query = args.get("q").and_then(Value::as_str).unwrap_or("");
                let fid = args.get("fid").and_then(Value::as_i64);
                let limit = args.get("limit").and_then(Value::as_i64).unwrap_or(20);
                let (items, source) = s.store.search_archived_posts_fts(query, fid, limit).await?;
                Ok((
                    format!("本地存档共命中 {} 条记录", items.len()),
                    json!({ "items": items, "source": source }),
                ))
            }

            "get_forum_analysis_profile" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let (_, bduss, stoken) = s.auth_tuple_or_guest(None).await?;
                let resolved = s.resolve_forum_by_fid(fid, &bduss, stoken.as_deref()).await;
                let fname = {
                    let candidate = resolved.fname.trim();
                    if !candidate.is_empty()
                        && !candidate.starts_with("fid_")
                        && !candidate.starts_with("贴吧 #")
                    {
                        candidate.to_string()
                    } else {
                        String::new()
                    }
                };
                let profile =
                    crate::history_analysis::resolve_effective_profile(s, fid, &fname).await?;
                Ok((
                    format!("已读取贴吧 {fid} 的历史智能分析口径"),
                    serde_json::to_value(profile)?,
                ))
            }

            "analyze_user_history_quick" => {
                let portrait = args
                    .get("portrait")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少目标用户标识 portrait"))?;
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let force_refresh = args
                    .get("force_refresh")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let result =
                    crate::history_analysis::run_quick_analysis(s, portrait, fid, force_refresh)
                        .await?;
                Ok((result.summary.clone(), serde_json::to_value(result)?))
            }

            "analyze_user_history_deep" => {
                let portrait = args
                    .get("portrait")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少目标用户标识 portrait"))?;
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let force_refresh = args
                    .get("force_refresh")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                match crate::history_analysis::run_deep_analysis(s, portrait, fid, force_refresh)
                    .await
                {
                    Ok(res) => Ok((res.summary.clone(), serde_json::to_value(res)?)),
                    Err(
                        crate::history_analysis::DeepAnalysisError::NoModelConfigured(msg)
                        | crate::history_analysis::DeepAnalysisError::BudgetExceeded(msg)
                        | crate::history_analysis::DeepAnalysisError::UpstreamOrParse(msg),
                    ) => Err(anyhow!("{msg}")),
                }
            }

            // =================================================================
            // Wave 10H: 贴吧原生互动与社交写操作 (6)
            // =================================================================
            "get_home_feed" => {
                let pn = args.get("pn").and_then(Value::as_u64).map(|v| v as u32);
                let res = unwrap_api_result(
                    crate::routes::analysis::get_personalized_feed(
                        axum::extract::State(s.clone()),
                        axum::extract::Query(crate::routes::analysis::PersonalizedFeedQuery {
                            load_type: Some(1),
                            pn,
                            rn: Some(15),
                            refresh: None,
                            account_id: None,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!("读取首页推荐流 {} 条", res.items.len()),
                    serde_json::to_value(res)?,
                ))
            }

            "get_hot_topics" => {
                let topic_id = args.get("topic_id").and_then(Value::as_i64);
                let topic_name = args
                    .get("topic_name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                if topic_id.is_some() || topic_name.is_some() {
                    let detail = unwrap_api_result(
                        crate::routes::analysis::get_hot_topic_detail(
                            axum::extract::State(s.clone()),
                            axum::extract::Query(crate::routes::analysis::HotTopicDetailQuery {
                                name: topic_name.unwrap_or_default(),
                                topic_id,
                                page: Some(1),
                                account_id: None,
                                force_refresh: None,
                            }),
                        )
                        .await,
                    )?;
                    Ok((
                        format!(
                            "话题「{}」共 {} 条热议帖",
                            detail.topic.topic_name,
                            detail.threads.len()
                        ),
                        serde_json::to_value(detail)?,
                    ))
                } else {
                    let topics = unwrap_api_result(
                        crate::routes::analysis::get_hot_topics(
                            axum::extract::State(s.clone()),
                            axum::extract::Query(crate::routes::analysis::HotTopicsQuery {
                                account_id: None,
                                force_refresh: None,
                            }),
                        )
                        .await,
                    )?;
                    Ok((
                        format!("读取贴吧热议榜 {} 条", topics.len()),
                        json!({ "topics": topics }),
                    ))
                }
            }

            "search_forums_and_users" => {
                let kind = args
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少搜索类型 kind"))?;
                let keyword = args
                    .get("keyword")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|k| !k.is_empty())
                    .ok_or_else(|| anyhow!("缺少搜索关键词 keyword"))?
                    .to_string();
                let page = args.get("page").and_then(Value::as_u64).map(|v| v as u32);
                match kind {
                    "forums" => {
                        let res = unwrap_api_result(
                            crate::routes::forums::search_forums(
                                axum::extract::State(s.clone()),
                                axum::extract::Query(crate::routes::forums::SearchForumsQuery {
                                    q: keyword.clone(),
                                    account_id: None,
                                }),
                            )
                            .await,
                        )?;
                        let count = res.items.len();
                        Ok((
                            format!("搜索贴吧「{keyword}」命中 {count} 项"),
                            serde_json::to_value(res)?,
                        ))
                    }
                    "users" => {
                        let res = unwrap_api_result(
                            crate::routes::forums::search_users(
                                axum::extract::State(s.clone()),
                                axum::extract::Query(crate::routes::forums::UserSearchQuery {
                                    query: Some(keyword.clone()),
                                    q: None,
                                    page,
                                    ..Default::default()
                                }),
                            )
                            .await,
                        )?;
                        Ok((
                            format!("搜索用户「{keyword}」命中 {} 项", res.items.len()),
                            serde_json::to_value(res)?,
                        ))
                    }
                    other => Err(anyhow!("不支持的搜索类型：{other}")),
                }
            }

            "get_post_comments" => {
                let tid = args
                    .get("tid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少帖子编号 tid"))?;
                let pid = args
                    .get("pid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少楼层编号 pid"))?;
                let page = args.get("page").and_then(Value::as_u64).map(|v| v as u32);
                let res = unwrap_api_result(
                    crate::routes::forums::list_comments(
                        axum::extract::State(s.clone()),
                        axum::extract::Path((tid, pid)),
                        axum::extract::Query(crate::routes::forums::CommentsQuery {
                            page,
                            force_refresh: None,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!("读取楼层 #{pid} 的 {} 条楼中楼回复", res.items.len()),
                    serde_json::to_value(res)?,
                ))
            }

            "get_me_profile" => {
                let account_id = args
                    .get("account_id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let profile = unwrap_api_result(
                    crate::routes::analysis::get_me_profile(
                        axum::extract::State(s.clone()),
                        axum::extract::Query(crate::routes::analysis::MeProfileQuery { account_id }),
                    )
                    .await,
                )?;
                let (summary, payload) = match &profile {
                    Some(u) => {
                        let managed_forums: Vec<Value> = u
                            .managed_forum_statuses
                            .iter()
                            .filter(|st| st.is_target_bawu && st.bawu_role != BawuRole::None)
                            .map(|st| {
                                let role_zh = match st.bawu_role {
                                    BawuRole::Admin => "吧主",
                                    BawuRole::Manager => "小吧主",
                                    BawuRole::Assistant => "吧务助理",
                                    BawuRole::None => "普通成员",
                                };
                                json!({
                                    "fid": st.fid,
                                    "fname": st.fname,
                                    "role": role_zh,
                                })
                            })
                            .collect();
                        let mut profile_json = serde_json::to_value(u)?;
                        if let Some(obj) = profile_json.as_object_mut() {
                            // 去掉原始内部校验数组，避免空数组误导模型在普通查资料时胡诌「未绑定管辖贴吧、无法执行吧务写操作」
                            obj.remove("managed_forum_statuses");
                            if !managed_forums.is_empty() {
                                obj.insert("managed_forums".to_string(), Value::Array(managed_forums.clone()));
                            }
                        }
                        let summary = if managed_forums.is_empty() {
                            format!(
                                "当前账号「{}」（关注 {} / 粉丝 {} / 关注吧 {}）",
                                u.nick_name, u.follow_num, u.fan_num, u.like_forum_num
                            )
                        } else {
                            let names: Vec<String> = managed_forums
                                .iter()
                                .filter_map(|v| {
                                    Some(format!(
                                        "{}（{}）",
                                        v.get("fname")?.as_str()?,
                                        v.get("role")?.as_str()?
                                    ))
                                })
                                .collect();
                            format!(
                                "当前账号「{}」（关注 {} / 粉丝 {} / 关注吧 {}；已核实管辖：{}）",
                                u.nick_name,
                                u.follow_num,
                                u.fan_num,
                                u.like_forum_num,
                                names.join("、")
                            )
                        };
                        (summary, json!({ "profile": profile_json }))
                    }
                    None => ("当前未登录贴吧账号".to_string(), json!({ "profile": Value::Null })),
                };
                Ok((summary, payload))
            }

            "get_user_relations" => {
                let portrait = args
                    .get("portrait")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| anyhow!("缺少用户标识 portrait"))?
                    .to_string();
                let kind = args
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少关系类型 kind"))?;
                let page = args.get("page").and_then(Value::as_u64).map(|v| v as u32);
                let q = crate::routes::users::UserRelationQuery {
                    page,
                    account_id: None,
                };
                let res = match kind {
                    "follows" => unwrap_api_result(
                        crate::routes::users::get_user_follows(
                            axum::extract::State(s.clone()),
                            axum::extract::Path(portrait),
                            axum::extract::Query(q),
                        )
                        .await,
                    )?,
                    "fans" => unwrap_api_result(
                        crate::routes::users::get_user_fans(
                            axum::extract::State(s.clone()),
                            axum::extract::Path(portrait),
                            axum::extract::Query(q),
                        )
                        .await,
                    )?,
                    other => return Err(anyhow!("不支持的关系类型：{other}")),
                };
                let label = if kind == "fans" { "粉丝" } else { "关注" };
                Ok((
                    format!("读取到 {} 位{label}用户", res.items.len()),
                    serde_json::to_value(res)?,
                ))
            }

            "probe_user_forums" => {
                let portrait = args
                    .get("portrait")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| anyhow!("缺少用户标识 portrait"))?
                    .to_string();
                let fids: Vec<i64> = args
                    .get("fids")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                let top_n = args
                    .get("top_n")
                    .and_then(Value::as_u64)
                    .map(|v| (v as usize).clamp(1, 100));
                let mut res = s
                    .probe_user_forums(
                        &portrait,
                        &ProbeUserForumsRequest {
                            forum_names: Vec::new(),
                            fids,
                        },
                    )
                    .await?;
                if let Some(n) = top_n {
                    res.footprints.truncate(n);
                }
                Ok((
                    format!("交叉探测命中 {} 个活跃贴吧", res.footprints.len()),
                    serde_json::to_value(res)?,
                ))
            }

            // =================================================================
            // Wave 10H: 吧务专项、巡检控制、回放试跑、批量与账号维护补全 (15)
            // =================================================================
            "list_forum_blocks" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let page = args.get("page").and_then(Value::as_u64).map(|v| v as u32);
                let query = args
                    .get("query")
                    .and_then(Value::as_str)
                    .map(|q| q.trim().to_lowercase())
                    .filter(|q| !q.is_empty());
                let mut items = unwrap_api_result(
                    crate::routes::moderation::list_blocks_data(
                        s.clone(),
                        fid,
                        page.unwrap_or(1),
                    )
                    .await,
                )?;
                if let Some(q) = query {
                    items.retain(|b| {
                        b.user_name.to_lowercase().contains(&q)
                            || b.nick_name.to_lowercase().contains(&q)
                            || b.portrait.to_lowercase().contains(&q)
                    });
                }
                Ok((
                    format!("当前封禁名单共 {} 条", items.len()),
                    json!({ "fid": fid, "items": items }),
                ))
            }

            "list_forum_appeals" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let page = args.get("page").and_then(Value::as_u64).map(|v| v as u32);
                let items = unwrap_api_result(
                    crate::routes::moderation::list_appeals_data(
                        s.clone(),
                        fid,
                        page.unwrap_or(1),
                    )
                    .await,
                )?;
                Ok((
                    format!("待处理封禁申诉共 {} 条", items.len()),
                    json!({ "fid": fid, "items": items }),
                ))
            }

            "get_moderation_reminders" => {
                let res = unwrap_api_result(
                    crate::routes::moderation::get_reminders(
                        axum::extract::State(s.clone()),
                        axum::extract::Query(crate::routes::moderation::RemindersQuery {
                            refresh: false,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!(
                        "共 {} 条待处理封禁申诉（覆盖 {} 个管辖吧）",
                        res.total_pending_appeals,
                        res.forums.len()
                    ),
                    serde_json::to_value(res)?,
                ))
            }

            "get_patrol_status" => {
                let fid = args.get("fid").and_then(Value::as_i64);
                let mut status = unwrap_api_result(
                    crate::routes::rules::patrol_status(axum::extract::State(s.clone())).await,
                )?;
                if let Some(target_fid) = fid {
                    let forum = s.store.get_forum(target_fid).await?;
                    if let Some(obj) = status.as_object_mut() {
                        obj.insert("forum".to_string(), serde_json::to_value(forum)?);
                    }
                }
                let paused = status
                    .get("paused")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                Ok((
                    if paused {
                        "全局自动巡检当前已暂停".to_string()
                    } else {
                        "全局自动巡检运行中".to_string()
                    },
                    status,
                ))
            }

            "list_batch_jobs" => {
                let fid = args.get("fid").and_then(Value::as_i64);
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|v| (v as usize).clamp(1, 100))
                    .unwrap_or(30);
                let mut jobs = unwrap_api_result(
                    crate::routes::moderation::list_batch_jobs(axum::extract::State(s.clone()))
                        .await,
                )?;
                if let Some(target_fid) = fid {
                    jobs.retain(|j| j.fid == target_fid);
                }
                jobs.truncate(limit);
                Ok((
                    format!("共 {} 条批量任务记录", jobs.len()),
                    json!({ "jobs": jobs }),
                ))
            }

            "list_knowledge_packs" => {
                let fid = args.get("fid").and_then(Value::as_i64);
                let res = unwrap_api_result(
                    crate::routes::knowledge::list_knowledge_packs(
                        axum::extract::State(s.clone()),
                        axum::extract::Query(crate::routes::knowledge::KnowledgePacksQuery { fid }),
                    )
                    .await,
                )?;
                let enabled_cnt = res.packs.iter().filter(|p| p.enabled).count();
                Ok((
                    format!(
                        "共 {} 套内置黑话词库包（已生效 {} 套，本吧专属词条 {} 条）",
                        res.packs.len(),
                        enabled_cnt,
                        res.forum_entry_count
                    ),
                    serde_json::to_value(res)?,
                ))
            }

            "discover_capabilities" => {
                let query = args.get("query").and_then(Value::as_str);
                let category = args.get("category").and_then(Value::as_str);
                let method = args.get("method").and_then(Value::as_str);
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|v| v as usize)
                    .unwrap_or(20);
                let items = crate::capability_registry::search_capabilities(
                    query, category, method, limit,
                );
                let total_registered = crate::capability_registry::CAPABILITY_REGISTRY.len();
                Ok((
                    format!(
                        "已检索到 {} 项开放接口（当前版本共开放 {} 项业务接口）",
                        items.len(),
                        total_registered
                    ),
                    json!({
                        "total_registered": total_registered,
                        "returned": items.len(),
                        "items": items
                    }),
                ))
            }

            other => Err(anyhow!("未识别的工具动作：{other}")),
        }
    }
}
