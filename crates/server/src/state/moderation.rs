//! Live block execution with jurisdiction checks, target protection, SVIP self-healing, and audit logging.

use super::*;

impl AppState {
    pub async fn execute_block_request(
        &self,
        req: &BlockRequest,
        actor: &str,
    ) -> Result<Vec<BlockResult>> {
        if !(1..=90).contains(&req.day) {
            return Err(anyhow!("封禁天数必须在 1 至 90 天之间"));
        }
        if req.fids.is_empty() {
            return Err(anyhow!("请至少选择一个目标贴吧"));
        }
        // 在任何远程用户解析前优先校验贴吧白名单；若所有目标吧均越界立即返回 403（< 5ms）
        let guard = self.effective_test_guard();
        if guard.enabled {
            let mut fid_denied_count = 0usize;
            let mut first_fid_error: Option<String> = None;
            for fid in &req.fids {
                if let Err(err) = guard.check_forum_write(*fid) {
                    fid_denied_count += 1;
                    if first_fid_error.is_none() {
                        first_fid_error = Some(err.to_string());
                    }
                }
            }
            if fid_denied_count == req.fids.len() {
                return Err(anyhow!(
                    "{}",
                    first_fid_error.unwrap_or_else(|| {
                        "真号测试安全围栏拒绝写入：贴吧不在白名单内".to_string()
                    })
                ));
            }
        }
        let (fallback_acc_id, fallback_bduss, fallback_stoken) = self
            .auth_tuple(req.account_id.as_deref(), true)
            .await?;
        let user = self
            .tieba
            .resolve_user(&req.target, &fallback_bduss)
            .await
            .map_err(|e| anyhow!("未能定位目标用户：{e}"))?;

        // GAP-02 + R8-P2-01: 统一拦截本地保护白名单（数据库读取失败时 fail-closed 拒绝）
        match self.store.get_user_note(&normalize_portrait(&user.portrait)).await {
            Ok(Some(n)) if is_whitelisted_note(&n) => {
                return Err(anyhow!("目标用户位于本地保护白名单中，已拦截封禁操作"));
            }
            Ok(_) => {}
            Err(err) => {
                return Err(anyhow!("校验本地保护白名单失败，已安全中止封禁：{err}"));
            }
        }

        let flag_mode = req.flag_mode.unwrap_or(LoopBanFlagMode::Auto);
        let mut all_accounts = self.store.list_accounts().await.unwrap_or_default();
        let mut results = Vec::with_capacity(req.fids.len());
        let mut any_ok = false;
        let mut guard_denied_count = 0usize;
        let mut first_guard_error: Option<String> = None;

        for fid in &req.fids {
            // Lane 1: 测试双白名单硬围栏校验（优先执行，若本次请求所有目标/贴吧均被护栏拒绝则直接返回 403）
            if guard.enabled
                && let Err(err) = guard.check_user_write(*fid, user.user_id, &user.portrait)
            {
                guard_denied_count += 1;
                if first_guard_error.is_none() {
                    first_guard_error = Some(err.to_string());
                }
                let forum = self
                    .resolve_forum_by_fid(*fid, &fallback_bduss, fallback_stoken.as_deref())
                    .await;
                results.push(BlockResult {
                    fid: *fid,
                    fname: forum.fname.clone(),
                    portrait: user.portrait.clone(),
                    nick_name: user.nick_name.clone(),
                    day: req.day,
                    ok: false,
                    error_code: Some(-3),
                    message: err.to_string(),
                });
                continue;
            }

            let forum = self
                .resolve_forum_by_fid(*fid, &fallback_bduss, fallback_stoken.as_deref())
                .await;

            // 本人 / 本地白名单 / 本吧吧务保护检查
            if let Some(reason) = self
                .protected_target_reason(*fid, &user.portrait, user.user_id)
                .await?
            {
                results.push(BlockResult {
                    fid: *fid,
                    fname: forum.fname.clone(),
                    portrait: user.portrait.clone(),
                    nick_name: user.nick_name.clone(),
                    day: req.day,
                    ok: false,
                    error_code: Some(-3),
                    message: reason,
                });
                continue;
            }

            // CR-11: 按目标吧优先选择其绑定的管辖吧务账号
            let (acc_id, bduss, stoken) = if req.account_id.is_none()
                && let Some(bound_id) = forum.managed_by_account_id.as_deref()
                && let Ok(bound) = self.auth_tuple(Some(bound_id), false).await
            {
                bound
            } else {
                (
                    fallback_acc_id.clone(),
                    fallback_bduss.clone(),
                    fallback_stoken.clone(),
                )
            };

            let acc_is_svip = all_accounts
                .iter()
                .find(|a| a.id == acc_id)
                .is_some_and(|a| a.is_svip);

            // Lane 1: 封禁时长与模式合法性校验（演示模式保留确定性预检；真实模式放行 >10 天或自定义天数交由百度权威裁决）
            let precheck = if self.config.fixture_mode
                || flag_mode == LoopBanFlagMode::ForceStandard
            {
                validate_block_request(req.day, flag_mode, acc_is_svip)
            } else {
                loop_ban_flag(req.day, flag_mode)
            };
            let resolved_flag = match precheck {
                Ok(flag) => flag,
                Err(err) => {
                    results.push(BlockResult {
                        fid: *fid,
                        fname: forum.fname.clone(),
                        portrait: user.portrait.clone(),
                        nick_name: user.nick_name.clone(),
                        day: req.day,
                        ok: false,
                        error_code: Some(-2),
                        message: err.to_string(),
                    });
                    continue;
                }
            };

            // GAP-02: 封禁前二次核验目标吧务身份，禁止误封吧主/小吧主
            if let Ok(bawu_list) = self.tieba.get_bawu_info(*fid).await
                && bawu_list.iter().any(|m| {
                    (!user.portrait.is_empty() && m.portrait == user.portrait)
                        || (user.user_id > 0 && m.user_id == user.user_id)
                })
            {
                let msg = "目标属于该吧吧务成员，已安全跳过封禁".to_string();
                self.record_audit(
                    actor,
                    "block_skipped_protected",
                    &format!("{}:{}", forum.fname, user.nick_name),
                    false,
                    &msg,
                )
                .await;
                results.push(BlockResult {
                    fid: *fid,
                    fname: forum.fname.clone(),
                    portrait: user.portrait.clone(),
                    nick_name: user.nick_name.clone(),
                    day: req.day,
                    ok: false,
                    error_code: Some(-4),
                    message: msg,
                });
                continue;
            }

            match self
                .tieba
                .block(
                    &bduss,
                    *fid,
                    &forum.fname,
                    &user.portrait,
                    req.day,
                    &req.reason,
                    flag_mode,
                )
                .await
            {
                Ok(()) => {
                    any_ok = true;
                    self.read_cache.invalidate_blocks(*fid);
                    self.user_dossier_cache.invalidate_user(&user.portrait);
                    // 运行时自愈升格：真实模式下百度放行了 >10 天或自定义天数封禁，自动纠正本地超级会员标记
                    if !self.config.fixture_mode
                        && !acc_is_svip
                        && (req.day > 10 || (resolved_flag == 1 && !matches!(req.day, 1 | 3 | 10)))
                    {
                        self.update_account_svip_state(&acc_id, true, &mut all_accounts)
                            .await;
                    }
                    let mut created_msg = format!("已在{}吧封禁 {} 天", forum.fname, req.day);
                    if req.also_add_loop_ban.unwrap_or(false) {
                        match self
                            .find_active_loop_ban(&acc_id, *fid, &user.portrait)
                            .await
                        {
                            Ok(Some(existing)) => {
                                created_msg.push_str(&format!(
                                    "（已存在运行中的循环封禁任务，每 {}h 循封，未重复创建）",
                                    existing.interval_hours
                                ));
                            }
                            Ok(None) => {
                                let interval_hours = req
                                    .loop_interval_hours
                                    .filter(|v| *v > 0)
                                    .unwrap_or_else(|| default_loop_interval(req.day));
                                let now = Utc::now();
                                let task = LoopBanTask {
                                    id: Uuid::new_v4().to_string(),
                                    account_id: acc_id.clone(),
                                    fid: *fid,
                                    fname: forum.fname.clone(),
                                    portrait: user.portrait.clone(),
                                    user_id: user.user_id,
                                    nick_name: if user.nick_name.is_empty() {
                                        req.target.clone()
                                    } else {
                                        user.nick_name.clone()
                                    },
                                    day: req.day,
                                    interval_hours,
                                    reason: req.reason.clone(),
                                    total_rounds: None,
                                    executed_rounds: 1,
                                    status: LoopBanStatus::Active,
                                    last_run_at: Some(now),
                                    next_run_at: checked_next_run_at(now, interval_hours)?,
                                    last_error: None,
                                    consecutive_failures: 0,
                                    created_at: now,
                                    updated_at: now,
                                };
                                match self.store.upsert_loop_ban(&task).await {
                                    Ok(()) => {
                                        self.loop_ban_notify.notify_one();
                                        created_msg.push_str(&format!(
                                            "（已加入每 {interval_hours}h 循封队列）"
                                        ));
                                    }
                                    Err(e) => {
                                        tracing::warn!(fid = *fid, "写入循封任务失败：{e}");
                                        created_msg.push_str(&format!(
                                            "（但写入循封队列失败：{e}）"
                                        ));
                                    }
                                }
                            }
                            Err(e) => {
                                tracing::warn!(fid = *fid, "查询已有循封任务失败：{e}");
                                created_msg.push_str(&format!("（但检查循封队列失败：{e}）"));
                            }
                        }
                    }
                    let _ = stoken;
                    self.record_audit(
                        actor,
                        "block_user",
                        &format!("{}:{}", forum.fname, user.nick_name),
                        true,
                        &created_msg,
                    )
                    .await;
                    results.push(BlockResult {
                        fid: *fid,
                        fname: forum.fname,
                        portrait: user.portrait.clone(),
                        nick_name: user.nick_name.clone(),
                        day: req.day,
                        ok: true,
                        error_code: None,
                        message: created_msg,
                    });
                }
                Err(e) => {
                    let is_guard_err = matches!(e, tieba_prime_tieba::TiebaError::Guard(_));
                    if is_guard_err {
                        guard_denied_count += 1;
                        if first_guard_error.is_none() {
                            first_guard_error = Some(e.to_string());
                        }
                    }
                    let msg = if req.day > 10
                        && !e.is_auth_expired()
                        && !e.is_rate_limited_or_risk()
                        && is_svip_block_limit_error(&e)
                    {
                        // 运行时自愈降级：仅在真实模式且百度明确提示超级会员/天数受限时纠正本地状态
                        if !self.config.fixture_mode && acc_is_svip {
                            self.update_account_svip_state(&acc_id, false, &mut all_accounts)
                                .await;
                        }
                        "贴吧接口提示当前账号暂不支持 10 天以上封禁（需有效贴吧超级会员）"
                            .to_string()
                    } else {
                        e.to_string()
                    };
                    self.record_audit(
                        actor,
                        "block_user",
                        &format!("{}:{}", forum.fname, user.nick_name),
                        false,
                        &msg,
                    )
                    .await;
                    results.push(BlockResult {
                        fid: *fid,
                        fname: forum.fname,
                        portrait: user.portrait.clone(),
                        nick_name: user.nick_name.clone(),
                        day: req.day,
                        ok: false,
                        error_code: if is_guard_err { Some(-3) } else { Some(-1) },
                        message: msg,
                    });
                }
            }
        }

        if !req.fids.is_empty() && guard_denied_count == req.fids.len() {
            return Err(anyhow!(
                "{}",
                first_guard_error
                    .unwrap_or_else(|| "真号测试安全围栏拒绝写入：目标或贴吧不在白名单内".to_string())
            ));
        }

        if any_ok {
            let mut note = self
                .store
                .get_user_note(&user.portrait)
                .await?
                .unwrap_or_else(|| UserLocalNote {
                    portrait: user.portrait.clone(),
                    alias: String::new(),
                    tags: Vec::new(),
                    color: "#64748b".to_string(),
                    is_whitelisted: false,
                    memo: String::new(),
                    violation_count: 0,
                    updated_at: Utc::now(),
                });
            note.violation_count = note.violation_count.saturating_add(1);
            note.updated_at = Utc::now();
            let _ = self.store.upsert_user_note(&note).await;
            // 在 violation_count 写入落库后再失效缓存，消除写后即读旧值窗口
            self.user_card_cache
                .invalidate_user(&user.portrait, (user.user_id > 0).then_some(user.user_id));
        }

        Ok(results)
    }

}
