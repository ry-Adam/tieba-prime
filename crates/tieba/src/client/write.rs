use super::*;

impl RealTiebaClient {
    pub(super) async fn reply_thread_impl(
        &self,
        fid: i64,
        fname: &str,
        tid: i64,
        content: &str,
        bduss: &str,
        stoken: &str,
    ) -> Result<i64> {
        if fid <= 0 || tid <= 0 {
            return Err(TiebaError::Invalid("贴吧或帖子编号无效"));
        }
        let body_text = content.trim();
        if body_text.is_empty() {
            return Err(TiebaError::Invalid("回复内容不能为空"));
        }
        if bduss.trim().is_empty() {
            return Err(TiebaError::Invalid("登录状态失效，请重新登录"));
        }
        // 真号测试双白名单硬围栏：同时校验 fid 与 tid 目标
        self.guard.check_forum_write(fid)?;
        self.guard.check_target_write(fid, &tid.to_string())?;
        let clean_name = if fname.trim().is_empty() {
            self.forum_name(fid).await?
        } else {
            fname.trim().to_string()
        };
        self.replies.until_ready().await;
        let stoken_opt = (!stoken.trim().is_empty()).then_some(stoken.trim());
        let initial_tbs = self.tbs(bduss, stoken_opt).await?;
        let in_cooldown = self.is_reply_app_in_cooldown(bduss);
        if in_cooldown
            && let Ok(Some((pid, _))) = self
                .web_reply_fallback(
                    fid,
                    &clean_name,
                    tid,
                    body_text,
                    None,
                    None,
                    &initial_tbs,
                    bduss,
                    stoken_opt,
                )
                .await
        {
            return Ok(pid.unwrap_or(0));
        }

        let attempt_reply = |tbs: String, override_stoken: Option<Option<String>>| {
            let clean_name = clean_name.clone();
            async move {
                let mut fields = form![
                    "fid" => fid,
                    "kw" => clean_name,
                    "tid" => tid,
                    "content" => body_text,
                    "tbs" => tbs,
                    "is_ad" => 0,
                    "anonymous" => 0,
                    "new_vcode" => 1,
                    "vcode_tag" => 12,
                    "from" => "1021099l",
                    "subapp_type" => "mini",
                    "timestamp" => Utc::now().timestamp_millis(),
                ];
                let chosen_stoken = match override_stoken {
                    Some(st) => st,
                    None => self.effective_tieba_stoken(bduss, stoken_opt),
                };
                if let Some(st) = chosen_stoken {
                    fields.push(("stoken".into(), st));
                }
                let form = match app_form_with_version(fields, bduss, ROUND9_CLIENT_VERSION) {
                    Ok(f) => f,
                    Err(e) => return WriteAuthOutcome::Fatal(e),
                };
                let res =
                    match send(self.http.post(format!("{APP}/c/c/post/add")).form(&form)).await {
                        Ok(r) => r,
                        Err(e) => return WriteAuthOutcome::Fatal(e),
                    };
                let body = match bytes(res).await {
                    Ok(b) => b,
                    Err(e) => return WriteAuthOutcome::Fatal(e),
                };
                let v: Value = match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(_) => return WriteAuthOutcome::Fatal(TiebaError::Protocol("回帖响应")),
                };
                let Some(code) = extract_write_error_code_with_errno(&v) else {
                    return WriteAuthOutcome::Fatal(TiebaError::Protocol("回帖响应状态码"));
                };
                let err_msg = extract_write_error_msg(&v);
                if response_requires_vcode(code, &err_msg, &v) {
                    if !in_cooldown
                        && let Ok(Some((pid, _))) = self
                            .web_reply_fallback(
                                fid,
                                &clean_name,
                                tid,
                                body_text,
                                None,
                                None,
                                &tbs,
                                bduss,
                                stoken_opt,
                            )
                            .await
                    {
                        self.mark_reply_app_cooldown(bduss);
                        return WriteAuthOutcome::Ok(pid.unwrap_or(0));
                    }
                    // 双通道均要求验证时，直接映射为安全验证错误交由上层处理（严禁自动打码）
                    return WriteAuthOutcome::Fatal(TiebaError::remote_msg(
                        2150040,
                        "需要在贴吧完成安全验证",
                    ));
                }
                if code != 0 {
                    if is_app_auth_error_code(code) {
                        return WriteAuthOutcome::AuthFailed(code);
                    }
                    let mapped = if err_msg.contains("验证码")
                        || err_msg.contains("安全验证")
                        || err_msg.contains("风险")
                        || err_msg.contains("频繁")
                    {
                        TiebaError::remote_msg(code, "需要在贴吧完成安全验证")
                    } else if err_msg.contains("禁言") || err_msg.contains("封禁") {
                        TiebaError::remote_msg(code, "当前账号在该吧被禁言或封禁，无法回复")
                    } else if err_msg.contains("锁定") || err_msg.contains("无法回复") {
                        TiebaError::remote_msg(code, "帖子已锁定，无法回复")
                    } else if err_msg.contains("已删除")
                        || err_msg.contains("已被删除")
                        || err_msg.contains("不存在")
                    {
                        TiebaError::remote_msg(code, "内容不存在或已被删除")
                    } else if is_auth_error_msg(&err_msg) {
                        TiebaError::remote_msg(code, "登录状态失效，请重新登录")
                    } else {
                        TiebaError::remote_with_msg(code, &err_msg)
                    };
                    return WriteAuthOutcome::Fatal(mapped);
                }
                let pid = match [
                    num(&v["pid"]),
                    num(&v["data"]["pid"]),
                    num(&v["info"]["pid"]),
                    string(&v["pid"]).parse::<i64>().unwrap_or(0),
                ]
                .into_iter()
                .find(|id| *id > 0)
                {
                    Some(id) => id,
                    None => return WriteAuthOutcome::Fatal(TiebaError::Protocol("回帖响应")),
                };
                if in_cooldown {
                    self.clear_reply_app_cooldown(bduss);
                }
                WriteAuthOutcome::Ok(pid)
            }
        };

        match attempt_reply(initial_tbs.clone(), None).await {
            WriteAuthOutcome::Ok(pid) => Ok(pid),
            WriteAuthOutcome::Fatal(err) => Err(err),
            WriteAuthOutcome::AuthFailed(code) => {
                let clean_name_fb = clean_name.clone();
                recover_write_auth_error(
                    code,
                    initial_tbs,
                    || async {
                        self.invalidate_tbs(bduss).await;
                        self.invalidate_stoken(bduss);
                    },
                    || async { self.sync_tieba_stoken(bduss, None).await.ok().flatten() },
                    |synced_st| async move { self.tbs(bduss, synced_st.as_deref()).await },
                    |fresh_tbs, synced_st| attempt_reply(fresh_tbs, Some(synced_st)),
                    |fresh_tbs, synced_st| async move {
                        self.web_reply_fallback(
                            fid,
                            &clean_name_fb,
                            tid,
                            body_text,
                            None,
                            None,
                            &fresh_tbs,
                            bduss,
                            synced_st.as_deref(),
                        )
                        .await
                        .map(|opt| opt.map(|(pid, _)| pid.unwrap_or(0)))
                    },
                    || self.mark_reply_app_cooldown(bduss),
                    "登录状态失效，请重新登录",
                )
                .await
            }
        }
    }

    pub(super) async fn create_thread_impl(
        &self,
        fid: i64,
        fname: &str,
        title: &str,
        content: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<CreateThreadResult> {
        if fid <= 0 {
            return Err(TiebaError::Invalid("贴吧编号无效"));
        }
        if bduss.trim().is_empty() {
            return Err(TiebaError::Invalid("登录状态失效，请重新登录"));
        }
        // 真号测试双白名单硬围栏（防止自动化测试误触真实数据）
        self.guard.check_scope(fid)?;
        let title_text = title.trim();
        if title_text.is_empty() {
            return Err(TiebaError::Invalid("帖子标题不能为空"));
        }
        if title_text.chars().count() > 60 {
            return Err(TiebaError::Invalid("帖子标题不能超过 60 个字符"));
        }
        let body_text = content.trim();
        if body_text.is_empty() {
            return Err(TiebaError::Invalid("帖子正文不能为空"));
        }
        if body_text.chars().count() > 5000 {
            return Err(TiebaError::Invalid("帖子正文不能超过 5000 个字符"));
        }
        let stoken_opt = stoken.map(str::trim).filter(|s| !s.is_empty());
        token(bduss, stoken_opt)?;
        let trimmed_fname = fname.trim().trim_end_matches('吧').trim();
        let clean_name = if trimmed_fname.is_empty() {
            self.forum_name(fid)
                .await?
                .trim()
                .trim_end_matches('吧')
                .to_string()
        } else {
            trimmed_fname.to_string()
        };
        self.replies.until_ready().await;
        let initial_tbs = self.tbs(bduss, stoken_opt).await?;
        let attempt_create = |tbs: String, override_stoken: Option<Option<String>>| {
            let clean_name = clean_name.clone();
            async move {
                let mut raw_form = form![
                    "fid" => fid,
                    "kw" => clean_name,
                    "tbs" => tbs,
                    "title" => title_text,
                    "content" => body_text,
                    "anonymous" => "0",
                    "is_ntitle" => "0",
                    "new_vcode" => "1",
                    "vcode_tag" => "12",
                    "can_no_forum" => "0",
                    "is_feedback" => "0",
                    "takephoto_num" => "0",
                    "entrance_type" => "0",
                    "from_fourm_id" => fid
                ];
                let chosen_stoken = match override_stoken {
                    Some(st) => st,
                    None => self.effective_tieba_stoken(bduss, stoken_opt),
                };
                if let Some(st) = chosen_stoken {
                    raw_form.push(("stoken".into(), st));
                }
                let form = match app_form_with_version(raw_form, bduss, ROUND9_CLIENT_VERSION) {
                    Ok(f) => f,
                    Err(e) => return WriteAuthOutcome::Fatal(e),
                };
                let res =
                    match send(self.http.post(format!("{APP}/c/c/thread/add")).form(&form)).await {
                        Ok(r) => r,
                        Err(e) => return WriteAuthOutcome::Fatal(e),
                    };
                let body = match bytes(res).await {
                    Ok(b) => b,
                    Err(e) => return WriteAuthOutcome::Fatal(e),
                };
                let v: Value = match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(_) => return WriteAuthOutcome::Fatal(TiebaError::Protocol("发帖响应")),
                };
                let Some(code) = extract_write_error_code_with_errno(&v) else {
                    return WriteAuthOutcome::Fatal(TiebaError::Protocol("发帖响应状态码"));
                };
                let err_msg = extract_write_error_msg(&v);
                if response_requires_vcode(code, &err_msg, &v) {
                    return WriteAuthOutcome::Fatal(TiebaError::remote_msg(
                        2150040,
                        "触发贴吧发帖验证或频率限制，请稍后再试",
                    ));
                }
                if code != 0 {
                    if is_app_auth_error_code(code) {
                        return WriteAuthOutcome::AuthFailed(code);
                    }
                    let mapped = if matches!(
                        code,
                        5 | 6 | 40 | 220034 | 2150040 | 1990055 | 340006
                    ) || err_msg.contains("验证码")
                        || err_msg.contains("安全验证")
                        || err_msg.contains("风险")
                        || err_msg.contains("频繁")
                    {
                        TiebaError::remote_msg(code, "触发贴吧发帖验证或频率限制，请稍后再试")
                    } else if matches!(code, 300003 | 230008 | 310010 | 340003)
                        || err_msg.contains("禁言")
                        || err_msg.contains("封禁")
                    {
                        TiebaError::remote_msg(code, "当前账号在该吧被禁言或封禁，无法发帖")
                    } else if err_msg.contains("敏感")
                        || err_msg.contains("违禁")
                        || err_msg.contains("违规")
                    {
                        TiebaError::remote_msg(code, "标题或内容包含受限词汇，请修改后重试")
                    } else if matches!(code, 403 | 230007)
                        || err_msg.contains("等级")
                        || err_msg.contains("仅吧务")
                        || err_msg.contains("权限")
                    {
                        TiebaError::remote_msg(code, "当前账号等级不足或本吧仅允许吧务发帖")
                    } else if matches!(code, 1 | 401 | 110001 | 110002)
                        || is_auth_error_msg(&err_msg)
                    {
                        TiebaError::remote_msg(code, "登录状态失效，请重新登录")
                    } else {
                        TiebaError::remote_with_msg(code, &err_msg)
                    };
                    return WriteAuthOutcome::Fatal(mapped);
                }
                let tid = match [
                    num(&v["tid"]),
                    num(&v["thread_id"]),
                    num(&v["data"]["tid"]),
                    num(&v["info"]["tid"]),
                    string(&v["tid"]).parse::<i64>().unwrap_or(0),
                ]
                .into_iter()
                .find(|id| *id > 0)
                {
                    Some(id) => id,
                    None => return WriteAuthOutcome::Fatal(TiebaError::Protocol("发帖响应")),
                };
                let pid = [
                    num(&v["pid"]),
                    num(&v["data"]["pid"]),
                    num(&v["info"]["pid"]),
                    string(&v["pid"]).parse::<i64>().unwrap_or(0),
                ]
                .into_iter()
                .find(|id| *id > 0)
                .unwrap_or(0);
                WriteAuthOutcome::Ok((tid, pid))
            }
        };
        let (tid, pid) = match attempt_create(initial_tbs.clone(), None).await {
            WriteAuthOutcome::Ok(pair) => pair,
            WriteAuthOutcome::Fatal(err) => return Err(err),
            WriteAuthOutcome::AuthFailed(code) => {
                recover_write_auth_error(
                    code,
                    initial_tbs,
                    || async {
                        self.invalidate_tbs(bduss).await;
                        self.invalidate_stoken(bduss);
                    },
                    || async { self.sync_tieba_stoken(bduss, None).await.ok().flatten() },
                    |synced_st| async move { self.tbs(bduss, synced_st.as_deref()).await },
                    |fresh_tbs, synced_st| attempt_create(fresh_tbs, Some(synced_st)),
                    |_, _| async { Ok(None) },
                    || {},
                    "登录状态失效，请重新登录",
                )
                .await?
            }
        };
        Ok(CreateThreadResult {
            tid,
            pid,
            fid,
            fname: clean_name,
            title: title_text.to_string(),
            message: "发帖成功".to_string(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn agree_impl(
        &self,
        fid: i64,
        tid: i64,
        pid: Option<i64>,
        is_comment: bool,
        cancel: bool,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<AgreeResult> {
        self.guard.check_scope(fid)?;
        if fid <= 0 || tid <= 0 {
            return Err(TiebaError::Invalid("贴吧或帖子编号无效"));
        }
        let target_pid = pid.filter(|p| *p > 0).unwrap_or(0);
        let guard_target = if target_pid > 0 {
            target_pid.to_string()
        } else {
            tid.to_string()
        };
        self.guard.check_target_write(fid, &guard_target)?;
        let obj_type = if target_pid == 0 {
            3
        } else if is_comment {
            2
        } else {
            1
        };
        let op_type = if cancel { 1 } else { 0 };
        self.interactions.until_ready().await;
        let op_agree_once = |tbs: String, req_pid: i64, req_obj_type: i32| async move {
            let mut fields = form![
                "thread_id" => tid,
                "post_id" => req_pid,
                "obj_type" => req_obj_type,
                "op_type" => op_type,
                "agree_type" => 2,
                "forum_id" => fid,
                "is_comment" => if is_comment { 1 } else { 0 },
                "tbs" => tbs,
                "timestamp" => Utc::now().timestamp_millis(),
            ];
            if let Some(st) = self.effective_tieba_stoken(bduss, stoken) {
                fields.push(("stoken".into(), st));
            }
            let form = app_form_with_version(fields, bduss, ROUND9_CLIENT_VERSION)?;
            let raw = bytes(
                send(
                    self.http
                        .post(format!("{APP}/c/c/agree/opAgree"))
                        .form(&form),
                )
                .await?,
            )
            .await?;
            let v: Value =
                serde_json::from_slice(&raw).map_err(|_| TiebaError::Protocol("点赞响应"))?;
            let code =
                extract_write_error_code(&v).ok_or(TiebaError::Protocol("点赞响应状态码"))?;
            if code != 0 && !matches!(code, 3280001 | 3280002 | 3280004) {
                let err_msg = extract_write_error_msg(&v);
                return Err(agree_remote_error(code, &err_msg));
            }
            Ok::<i64, TiebaError>(code)
        };
        self.with_tbs_retry(bduss, stoken, |tbs| async move {
            let code = if target_pid == 0 {
                self.execute_thread_agree_with_strategy(
                    tid,
                    cancel,
                    |req_pid, req_obj_type| op_agree_once(tbs.clone(), req_pid, req_obj_type),
                    || self.resolve_first_post_id(tid, bduss),
                )
                .await?
            } else {
                op_agree_once(tbs, target_pid, obj_type).await?
            };
            if code != 0 {
                return Err(agree_remote_error(code, ""));
            }
            Ok(())
        })
        .await?;
        Ok(AgreeResult {
            agreed: !cancel,
            tid,
            pid: (target_pid > 0).then_some(target_pid),
            message: if cancel {
                "已取消点赞".to_string()
            } else {
                "点赞成功".to_string()
            },
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn reply_post_impl(
        &self,
        fid: i64,
        fname: &str,
        tid: i64,
        content: &str,
        quote_id: Option<i64>,
        floor_num: Option<u32>,
        reply_uid: Option<i64>,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<ReplyThreadResult> {
        self.guard.check_scope(fid)?;
        self.guard.check_target_write(fid, &tid.to_string())?;
        if fid <= 0 || tid <= 0 {
            return Err(TiebaError::Invalid("贴吧或帖子编号无效"));
        }
        let body_text = content.trim();
        if body_text.is_empty() {
            return Err(TiebaError::Invalid("回复内容不能为空"));
        }
        if body_text.chars().count() > 4000 {
            return Err(TiebaError::Invalid("回复内容不能超过 4000 字"));
        }
        let clean_name = if fname.trim().is_empty() {
            self.forum_name(fid).await?
        } else {
            fname.trim().trim_end_matches('吧').trim().to_string()
        };
        if clean_name.is_empty() {
            return Err(TiebaError::Invalid("贴吧名称无效"));
        }
        self.replies.until_ready().await;
        let initial_tbs = self.tbs(bduss, stoken).await?;
        let in_cooldown = self.is_reply_app_in_cooldown(bduss);
        if in_cooldown
            && let Ok(Some((pid, floor))) = self
                .web_reply_fallback(
                    fid,
                    &clean_name,
                    tid,
                    body_text,
                    quote_id,
                    floor_num,
                    &initial_tbs,
                    bduss,
                    stoken,
                )
                .await
        {
            return Ok(ReplyThreadResult {
                tid,
                pid,
                floor,
                message: if quote_id.is_some_and(|v| v > 0) {
                    "楼中楼回复成功".to_string()
                } else {
                    "回复成功".to_string()
                },
                needs_captcha: false,
            });
        }
        let reply_msg = || {
            if quote_id.is_some_and(|v| v > 0) {
                "楼中楼回复成功".to_string()
            } else {
                "回复成功".to_string()
            }
        };
        let attempt_reply = |tbs: String, override_stoken: Option<Option<String>>| {
            let clean_name = clean_name.clone();
            async move {
                let mut fields = form![
                    "fid" => fid,
                    "kw" => clean_name,
                    "tid" => tid,
                    "content" => body_text,
                    "tbs" => tbs,
                    "anonymous" => 0,
                    "is_ad" => 0,
                    "new_vcode" => 1,
                    "vcode_tag" => 12,
                    "from" => "1021099l",
                    "subapp_type" => "mini",
                    "timestamp" => Utc::now().timestamp_millis(),
                ];
                let chosen_stoken = match override_stoken {
                    Some(st) => st,
                    None => self.effective_tieba_stoken(bduss, stoken),
                };
                if let Some(st) = chosen_stoken {
                    fields.push(("stoken".into(), st));
                }
                if let Some(qid) = quote_id.filter(|v| *v > 0) {
                    fields.push(("quote_id".into(), qid.to_string()));
                    fields.push(("is_floor".into(), "1".into()));
                    fields.push(("repostid".into(), qid.to_string()));
                    if let Some(fn_num) = floor_num.filter(|v| *v > 0) {
                        fields.push(("floor_num".into(), fn_num.to_string()));
                    }
                    if let Some(uid) = reply_uid.filter(|v| *v > 0) {
                        fields.push(("reply_uid".into(), uid.to_string()));
                    }
                }
                let form = match app_form_with_version(fields, bduss, ROUND9_CLIENT_VERSION) {
                    Ok(f) => f,
                    Err(e) => return WriteAuthOutcome::Fatal(e),
                };
                let raw = match send(self.http.post(format!("{APP}/c/c/post/add")).form(&form)).await
                {
                    Ok(res) => match bytes(res).await {
                        Ok(b) => b,
                        Err(e) => return WriteAuthOutcome::Fatal(e),
                    },
                    Err(e) => return WriteAuthOutcome::Fatal(e),
                };
                let v: Value = match serde_json::from_slice(&raw) {
                    Ok(v) => v,
                    Err(_) => return WriteAuthOutcome::Fatal(TiebaError::Protocol("回帖响应")),
                };
                let Some(code) = extract_write_error_code(&v) else {
                    return WriteAuthOutcome::Fatal(TiebaError::Protocol("回帖响应状态码"));
                };
                let err_msg = extract_write_error_msg(&v);
                if response_requires_vcode(code, &err_msg, &v) {
                    if !in_cooldown
                        && let Ok(Some((pid, floor))) = self
                            .web_reply_fallback(
                                fid,
                                &clean_name,
                                tid,
                                body_text,
                                quote_id,
                                floor_num,
                                &tbs,
                                bduss,
                                stoken,
                            )
                            .await
                    {
                        self.mark_reply_app_cooldown(bduss);
                        return WriteAuthOutcome::Ok(ReplyThreadResult {
                            tid,
                            pid,
                            floor,
                            message: reply_msg(),
                            needs_captcha: false,
                        });
                    }
                    return WriteAuthOutcome::Ok(ReplyThreadResult {
                        tid,
                        pid: None,
                        floor: None,
                        message: "触发贴吧发帖验证，请稍后重试或在内嵌网页完成验证".to_string(),
                        needs_captcha: true,
                    });
                }
                if code != 0 {
                    if is_app_auth_error_code(code) {
                        return WriteAuthOutcome::AuthFailed(code);
                    }
                    let msg = match code {
                        220001 | 220002 => "当前账号在此贴吧受限，暂时无法回帖",
                        300001 | 310002 => "帖子不存在或已被删除",
                        _ => write_error_message_from_msg(&err_msg, "请稍后重试"),
                    };
                    return WriteAuthOutcome::Fatal(TiebaError::remote_msg(code, msg));
                }
                let pid = [
                    num(&v["pid"]),
                    num(&v["data"]["pid"]),
                    num(&v["info"]["pid"]),
                ]
                .into_iter()
                .find(|id| *id > 0);
                let floor = [
                    num(&v["floor"]),
                    num(&v["data"]["floor"]),
                    num(&v["info"]["floor"]),
                    num(&v["data"]["floor_num"]),
                ]
                .into_iter()
                .find(|f| *f > 0)
                .and_then(|f| u32::try_from(f).ok());
                if in_cooldown {
                    self.clear_reply_app_cooldown(bduss);
                }
                WriteAuthOutcome::Ok(ReplyThreadResult {
                    tid,
                    pid,
                    floor,
                    message: reply_msg(),
                    needs_captcha: false,
                })
            }
        };
        match attempt_reply(initial_tbs.clone(), None).await {
            WriteAuthOutcome::Ok(res) => Ok(res),
            WriteAuthOutcome::Fatal(err) => Err(err),
            WriteAuthOutcome::AuthFailed(code) => {
                let clean_name_fb = clean_name.clone();
                recover_write_auth_error(
                    code,
                    initial_tbs,
                    || async {
                        self.invalidate_tbs(bduss).await;
                        self.invalidate_stoken(bduss);
                    },
                    || async { self.sync_tieba_stoken(bduss, None).await.ok().flatten() },
                    |synced_st| async move { self.tbs(bduss, synced_st.as_deref()).await },
                    |fresh_tbs, synced_st| attempt_reply(fresh_tbs, Some(synced_st)),
                    |fresh_tbs, synced_st| async move {
                        self.web_reply_fallback(
                            fid,
                            &clean_name_fb,
                            tid,
                            body_text,
                            quote_id,
                            floor_num,
                            &fresh_tbs,
                            bduss,
                            synced_st.as_deref(),
                        )
                        .await
                        .map(|opt| {
                            opt.map(|(pid, floor)| ReplyThreadResult {
                                tid,
                                pid,
                                floor,
                                message: reply_msg(),
                                needs_captcha: false,
                            })
                        })
                    },
                    || self.mark_reply_app_cooldown(bduss),
                    "当前账号登录已失效，请重新登录",
                )
                .await
            }
        }
    }
}
