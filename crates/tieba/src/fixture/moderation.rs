use super::*;

impl FixtureTiebaClient {
    pub(super) async fn edit(&self, fid: i64, tid: i64, pid: Option<i64>, recover: bool) -> Result<()> {
        self.guard.check_scope(fid)?;
        let mut state = self.state.write().await;
        let operator = state.me.nick_name.clone();
        let f = state.manage(fid)?;
        let d = f
            .threads
            .iter()
            .find(|d| d.thread.tid == tid)
            .ok_or(TiebaError::NotFound("帖子"))?;
        let author = match pid {
            // 与真实接口一致：楼层与楼中楼回复共用同一个删除入口
            Some(pid) => d
                .posts
                .iter()
                .find_map(|p| {
                    if p.pid == pid {
                        return Some(&p.author);
                    }
                    p.comments.iter().find(|c| c.cid == pid).map(|c| &c.author)
                })
                .ok_or(TiebaError::NotFound("楼层"))?,
            None => &d.thread.author,
        };
        self.guard
            .check_identity(fid, author.user_id, &author.portrait)?;
        let key = (tid, pid);
        let changed = if recover {
            f.deleted.remove(&key)
        } else {
            f.deleted.insert(key)
        };
        if !changed {
            return Err(TiebaError::Invalid("内容状态未发生变化"));
        }
        f.log(
            operator,
            "post",
            pid.unwrap_or(tid).to_string(),
            match (recover, pid.is_some()) {
                (true, true) => "恢复楼层",
                (false, true) => "删除楼层",
                (true, false) => "恢复主题",
                (false, false) => "删除主题",
            },
            d.thread.title.clone(),
        );
        Ok(())
    }

    pub(super) async fn logs(&self, fid: i64, p: u32, kind: &str) -> Result<Vec<BawuLogItem>> {
        let state = self.state.read().await;
        Ok(paginate(
            state
                .board(fid)?
                .logs
                .iter()
                .filter(|l| l.log_type == kind)
                .cloned(),
            p,
            20,
        )?
        .items)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn block_impl(
        &self,
        _: &str,
        fid: i64,
        _: &str,
        portrait: &str,
        day: u32,
        reason: &str,
        mode: LoopBanFlagMode,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        let mut state = self.state.write().await;
        validate_block_request(day, mode, state.me.is_svip)?;
        let operator = state.me.nick_name.clone();
        let u = state
            .users
            .iter()
            .find(|u| u.portrait == portrait)
            .ok_or(TiebaError::NotFound("用户"))?
            .clone();
        self.guard.check_identity(fid, u.user_id, portrait)?;
        let f = state.manage(fid)?;
        if role_for(&f.members, u.user_id, portrait) != BawuRole::None {
            return Err(TiebaError::Invalid("不能封禁本吧吧务"));
        }
        f.blocks.retain(|e| e.user_id != u.user_id);
        f.blocks.insert(
            0,
            BanListEntry {
                user_id: u.user_id,
                user_name: u.user_name,
                nick_name: u.nick_name,
                portrait: u.portrait,
                day,
                block_time: Utc::now().timestamp(),
            },
        );
        f.log(
            operator,
            "user",
            portrait.into(),
            "封禁",
            format!("{day} 天，{reason}"),
        );
        Ok(())
    }

    pub(super) async fn unblock_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.guard.check_identity(fid, id, portrait)?;
        if fid <= 0 {
            return Err(TiebaError::Invalid("贴吧编号无效"));
        }
        if id <= 0 {
            return Err(TiebaError::Invalid("用户编号无效"));
        }
        let mut state = self.state.write().await;
        let portrait = portrait.trim();
        if !portrait.is_empty()
            && state
                .users
                .iter()
                .find(|u| u.portrait == portrait)
                .is_some_and(|u| u.user_id != id)
        {
            return Err(TiebaError::Invalid("用户编号与头像不一致"));
        }
        let operator = state.me.nick_name.clone();
        let f = state.manage(fid)?;
        let i = f
            .blocks
            .iter()
            .position(|e| e.user_id == id && (portrait.is_empty() || e.portrait == portrait))
            .ok_or(TiebaError::NotFound("匹配的封禁记录"))?;
        let entry = f.blocks.remove(i);
        f.appeals.retain(|a| a.user_id != id);
        f.log(operator, "user", entry.portrait, "解封", String::new());
        Ok(())
    }

    pub(super) async fn get_blocks_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BanListEntry>> {
        Ok(paginate(
            self.state.read().await.board(fid)?.blocks.iter().cloned(),
            p,
            20,
        )?
        .items)
    }

    pub(super) async fn del_thread_impl(&self, _: &str, _: Option<&str>, fid: i64, tid: i64) -> Result<()> {
        self.edit(fid, tid, None, false).await
    }

    pub(super) async fn del_post_impl(&self, _: &str, _: Option<&str>, fid: i64, tid: i64, pid: i64) -> Result<()> {
        self.edit(fid, tid, Some(pid), false).await
    }

    pub(super) async fn recover_thread_impl(&self, _: &str, _: Option<&str>, fid: i64, tid: i64) -> Result<()> {
        self.edit(fid, tid, None, true).await
    }

    pub(super) async fn recover_post_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()> {
        self.edit(fid, tid, Some(pid), true).await
    }

    pub(super) async fn get_unblock_appeals_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<UnblockAppeal>> {
        Ok(paginate(
            self.state.read().await.board(fid)?.appeals.iter().cloned(),
            p,
            50,
        )?
        .items)
    }

    pub(super) async fn handle_unblock_appeals_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        ids: &[i64],
        refuse: bool,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        if ids.is_empty() {
            return Err(TiebaError::Invalid("请选择申诉"));
        }
        let mut state = self.state.write().await;
        let operator = state.me.nick_name.clone();
        let f = state.manage(fid)?;
        for id in ids {
            let a = f
                .appeals
                .iter()
                .find(|a| a.appeal_id == *id)
                .ok_or(TiebaError::NotFound("申诉"))?;
            self.guard.check_identity(fid, a.user_id, &a.portrait)?;
        }
        let handled: Vec<_> = f
            .appeals
            .iter()
            .filter(|a| ids.contains(&a.appeal_id))
            .cloned()
            .collect();
        f.appeals.retain(|a| !ids.contains(&a.appeal_id));
        for a in handled {
            if !refuse {
                f.blocks.retain(|b| b.user_id != a.user_id)
            }
            f.log(
                operator.clone(),
                "user",
                a.portrait,
                if refuse {
                    "驳回申诉"
                } else {
                    "通过申诉"
                },
                a.appeal_reason,
            );
        }
        Ok(())
    }

    pub(super) async fn get_bawu_postlogs_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.logs(fid, p, "post").await
    }

    pub(super) async fn get_bawu_userlogs_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Vec<BawuLogItem>> {
        self.logs(fid, p, "user").await
    }

    pub(super) async fn set_thread_good_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        _: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        let mut s = self.state.write().await;
        let f = s.board_mut(fid)?;
        let t = f
            .threads
            .iter_mut()
            .find(|t| t.thread.tid == tid)
            .ok_or(TiebaError::NotFound("帖子"))?;
        t.thread.is_good = !cancel;
        let title = t.thread.title.clone();
        f.log(
            "演示吧务".into(),
            "post",
            tid.to_string(),
            if cancel { "取消加精" } else { "加精" },
            title,
        );
        Ok(())
    }

    pub(super) async fn set_thread_top_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        _: &str,
        tid: i64,
        cancel: bool,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        let mut s = self.state.write().await;
        let f = s.board_mut(fid)?;
        let t = f
            .threads
            .iter_mut()
            .find(|t| t.thread.tid == tid)
            .ok_or(TiebaError::NotFound("帖子"))?;
        t.thread.is_top = !cancel;
        let title = t.thread.title.clone();
        f.log(
            "演示吧务".into(),
            "post",
            tid.to_string(),
            if cancel { "取消置顶" } else { "置顶" },
            title,
        );
        Ok(())
    }

    pub(super) async fn get_recycle_bin_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Page<RecycleBinItem>> {
        let s = self.state.read().await;
        let f = s.board(fid)?;
        let mut items = Vec::new();
        for &(tid, pid) in &f.deleted {
            if let Some(t) = f.threads.iter().find(|t| t.thread.tid == tid) {
                if let Some(pid_val) = pid {
                    if let Some(post) = t.posts.iter().find(|p| p.pid == pid_val) {
                        items.push(RecycleBinItem {
                            fid,
                            tid,
                            pid: Some(pid_val),
                            title: t.thread.title.clone(),
                            content: post.content.clone(),
                            author_name: post.author.nick_name.clone(),
                            author_portrait: post.author.portrait.clone(),
                            operator: "演示吧务".to_string(),
                            deleted_at: chrono::Utc::now().timestamp(),
                            is_thread: false,
                        });
                    }
                } else {
                    items.push(RecycleBinItem {
                        fid,
                        tid,
                        pid: None,
                        title: t.thread.title.clone(),
                        content: t.thread.snippet.clone(),
                        author_name: t.thread.author.nick_name.clone(),
                        author_portrait: t.thread.author.portrait.clone(),
                        operator: "演示吧务".to_string(),
                        deleted_at: chrono::Utc::now().timestamp(),
                        is_thread: true,
                    });
                }
            }
        }
        paginate(items, p, 20)
    }

    pub(super) async fn get_blacklist_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        p: u32,
    ) -> Result<Page<ForumBlacklistEntry>> {
        let s = self.state.read().await;
        let f = s.board(fid)?;
        paginate(f.blacklist.clone(), p, 20)
    }

    pub(super) async fn add_blacklist_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        self.guard.check_identity(fid, user_id, portrait)?;
        let mut s = self.state.write().await;
        let f = s.board_mut(fid)?;
        f.blacklist
            .retain(|e| e.user_id != user_id && (portrait.is_empty() || e.portrait != portrait));
        f.blacklist.insert(
            0,
            ForumBlacklistEntry {
                user_id,
                user_name: portrait.to_string(),
                nick_name: if portrait.is_empty() {
                    user_id.to_string()
                } else {
                    portrait.to_string()
                },
                portrait: portrait.to_string(),
                added_at: chrono::Utc::now().timestamp(),
                operator: "演示吧务".to_string(),
            },
        );
        Ok(())
    }

    pub(super) async fn remove_blacklist_impl(
        &self,
        _: &str,
        _: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        self.guard.check_identity(fid, user_id, portrait)?;
        let mut s = self.state.write().await;
        let f = s.board_mut(fid)?;
        f.blacklist
            .retain(|e| e.user_id != user_id && (portrait.is_empty() || e.portrait != portrait));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn list_keyword_results_impl(
        &self,
        fid: i64,
        page: u32,
        rn: u32,
        item_type: i32,
        keywords: &[String],
        history: bool,
        _time_days: Option<u32>,
        auth_bduss: &str,
        _auth_stoken: Option<&str>,
    ) -> Result<KeywordIdentifyPage> {
        if auth_bduss.is_empty() {
            return Err(TiebaError::remote(1));
        }
        let pn = page.max(1);
        let rn = rn.clamp(1, 50) as usize;
        let kw_filters: Vec<&str> = keywords
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && *s != "不选择")
            .collect();
        if history && kw_filters.is_empty() {
            return Ok(KeywordIdentifyPage {
                items: Vec::new(),
                has_more: false,
                total: 0,
                page: pn,
                tbs: Some("fixture-tbs".into()),
            });
        }
        let effective_type = if history && !(0..=1).contains(&item_type) {
            0
        } else {
            item_type
        };
        let st = self.state.read().await;
        let filtered: Vec<KeywordIdentifyItem> = st
            .keyword_items
            .get(&fid)
            .into_iter()
            .flatten()
            .filter(|it| (it.deal_status != 0) == history)
            .filter(|it| {
                effective_type == 0
                    || (effective_type == 1 && it.item_type == 1)
                    || (effective_type == 2 && matches!(it.item_type, 2 | 3))
                    || it.item_type == effective_type
            })
            .filter(|it| {
                kw_filters.is_empty()
                    || kw_filters
                        .iter()
                        .any(|kw| it.keywords.iter().any(|k| k == kw))
            })
            .cloned()
            .collect();
        let total = filtered.len() as i64;
        let start = ((pn - 1) as usize).saturating_mul(rn);
        let items: Vec<_> = filtered.into_iter().skip(start).take(rn).collect();
        let has_more = (start + items.len()) < total as usize;
        Ok(KeywordIdentifyPage {
            items,
            has_more,
            total,
            page: pn,
            tbs: Some("fixture-tbs".into()),
        })
    }

    pub(super) async fn get_keyword_auto_config_impl(
        &self,
        fid: i64,
        auth_bduss: &str,
        _auth_stoken: Option<&str>,
    ) -> Result<KeywordAutoConfig> {
        if auth_bduss.is_empty() {
            return Err(TiebaError::remote(1));
        }
        if fid <= 0 {
            return Err(TiebaError::Invalid("无效的吧 ID"));
        }
        Ok(KeywordAutoConfig {
            keywords_list: vec!["广告".into(), "代练".into()],
            low_keywords_list: vec!["低危词".into()],
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn commit_keyword_results_impl(
        &self,
        fid: i64,
        deal_type: i32,
        _call_from: i32,
        items: &[KeywordCommitItem],
        _del_reason: Option<&str>,
        auth_bduss: &str,
        _auth_stoken: Option<&str>,
    ) -> Result<()> {
        if auth_bduss.is_empty() {
            return Err(TiebaError::remote(1));
        }
        if items.is_empty() || !matches!(deal_type, 1..=3) {
            return Err(TiebaError::Invalid("无效的处理请求"));
        }
        let mut st = self.state.write().await;
        let list = st.keyword_items.entry(fid).or_default();
        for target in items {
            if let Some(entry) = list.iter_mut().find(|it| {
                it.thread_id == target.thread_id
                    && it.post_id == target.post_id
                    && it.sub_post_id == target.sub_post_id
            }) {
                entry.deal_status = 1;
                entry.deal_type = deal_type;
            }
        }
        Ok(())
    }
}
