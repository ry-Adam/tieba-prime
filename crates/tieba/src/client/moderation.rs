use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DeleteState {
    Deleted { uid: i64, portrait: String },
    Recovering { uid: i64, portrait: String },
}

/// 按执行账号摘要与内容键记录本实例已确认删除成功的对象，防止失败误登、跨账号恢复与并发重复恢复。
#[derive(Default)]
pub(super) struct DeleteLedger(HashMap<DeleteOwnerKey, DeleteState>);

impl DeleteLedger {
    pub(super) fn record_deleted(&mut self, actor: &str, key: ContentKey, uid: i64, portrait: String) {
        self.0.insert(
            (actor.to_string(), key),
            DeleteState::Deleted { uid, portrait },
        );
    }

    pub(super) fn begin_recover(
        &mut self,
        actor: &str,
        key: ContentKey,
        guard: &TestWriteGuard,
    ) -> Result<()> {
        let entry_key = (actor.to_string(), key);
        let state = self
            .0
            .get_mut(&entry_key)
            .ok_or(TiebaError::Invalid("仅可恢复当前账号本次测试已确认删除的帖子"))?;
        match state {
            DeleteState::Recovering { .. } => {
                Err(TiebaError::Invalid("该帖子正在恢复中，请勿重复操作"))
            }
            DeleteState::Deleted { uid, portrait } => {
                guard.check_identity(key.0, *uid, portrait)?;
                let uid = *uid;
                let portrait = portrait.clone();
                *state = DeleteState::Recovering { uid, portrait };
                Ok(())
            }
        }
    }

    pub(super) fn finish_recover(&mut self, actor: &str, key: ContentKey) {
        self.0.remove(&(actor.to_string(), key));
    }

    pub(super) fn abort_recover(&mut self, actor: &str, key: ContentKey) {
        if let Some(state) = self.0.get_mut(&(actor.to_string(), key))
            && let DeleteState::Recovering { uid, portrait } = state
        {
            *state = DeleteState::Deleted {
                uid: *uid,
                portrait: portrait.clone(),
            };
        }
    }
}


impl RealTiebaClient {
    pub(super) async fn appeals_page(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Page<UnblockAppeal>> {
        let v = self
            .web_form(
                "getBawuAppealList",
                b,
                s,
                form!["fn"=>"-","fid"=>fid,"pn"=>page(p)?,"rn"=>50,"query"=>""],
            )
            .await?;
        let data = &v["data"];
        if !data.is_object() || (!data["appeal_list"].is_null() && !data["appeal_list"].is_array())
        {
            return Err(TiebaError::Protocol("申诉列表"));
        }
        let mut items: Vec<UnblockAppeal> = data["appeal_list"]
            .as_array()
            .into_iter()
            .flatten()
            .map(parse::appeal)
            .collect::<Result<_>>()?;
        if items
            .iter()
            .any(|it| parse::looks_like_gbk_mojibake(&it.punisher_name))
        {
            let members = self.get_bawu_info_cached(fid).await.unwrap_or_default();
            for item in &mut items {
                if let Some(restored) = parse::restore_operator_name(&item.punisher_name, &members)
                {
                    item.punisher_name = restored;
                }
            }
        }
        Ok(Page {
            items,
            has_more: num(&data["has_more"]) != 0,
        })
    }

    pub async fn blocks_page(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Page<BanListEntry>> {
        self.blocks_page_with_word(b, s, fid, "", p).await
    }

    pub async fn blocks_page_with_word(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        word: &str,
        p: u32,
    ) -> Result<Page<BanListEntry>> {
        self.wait_read().await;
        let req = self
            .http
            .get(format!("{WEB}/mo/q/bawublock"))
            .query(&form!["fn"=>"-","fid"=>fid,"word"=>word.trim(),"is_ajax"=>1,"pn"=>page(p)?]);
        let v = json(self.web(req, b, s)?).await?;
        let list = html::blocks(
            v["data"]["content"]
                .as_str()
                .ok_or(TiebaError::Protocol("封禁列表"))?,
        )?;
        if list.is_empty()
            && num(&v["data"]["page"]["total_count"]) > 0
            && (p == 1 || i64::from(p) <= num(&v["data"]["page"]["total_page"]))
        {
            return Err(TiebaError::Protocol("封禁列表条目"));
        }
        let pagination = &v["data"]["page"];
        if !pagination.is_object()
            || (pagination.get("pn").is_some() && num(&pagination["pn"]) != i64::from(p))
            || (pagination["have_next"].is_null() && pagination["total_page"].is_null())
        {
            return Err(TiebaError::Protocol("封禁列表分页"));
        }
        Ok(Page {
            items: list,
            has_more: num(&pagination["have_next"]) != 0
                || num(&pagination["total_page"]) > i64::from(p),
        })
    }

    pub(super) async fn logs(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
        kind: &str,
    ) -> Result<Vec<BawuLogItem>> {
        let name = self.forum_name(fid).await?;
        let path = if kind == "post" {
            "/bawu2/platform/listPostLog"
        } else {
            "/bawu2/platform/listUserLog"
        };
        let query = form!["word"=>name,"pn"=>page(p)?,"ie"=>"utf-8"];
        let text = self
            .send_web_html_with_stoken_sync(path, &query, b, s)
            .await?;
        let mut items = html::logs(&text, kind, fid, p)?;
        parse::normalize_bawu_logs(&mut items);
        Ok(items)
    }

    pub(super) async fn edit(&self, b: &str, s: Option<&str>, key: ContentKey, recover: bool) -> Result<()> {
        let (fid, tid, pid) = key;
        self.guard.check_scope(fid)?;
        if fid <= 0 || tid <= 0 || pid.is_some_and(|id| id <= 0) {
            return Err(TiebaError::Invalid("帖子编号无效"));
        }
        let actor = actor_digest(b);
        let mut verified_author: Option<(i64, String)> = None;
        if self.guard.enabled {
            if recover {
                self.deleted
                    .lock()
                    .await
                    .begin_recover(&actor, key, &self.guard)?;
            } else {
                let detail = self
                    .details(tid, pid.unwrap_or_default(), 1, false, PostSort::Asc, b)
                    .await?;
                if detail.thread.fid != fid {
                    return Err(TiebaError::Invalid("帖子不属于指定吧"));
                }
                let a = match pid {
                    Some(pid) => detail
                        .posts
                        .iter()
                        .find(|x| x.pid == pid)
                        .map(|x| x.author.clone())
                        .or_else(|| {
                            detail
                                .posts
                                .iter()
                                .flat_map(|x| x.comments.iter())
                                .find(|c| c.cid == pid)
                                .map(|c| c.author.clone())
                        })
                        .ok_or(TiebaError::NotFound("指定楼层"))?,
                    None => detail.thread.author,
                };
                self.guard.check_identity(fid, a.user_id, &a.portrait)?;
                verified_author = Some((a.user_id, a.portrait));
            }
        }
        self.edits.until_ready().await;
        if recover {
            let res: Result<()> = async {
                let name = self.forum_name(fid).await?;
                let fields = form![
                    "fn" => name,
                    "fid" => fid,
                    "tid_list[]" => tid,
                    "pid_list[]" => pid.unwrap_or_default(),
                    "type_list[]" => u8::from(pid.is_some()),
                    "is_frs_mask_list[]" => 0,
                ];
                self.web_form("bawurecoverthread", b, s, fields).await?;
                Ok(())
            }
            .await;
            if self.guard.enabled {
                let mut ledger = self.deleted.lock().await;
                if res.is_ok() {
                    ledger.finish_recover(&actor, key);
                } else {
                    ledger.abort_recover(&actor, key);
                }
            }
            res?;
        } else {
            let res = self
                .with_tbs_retry(b, s, |tbs| async move {
                    let v = if let Some(pid) = pid {
                        self.pc(
                            "/c/c/bawu/delpost",
                            form!["fid"=>fid,"pid"=>pid,"z"=>tid,"tbs"=>tbs],
                            b,
                        )
                        .await?
                    } else {
                        self.pc(
                            "/c/c/bawu/delthread",
                            form!["fid"=>fid,"is_frs_mask"=>0,"z"=>tid,"tbs"=>tbs],
                            b,
                        )
                        .await?
                    };
                    let code = num(&v["error_code"]);
                    let msg = extract_write_error_msg(&v);
                    if response_requires_vcode(code, &msg, &v) {
                        return Err(TiebaError::remote_msg(
                            if code != 0 { code } else { 400001 },
                            "需要在贴吧完成安全验证",
                        ));
                    }
                    Ok(())
                })
                .await;
            res?;
            // 仅在远端确认删除成功后才开放本账号的恢复登记。
            if let Some((uid, portrait)) = verified_author {
                self.deleted
                    .lock()
                    .await
                    .record_deleted(&actor, key, uid, portrait);
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn block_impl(
        &self,
        b: &str,
        fid: i64,
        _name: &str,
        portrait: &str,
        day: u32,
        reason: &str,
        mode: LoopBanFlagMode,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        let form = block_form(fid, portrait, day, reason, mode)?;
        if self.guard.enabled {
            let cached = self.verified.lock().await.get(portrait).copied();
            match cached {
                Some(uid) => self.guard.check_identity(fid, uid, portrait)?,
                None if self.guard.allowed_targets.contains(portrait) => {
                    self.guard.check_target_write(fid, portrait)?;
                }
                None => {
                    // 缓存未命中且仅配置了 user_id 白名单时，先向服务端核验身份，绝不静默放行或误拒。
                    let user = self.profile(0, portrait, b).await?;
                    self.guard.check_identity(fid, user.user_id, &user.portrait)?;
                }
            }
        }
        self.bans.until_ready().await;
        let res = self
            .with_tbs_retry(b, None, |tbs| {
                let mut f = form.clone();
                f.retain(|(k, _)| k != "tbs");
                f.push(("tbs".into(), tbs));
                async move {
                    let req = self
                        .web(
                            self.http.post(format!("{APP}/c/c/bawu/commitprison")),
                            b,
                            None,
                        )?
                        .form(&sign_web(f));
                    let body = bytes(send(req).await?).await?;
                    let v: Value = serde_json::from_slice(&body)
                        .map_err(|_| TiebaError::Protocol("封禁响应"))?;
                    let code = num(&v["error_code"]);
                    let msg = extract_write_error_msg(&v);
                    if response_requires_vcode(code, &msg, &v) {
                        return Err(TiebaError::remote_msg(
                            if code != 0 { code } else { 400001 },
                            "需要在贴吧完成安全验证",
                        ));
                    }
                    checked_block_response(v, day)?;
                    Ok(())
                }
            })
            .await;
        res?;
        Ok(())
    }

    pub(super) async fn unblock_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.guard.check_identity(fid, user_id, portrait)?;
        if fid <= 0 {
            return Err(TiebaError::Invalid("贴吧编号无效"));
        }
        if user_id <= 0 {
            return Err(TiebaError::Invalid("用户编号无效"));
        }
        let portrait = portrait.trim();
        if !portrait.is_empty() {
            let cached = self.verified.lock().await.get(portrait).copied();
            let verified = match cached {
                Some(id) => id,
                None => self.profile(0, portrait, b).await?.user_id,
            };
            if verified != user_id {
                return Err(TiebaError::Invalid("用户编号与头像不一致"));
            }
        }
        self.bans.until_ready().await;
        self.web_form(
            "bawublockclear",
            b,
            s,
            form!["fn"=>"-","fid"=>fid,"block_un"=>"-","block_uid"=>user_id],
        )
        .await?;
        Ok(())
    }

    pub(super) async fn get_blocks_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BanListEntry>> {
        Ok(self.blocks_page(b, s, fid, p).await?.items)
    }

    pub(super) async fn del_thread_impl(&self, b: &str, s: Option<&str>, fid: i64, tid: i64) -> Result<()> {
        self.edit(b, s, (fid, tid, None), false).await
    }

    pub(super) async fn del_post_impl(&self, b: &str, s: Option<&str>, fid: i64, tid: i64, pid: i64) -> Result<()> {
        self.edit(b, s, (fid, tid, Some(pid)), false).await
    }

    pub(super) async fn recover_thread_impl(&self, b: &str, s: Option<&str>, fid: i64, tid: i64) -> Result<()> {
        self.edit(b, s, (fid, tid, None), true).await
    }

    pub(super) async fn recover_post_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.edit(b, s, (fid, tid, Some(pid)), true).await
    }

    pub(super) async fn get_unblock_appeals_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<UnblockAppeal>> {
        Ok(self.appeals_page(b, s, fid, p).await?.items)
    }

    pub(super) async fn handle_unblock_appeals_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        ids: &[i64],
        refuse: bool,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        if ids.is_empty() || ids.iter().any(|id| *id <= 0) {
            return Err(TiebaError::Invalid("请选择有效的申诉"));
        }
        if self.guard.enabled {
            let mut pending: HashSet<_> = ids.iter().copied().collect();
            for p in 1..=200 {
                let appeals = self.appeals_page(b, s, fid, p).await?;
                for a in appeals.items {
                    if pending.remove(&a.appeal_id) {
                        self.guard.check_identity(fid, a.user_id, &a.portrait)?;
                    }
                }
                if pending.is_empty() || !appeals.has_more {
                    break;
                }
            }
            if !pending.is_empty() {
                return Err(TiebaError::NotFound("可核验的申诉"));
            }
        }
        self.appeals.until_ready().await;
        let mut form =
            form!["fn"=>"-","fid"=>fid,"refuse_reason"=>"_","status"=>if refuse{2}else{1}];
        form.extend(
            ids.iter()
                .enumerate()
                .map(|(i, id)| (format!("appeal_list[{i}]"), id.to_string())),
        );
        self.web_form("multiAppealhandle", b, s, form).await?;
        Ok(())
    }

    pub(super) async fn get_bawu_postlogs_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.logs(b, s, fid, p, "post").await
    }

    pub(super) async fn get_bawu_userlogs_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.logs(b, s, fid, p, "user").await
    }

    pub(super) async fn set_thread_good_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        fname: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        self.guard.check_target_write(fid, &tid.to_string())?;
        if fid <= 0 || tid <= 0 {
            return Err(TiebaError::Invalid("帖子编号无效"));
        }
        let clean_name = if fname.trim().is_empty() {
            self.forum_name(fid).await?
        } else {
            fname.trim().to_string()
        };
        self.edits.until_ready().await;
        self.with_tbs_retry(b, s, |tbs| {
            let (path, form) = build_thread_good_request(fid, &clean_name, tid, &tbs, !cancel);
            async move { self.pc(path, form, b).await }
        })
        .await?;
        Ok(())
    }

    pub(super) async fn set_thread_top_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        fname: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        self.guard.check_target_write(fid, &tid.to_string())?;
        if fid <= 0 || tid <= 0 {
            return Err(TiebaError::Invalid("帖子编号无效"));
        }
        let clean_name = if fname.trim().is_empty() {
            self.forum_name(fid).await?
        } else {
            fname.trim().to_string()
        };
        self.edits.until_ready().await;
        self.with_tbs_retry(b, s, |tbs| {
            let (path, form) = build_thread_top_request(fid, &clean_name, tid, &tbs, !cancel);
            async move { self.pc(path, form, b).await }
        })
        .await?;
        Ok(())
    }

    pub(super) async fn get_recycle_bin_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Page<RecycleBinItem>> {
        let name = self.forum_name(fid).await?;
        let query = form!["word"=>name,"pn"=>page(p)?,"ie"=>"utf-8"];
        let text = self
            .send_web_html_with_stoken_sync("/bawu2/platform/listRecycleBin", &query, b, s)
            .await?;
        let items = html::recycle_bin(&text, fid)?;
        let has_more = items.len() >= 20;
        Ok(Page { items, has_more })
    }

    pub(super) async fn get_blacklist_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Page<ForumBlacklistEntry>> {
        let name = self.forum_name(fid).await?;
        let query = form!["word"=>name,"pn"=>page(p)?,"ie"=>"utf-8"];
        let text = self
            .send_web_html_with_stoken_sync("/bawu2/platform/listBlackUser", &query, b, s)
            .await?;
        let items = html::blacklist(&text)?;
        let has_more = items.len() >= 20;
        Ok(Page { items, has_more })
    }

    pub(super) async fn add_blacklist_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        self.guard.check_identity(fid, user_id, portrait)?;
        let name = self.forum_name(fid).await?;
        self.bans.until_ready().await;
        self.with_tbs_retry(b, s, |tbs| {
            let name = name.clone();
            async move {
                let req = self
                    .web(
                        self.http.post(format!("{WEB}/bawu2/platform/addBlack")),
                        b,
                        s,
                    )?
                    .form(&form!["fid"=>fid,"word"=>name,"user_id"=>user_id,"tbs"=>tbs]);
                json(req).await
            }
        })
        .await?;
        Ok(())
    }

    pub(super) async fn remove_blacklist_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        self.guard.check_identity(fid, user_id, portrait)?;
        let name = self.forum_name(fid).await?;
        self.bans.until_ready().await;
        self.with_tbs_retry(b, s, |tbs| {
            let name = name.clone();
            async move {
                let req = self
                    .web(
                        self.http.post(format!("{WEB}/bawu2/platform/delBlack")),
                        b,
                        s,
                    )?
                    .form(&form!["fid"=>fid,"word"=>name,"user_id"=>user_id,"tbs"=>tbs]);
                json(req).await
            }
        })
        .await?;
        Ok(())
    }
}
