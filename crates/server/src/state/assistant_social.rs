//! Social, messaging, follow/bookmark, sign-in, and self-post assistant tool dispatch.

use super::*;

impl ServerAssistantExecutor {
    pub(super) async fn dispatch_social(&self, tool_name: &str, args: Value) -> Result<(String, Value)> {
        let s = &self.state;
        match tool_name {
            "create_thread" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let title = args
                    .get("title")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少帖子标题 title"))?
                    .to_string();
                let content = args
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少帖子正文 content"))?
                    .to_string();
                let fname = args
                    .get("fname")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let res = unwrap_api_result(
                    crate::routes::forums::create_thread(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(fid),
                        axum::Json(CreateThreadRequest {
                            fname,
                            title: title.clone(),
                            content,
                            account_id: None,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!("已发表主题帖「{title}」（tid={}）", res.tid),
                    serde_json::to_value(res)?,
                ))
            }

            "reply_thread" => {
                let tid = args
                    .get("tid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少帖子编号 tid"))?;
                let content = args
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少回复内容 content"))?
                    .to_string();
                let mut fid = args.get("fid").and_then(Value::as_i64).unwrap_or(0);
                let mut fname = String::new();
                if fid <= 0 {
                    let (_, bduss, _) = s.auth_tuple_or_guest(None).await?;
                    if let Ok(detail) = s.tieba.get_posts(tid, 1, false, &bduss).await {
                        fid = detail.thread.fid;
                        fname = detail.thread.fname;
                    }
                }
                if fid <= 0 {
                    return Err(anyhow!("未能识别帖子所属贴吧编号 fid，请提供 fid"));
                }
                if fname.is_empty() {
                    let (_, bduss, stoken) = s.auth_tuple_or_guest(None).await?;
                    let resolved = s.resolve_forum_by_fid(fid, &bduss, stoken.as_deref()).await;
                    let candidate = resolved.fname.trim();
                    if !candidate.is_empty()
                        && !candidate.starts_with("fid_")
                        && !candidate.starts_with("贴吧 #")
                    {
                        fname = candidate.to_string();
                    }
                }
                let quote_id = args
                    .get("quote_pid")
                    .and_then(Value::as_i64)
                    .or_else(|| args.get("reply_sub_pid").and_then(Value::as_i64));
                let res = unwrap_api_result(
                    crate::routes::forums::reply_thread(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(tid),
                        axum::Json(ReplyThreadRequest {
                            account_id: None,
                            fid,
                            fname,
                            content,
                            quote_id,
                            floor_num: None,
                            reply_uid: None,
                        }),
                    )
                    .await,
                )?;
                Ok((res.message.clone(), serde_json::to_value(res)?))
            }

            "toggle_agree" => {
                let tid = args
                    .get("tid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少帖子编号 tid"))?;
                let mut fid = args.get("fid").and_then(Value::as_i64).unwrap_or(0);
                if fid <= 0 {
                    let (_, bduss, _) = s.auth_tuple_or_guest(None).await?;
                    if let Ok(detail) = s.tieba.get_posts(tid, 1, false, &bduss).await {
                        fid = detail.thread.fid;
                    }
                }
                if fid <= 0 {
                    return Err(anyhow!("未能识别帖子所属贴吧编号 fid，请提供 fid"));
                }
                let spid = args.get("spid").and_then(Value::as_i64);
                let (pid, is_comment) = if let Some(sp) = spid {
                    (Some(sp), true)
                } else {
                    (args.get("pid").and_then(Value::as_i64), false)
                };
                let cancel = args
                    .get("cancel")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let res = unwrap_api_result(
                    crate::routes::forums::agree_thread(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(tid),
                        axum::Json(AgreeRequest {
                            account_id: None,
                            fid,
                            pid,
                            is_comment,
                            cancel,
                        }),
                    )
                    .await,
                )?;
                Ok((res.message.clone(), serde_json::to_value(res)?))
            }

            "toggle_follow_forum" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let follow = args
                    .get("follow")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| anyhow!("缺少 follow 参数"))?;
                let fname = args
                    .get("fname")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let res = unwrap_api_result(
                    crate::routes::forums::set_forum_follow(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(fid),
                        axum::Json(ForumFollowRequest {
                            account_id: None,
                            fname,
                            follow,
                        }),
                    )
                    .await,
                )?;
                Ok((res.message.clone(), serde_json::to_value(res)?))
            }

            "toggle_follow_user" => {
                let portrait = args
                    .get("portrait")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| anyhow!("缺少用户标识 portrait"))?
                    .to_string();
                let follow = args
                    .get("follow")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| anyhow!("缺少 follow 参数"))?;
                let res = unwrap_api_result(
                    crate::routes::users::follow_user(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(portrait.clone()),
                        axum::Json(crate::routes::users::FollowUserRequest {
                            follow,
                            account_id: None,
                        }),
                    )
                    .await,
                )?;
                let summary = if res.followed {
                    format!("已关注用户「{portrait}」")
                } else {
                    format!("已取消关注用户「{portrait}」")
                };
                Ok((summary, serde_json::to_value(res)?))
            }

            "toggle_bookmark" => {
                let tid = args
                    .get("tid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少帖子编号 tid"))?;
                let save = args
                    .get("save")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| anyhow!("缺少 save 参数"))?;
                if save {
                    let mut fid = args.get("fid").and_then(Value::as_i64).unwrap_or(0);
                    let mut fname = args
                        .get("fname")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let mut title = args
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let mut author_name = String::new();
                    let mut author_portrait = String::new();
                    if (fid <= 0 || title.is_empty() || fname.is_empty())
                        && let Ok((_, bduss, _)) = s.auth_tuple_or_guest(None).await
                        && let Ok(detail) = s.tieba.get_posts(tid, 1, false, &bduss).await
                    {
                        if fid <= 0 {
                            fid = detail.thread.fid;
                        }
                        if fname.is_empty() {
                            fname = detail.thread.fname;
                        }
                        if title.is_empty() {
                            title = detail.thread.title;
                        }
                        author_name = detail.thread.author.nick_name;
                        author_portrait = detail.thread.author.portrait;
                    }
                    if title.is_empty() {
                        title = format!("帖子 #{tid}");
                    }
                    let bm = unwrap_api_result(
                        crate::routes::ops::upsert_bookmark(
                            axum::extract::State(s.clone()),
                            axum::Json(UpsertBookmarkRequest {
                                tid,
                                fid,
                                fname,
                                title: title.clone(),
                                author_name,
                                author_portrait,
                                last_floor: 1,
                                last_page: Some(1),
                                note: String::new(),
                            }),
                        )
                        .await,
                    )?;
                    Ok((
                        format!("已收藏帖子「{title}」"),
                        serde_json::to_value(bm)?,
                    ))
                } else {
                    let res = unwrap_api_result(
                        crate::routes::ops::delete_bookmark(
                            axum::extract::State(s.clone()),
                            axum::extract::Path(tid),
                        )
                        .await,
                    )?;
                    Ok((format!("已取消收藏帖子 #{tid}"), res))
                }
            }

            // =================================================================
            // Wave 10H: 消息通知与贴吧私信 (5)
            // =================================================================
            "get_messages_summary" => {
                let account_id = args
                    .get("account_id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let msg = unwrap_api_result(
                    crate::routes::tieba::message_summary(
                        axum::extract::State(s.clone()),
                        axum::extract::Query(crate::routes::tieba::MessagesQuery {
                            account_id,
                            page: None,
                            force_refresh: None,
                            ..Default::default()
                        }),
                    )
                    .await,
                )?;
                let reminders = unwrap_api_result(
                    crate::routes::moderation::get_reminders(
                        axum::extract::State(s.clone()),
                        axum::extract::Query(crate::routes::moderation::RemindersQuery {
                            refresh: false,
                        }),
                    )
                    .await,
                )
                .ok();
                let summary = format!(
                    "未读回复 {}、@我 {}、粉丝 {}",
                    msg.reply_me, msg.at_me, msg.fans
                );
                Ok((
                    summary,
                    json!({
                        "unread": msg,
                        "moderation_reminders": reminders,
                    }),
                ))
            }

            "get_messages_list" => {
                let kind = args
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少消息分类 kind"))?;
                let page = args.get("page").and_then(Value::as_u64).map(|v| v as u32);
                let category = args
                    .get("category")
                    .and_then(Value::as_str)
                    .unwrap_or("all");
                match kind {
                    "replies" => {
                        let res = unwrap_api_result(
                            crate::routes::tieba::message_replies(
                                axum::extract::State(s.clone()),
                                axum::extract::Query(crate::routes::tieba::MessagesQuery {
                                    account_id: None,
                                    page,
                                    force_refresh: None,
                                    ..Default::default()
                                }),
                            )
                            .await,
                        )?;
                        Ok((
                            format!("获取到 {} 条「回复我的」消息", res.items.len()),
                            serde_json::to_value(res)?,
                        ))
                    }
                    "mentions" => {
                        let res = unwrap_api_result(
                            crate::routes::tieba::message_mentions(
                                axum::extract::State(s.clone()),
                                axum::extract::Query(crate::routes::tieba::MessagesQuery {
                                    account_id: None,
                                    page,
                                    force_refresh: None,
                                    ..Default::default()
                                }),
                            )
                            .await,
                        )?;
                        Ok((
                            format!("获取到 {} 条「@我的」消息", res.items.len()),
                            serde_json::to_value(res)?,
                        ))
                    }
                    "agrees" => {
                        let res = unwrap_api_result(
                            crate::routes::analysis::get_agree_messages(
                                axum::extract::State(s.clone()),
                                axum::extract::Query(crate::routes::analysis::AgreeMessagesQuery {
                                    page,
                                    account_id: None,
                                    ..Default::default()
                                }),
                            )
                            .await,
                        )?;
                        Ok((
                            format!("获取到 {} 条「点赞我的」消息", res.items.len()),
                            serde_json::to_value(res)?,
                        ))
                    }
                    "fans" => {
                        let res = unwrap_api_result(
                            crate::routes::analysis::get_fan_messages(
                                axum::extract::State(s.clone()),
                                axum::extract::Query(crate::routes::analysis::FanMessagesQuery {
                                    page,
                                    account_id: None,
                                    ..Default::default()
                                }),
                            )
                            .await,
                        )?;
                        Ok((
                            format!("获取到 {} 条粉丝记录", res.items.len()),
                            serde_json::to_value(res)?,
                        ))
                    }
                    "official" => {
                        let mut res = unwrap_api_result(
                            crate::routes::analysis::get_official_notices(
                                axum::extract::State(s.clone()),
                                axum::extract::Query(crate::routes::analysis::OfficialNoticesQuery::default()),
                            )
                            .await,
                        )?;
                        if category != "all" {
                            res.items.retain(|it| match category {
                                "bazhu" => it.category == "bazhu",
                                "system" => it.category == "system",
                                "activity" => matches!(
                                    it.category.as_str(),
                                    "broadcast" | "station" | "activity"
                                ),
                                _ => true,
                            });
                        }
                        Ok((
                            format!("获取到 {} 条官方/吧主通知", res.items.len()),
                            serde_json::to_value(res)?,
                        ))
                    }
                    other => Err(anyhow!("不支持的消息分类：{other}")),
                }
            }

            "list_private_message_contacts" => {
                let account_id = args
                    .get("account_id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let res = unwrap_api_result(
                    crate::routes::tieba::private_contacts(
                        axum::extract::State(s.clone()),
                        axum::extract::Query(crate::routes::tieba::PrivateContactsQuery {
                            account_id,
                            offset: None,
                            refresh: None,
                            force: None,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!("共 {} 个私信会话", res.contacts.len()),
                    serde_json::to_value(res)?,
                ))
            }

            "get_private_message_history" => {
                let chat_uid = args
                    .get("chat_uid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少对方用户编号 chat_uid"))?;
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|v| (v as usize).clamp(1, 200));
                let mut res = unwrap_api_result(
                    crate::routes::tieba::private_messages(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(chat_uid),
                        axum::extract::Query(crate::routes::tieba::PrivateMessagesQuery {
                            account_id: None,
                            cursor: None,
                            last_msg_id: None,
                        }),
                    )
                    .await,
                )?;
                if let Some(max_n) = limit
                    && res.messages.len() > max_n
                {
                    let start = res.messages.len() - max_n;
                    res.messages = res.messages.split_off(start);
                }
                Ok((
                    format!("获取到 {} 条私信记录", res.messages.len()),
                    serde_json::to_value(res)?,
                ))
            }

            "send_private_message" => {
                let mut chat_uid = args.get("chat_uid").and_then(Value::as_i64).unwrap_or(0);
                let content = args
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少私信内容 content"))?
                    .to_string();
                if chat_uid <= 0
                    && let Some(portrait) = args
                        .get("portrait")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                {
                    let (_, bduss, _) = s.auth_tuple_or_guest(None).await?;
                    if let Ok(card) = s.tieba.resolve_user(portrait, &bduss).await {
                        chat_uid = card.user_id;
                    }
                }
                if chat_uid <= 0 {
                    return Err(anyhow!("缺少有效的对方用户编号 chat_uid"));
                }
                let res = unwrap_api_result(
                    crate::routes::analysis::send_private_message(
                        axum::extract::State(s.clone()),
                        axum::Json(SendPrivateMessageRequest {
                            chat_uid,
                            content,
                            account_id: None,
                        }),
                    )
                    .await,
                )?;
                let summary = if res.sent {
                    format!("已向用户 #{chat_uid} 发送私信")
                } else {
                    res.reason
                        .clone()
                        .unwrap_or_else(|| "私信发送未成功，已返回网页直达链接".to_string())
                };
                Ok((summary, serde_json::to_value(res)?))
            }

            // =================================================================
            // Wave 10H: 发现浏览、全站检索与用户关系链 (7)
            // =================================================================
            "sign_all_forums" => {
                let account_id = args.get("account_id").and_then(Value::as_str);
                let result = crate::routes::ops::run_account_sign_all(s, account_id, false)
                    .await
                    .map_err(|e| anyhow!("{}", e.message))?;
                Ok((
                    format!(
                        "一键签到完成：成功 {}，已签 {}，失败 {}",
                        result.signed, result.already_signed, result.failed
                    ),
                    serde_json::to_value(result)?,
                ))
            }
            "sign_single_forum" => {
                let fid = args
                    .get("fid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| anyhow!("缺少贴吧编号 fid"))?;
                let fname = args
                    .get("fname")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string);
                let account_id = args
                    .get("account_id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let entry = unwrap_api_result(
                    crate::routes::ops::sign_single_forum(
                        axum::extract::State(s.clone()),
                        axum::Json(SignForumRequest {
                            account_id,
                            fid,
                            fname,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!("{}吧签到：{}", entry.fname, entry.message),
                    serde_json::to_value(entry)?,
                ))
            }

            "preview_unfollow_forums" => {
                let account_id_opt = args.get("account_id").and_then(Value::as_str);
                let (acc_id, bduss, _) = s.auth_tuple(account_id_opt, false).await?;
                let max_level = args
                    .get("max_level")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32);
                let mut fids: Vec<i64> = Vec::new();
                if let Ok(snap) = s.tieba.get_forum_list_for_sign(&bduss).await {
                    for f in snap.forums {
                        if max_level.is_none_or(|lv| f.user_level <= lv) {
                            fids.push(f.fid);
                        }
                    }
                }
                if fids.is_empty()
                    && let Ok(followed) = s.tieba.get_follow_forums(&bduss).await
                {
                    fids = followed.into_iter().map(|f| f.fid).collect();
                }
                if fids.is_empty() {
                    return Ok((
                        "未找到符合条件的关注贴吧".to_string(),
                        json!({
                            "plan_id": "",
                            "eligible_count": 0,
                            "excluded_count": 0,
                            "items": []
                        }),
                    ));
                }
                let res = unwrap_api_result(
                    crate::routes::ops::preview_unfollow(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(acc_id),
                        axum::Json(UnfollowPreviewRequest {
                            fids,
                            exclude_managed: true,
                        }),
                    )
                    .await,
                )?;
                Ok((
                    format!(
                        "预览完成：可取关 {} 个贴吧，已保护 {} 个管辖吧（plan_id={}）",
                        res.eligible_count, res.excluded_count, res.plan_id
                    ),
                    serde_json::to_value(res)?,
                ))
            }

            "unfollow_forums_execute" => {
                let account_id = args
                    .get("account_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少 account_id"))?
                    .to_string();
                let plan_id = args
                    .get("plan_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少 plan_id"))?
                    .to_string();
                let progress = crate::routes::ops::execute_unfollow(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(account_id),
                    axum::Json(UnfollowExecuteRequest {
                        plan_id,
                        selected_fids: None,
                    }),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("已执行批量取关：成功 {}，失败 {}", progress.succeeded, progress.failed),
                    serde_json::to_value(progress)?,
                ))
            }
            "scan_self_posts" => {
                let account_id_opt = args.get("account_id").and_then(Value::as_str);
                let (acc_id, _, _) = s.auth_tuple(account_id_opt, false).await?;
                let fid = args.get("fid").and_then(Value::as_i64);
                let max_pages = args
                    .get("max_pages")
                    .and_then(Value::as_u64)
                    .map(|v| (v as u32).clamp(1, 10))
                    .unwrap_or(2);
                let keyword = args
                    .get("keyword")
                    .and_then(Value::as_str)
                    .map(|k| k.trim().to_lowercase())
                    .filter(|k| !k.is_empty());
                let mut res = unwrap_api_result(
                    crate::routes::ops::scan_self_posts(
                        axum::extract::State(s.clone()),
                        axum::extract::Path(acc_id),
                        axum::Json(SelfPostsScanRequest {
                            fid,
                            max_pages: Some(max_pages),
                            include_threads: true,
                            include_posts: true,
                        }),
                    )
                    .await,
                )?;
                if let Some(kw) = keyword
                    && let Some(crate::ops::BatchPlanPayload::SelfClean {
                        account_id: plan_acc,
                        portrait,
                        items,
                    }) = s.batch_plans.consume(&res.plan_id)
                {
                    let filtered: Vec<_> = items
                        .into_iter()
                        .filter(|it| {
                            it.title.to_lowercase().contains(&kw)
                                || it.snippet.to_lowercase().contains(&kw)
                        })
                        .collect();
                    res.threads_count = filtered.iter().filter(|i| i.pid.is_none()).count() as u32;
                    res.posts_count = filtered.iter().filter(|i| i.pid.is_some()).count() as u32;
                    res.sample_items = filtered.iter().take(30).cloned().collect();
                    let (new_plan_id, expires_at) = s.batch_plans.insert(
                        crate::ops::BatchPlanPayload::SelfClean {
                            account_id: plan_acc,
                            portrait,
                            items: filtered,
                        },
                    );
                    res.plan_id = new_plan_id;
                    res.expires_at = expires_at;
                }
                let total_found = res.threads_count + res.posts_count;
                Ok((
                    format!(
                        "扫描到 {total_found} 条可清理记录（主题帖 {} / 回复 {}，plan_id={}）",
                        res.threads_count, res.posts_count, res.plan_id
                    ),
                    serde_json::to_value(res)?,
                ))
            }

            "self_posts_delete" => {
                let account_id = args
                    .get("account_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少 account_id"))?
                    .to_string();
                let plan_id = args
                    .get("plan_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("缺少 plan_id"))?
                    .to_string();
                let progress = crate::routes::ops::delete_self_posts(
                    axum::extract::State(s.clone()),
                    axum::extract::Path(account_id),
                    axum::Json(SelfPostsDeleteRequest { plan_id }),
                )
                .await
                .map_err(|e| anyhow!("{}", e.message))?
                .0
                .data;
                Ok((
                    format!("已执行本人发帖清理：成功 {}，失败 {}", progress.succeeded, progress.failed),
                    serde_json::to_value(progress)?,
                ))
            }

            // --- EmbeddedBrowser ---

            other => Err(anyhow!("未识别的工具动作：{other}")),
        }
    }
}
