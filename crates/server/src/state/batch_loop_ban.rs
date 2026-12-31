//! Loop bans, batch ban jobs, BatchJobGuard lifecycle, confirm preparation, and batch loop ban execution.

use super::*;

const IN_APP_UNBLOCK_NOTICE: &str = "已被解除封禁，已暂停自动续期（可在详情中选择是否继续续期）";
const EXTERNAL_UNBLOCK_NOTICE: &str = "检测到目标已被解除封禁，已自动暂停续期";
const EXACT_EXPIRY_NOTICE: &str = "目标当前仍在封禁中，已按真实到期时间延后 1 分钟自动补封";

fn is_already_banned_error(msg: &str) -> bool {
    [
        "已被封禁",
        "正在封禁",
        "重复封禁",
        "已经在小黑屋",
        "已经被封禁",
    ]
    .iter()
    .any(|phrase| msg.contains(phrase))
        || msg.to_ascii_lowercase().contains("already banned")
        || msg
            .split(|c: char| !c.is_ascii_digit())
            .any(|code| matches!(code, "300001" | "3150003"))
}

fn loop_ban_matches_user(task: &LoopBanTask, user_id: i64, portrait: &str) -> bool {
    (user_id > 0 && task.user_id == user_id)
        || (!portrait.is_empty() && normalize_portrait(&task.portrait) == portrait)
}

fn ban_entry_expiry(entry: &BanListEntry) -> Option<DateTime<Utc>> {
    if entry.block_time <= 0 || entry.day == 0 {
        return None;
    }
    let start = DateTime::from_timestamp(entry.block_time, 0)?;
    start.checked_add_signed(Duration::days(i64::from(entry.day)))
}

impl AppState {
    /// 顺序处理同一贴吧内的续封与应用内解封，以免解封后又执行已领取的续封。
    pub(crate) async fn lock_loop_ban_writes(
        &self,
        fid: i64,
    ) -> tokio::sync::MutexGuard<'static, ()> {
        static LOCKS: [Mutex<()>; 64] = [const { Mutex::const_new(()) }; 64];
        LOCKS[fid.rem_euclid(LOCKS.len() as i64) as usize]
            .lock()
            .await
    }

    pub(crate) async fn pause_loop_bans_for_unblocked_users(
        &self,
        fid: i64,
        users: &[(i64, &str)],
    ) -> Result<Vec<LoopBanTask>> {
        if users.is_empty() {
            return Ok(Vec::new());
        }
        let users: Vec<_> = users
            .iter()
            .map(|&(id, portrait)| (id, normalize_portrait(portrait)))
            .collect();
        let mut paused = Vec::new();
        let now = Utc::now();
        for mut task in self.store.list_loop_bans(Some(fid)).await? {
            if task.status == LoopBanStatus::Active
                && users
                    .iter()
                    .any(|(id, portrait)| loop_ban_matches_user(&task, *id, portrait))
                && self
                    .pause_unblocked_loop_ban(&mut task, IN_APP_UNBLOCK_NOTICE, now)
                    .await?
            {
                paused.push(task);
            }
        }
        Ok(paused)
    }

    async fn pause_unblocked_loop_ban(
        &self,
        task: &mut LoopBanTask,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<bool> {
        if !self
            .store
            .pause_active_loop_ban(&task.id, reason, now)
            .await?
        {
            return Ok(false);
        }
        task.status = LoopBanStatus::Paused;
        task.last_error = Some(reason.into());
        task.updated_at = now;
        Ok(true)
    }

    pub(crate) async fn notify_loop_ban_unblock_pause(&self, task: &LoopBanTask, actor: &str) {
        self.user_card_cache
            .invalidate_user(&task.portrait, (task.user_id > 0).then_some(task.user_id));
        self.user_dossier_cache.invalidate_user(&task.portrait);
        self.record_audit(
            actor,
            "loop_ban_auto_paused_unblocked",
            &format!("{}:{}", task.fname, task.nick_name),
            true,
            task.last_error.as_deref().unwrap_or_default(),
        )
        .await;
        self.dispatch_notification(NotificationPayload {
            event_type: NotificationEventType::LoopBanFailed,
            fid: task.fid,
            fname: task.fname.clone(),
            title: format!("自动续封已暂停：{}吧", task.fname),
            body: format!(
                "你自动续期的封禁（{}）被解除封禁，查看详情选择是否继续续期",
                task.nick_name
            ),
            deep_link: Some(
                json!({ "kind": "loop_ban", "fid": task.fid, "loop_ban_task_id": task.id }),
            ),
            review_item_id: None,
            created_at: task.updated_at,
        })
        .await;
    }

    async fn find_current_loop_ban(
        &self,
        task: &LoopBanTask,
        bduss: &str,
        stoken: Option<&str>,
    ) -> tieba_prime_tieba::Result<Option<BanListEntry>> {
        let portrait = normalize_portrait(&task.portrait);
        if task.user_id <= 0 && portrait.is_empty() {
            return Err(TiebaError::Invalid("缺少续封目标标识"));
        }
        self.read_cache.invalidate_blocks(task.fid);
        // bawublock 单页至多 20 条，遍历完整名单后才能确认目标不在其中。
        for page in 1..=200 {
            let entries = self.tieba.get_blocks(bduss, stoken, task.fid, page).await?;
            let is_last_page = entries.len() < 20;
            if let Some(entry) = entries.into_iter().find(|entry| {
                loop_ban_matches_user(task, entry.user_id, &normalize_portrait(&entry.portrait))
            }) {
                return Ok(Some(entry));
            }
            if is_last_page {
                return Ok(None);
            }
        }
        Err(TiebaError::Protocol("完整封禁列表"))
    }

    async fn defer_loop_ban(
        &self,
        mut task: LoopBanTask,
        now: DateTime<Utc>,
        next_run_at: DateTime<Utc>,
        note: &str,
    ) -> Result<LoopBanRun> {
        task.next_run_at = next_run_at;
        task.last_error = Some(note.into());
        task.updated_at = now;
        if !self.store.update_loop_ban_if_active(&task).await? {
            return Ok(LoopBanRun::Skipped);
        }
        self.record_audit(
            "loop_ban",
            "loop_ban_rescheduled",
            &format!("{}:{}", task.fname, task.nick_name),
            true,
            note,
        )
        .await;
        Ok(LoopBanRun::Executed(Box::new(task)))
    }

    pub async fn recover_interrupted_batch_jobs(&self) -> Result<()> {
        let jobs = self.store.list_batch_jobs().await?;
        let now = Utc::now();
        for mut job in jobs {
            // 后台任务可能等到运行锁释放后才启动，本次启动后新建的任务仍在正常执行
            if job.created_at >= self.started_at && job.updated_at >= self.started_at {
                continue;
            }
            if matches!(job.status, BatchJobStatus::Pending | BatchJobStatus::Running) {
                for item in &mut job.items {
                    if item.status == "pending" || item.status == "running" {
                        item.status = "failed".to_string();
                        item.error = Some("服务重启时任务中断，请核对目标状态后重试".to_string());
                        job.failed = job.failed.saturating_add(1);
                    }
                }
                job.status = BatchJobStatus::PartialFailed;
                job.updated_at = now;
                let _ = self.store.upsert_batch_job(&job).await;
                self.record_audit(
                    "system",
                    "batch_job_recover",
                    &job.id,
                    false,
                    "检测到服务重启前未完成的批量任务，已安全标记为部分失败等待人工复核",
                )
                .await;
            }
        }
        Ok(())
    }


    /// 查找指定 `(account_id, fid, portrait)` 下已有的活跃循封任务（GAP-03 / GAP-05 统一去重）
    pub async fn find_active_loop_ban(
        &self,
        account_id: &str,
        fid: i64,
        portrait: &str,
    ) -> Result<Option<LoopBanTask>> {
        let existing = self
            .store
            .list_loop_bans(Some(fid))
            .await?
            .into_iter()
            .find(|t| {
                t.status == LoopBanStatus::Active
                    && t.account_id == account_id
                    && t.fid == fid
                    && t.portrait == portrait
            });
        Ok(existing)
    }

    /// 用户点「立即执行」：不要求到期，但仍需领取成功
    pub async fn run_loop_ban_task(&self, task_id: &str) -> Result<LoopBanTask> {
        match self.run_loop_ban_exclusive(task_id, false).await? {
            LoopBanRun::Executed(task) => Ok(*task),
            LoopBanRun::Skipped => Err(anyhow!("该循环封禁任务正在执行中，请勿重复触发")),
        }
    }

    /// 后台到期执行：未到期或已被其他进程领取时返回 `Skipped`
    pub async fn run_due_loop_ban_task(&self, task_id: &str) -> Result<LoopBanRun> {
        self.run_loop_ban_exclusive(task_id, true).await
    }

    async fn run_loop_ban_exclusive(&self, task_id: &str, require_due: bool) -> Result<LoopBanRun> {
        // CR-21: 防止同一循封任务并发重入执行
        {
            let mut in_flight = self.loop_ban_in_flight.lock().await;
            if !in_flight.insert(task_id.to_string()) {
                if require_due {
                    return Ok(LoopBanRun::Skipped);
                }
                return Err(anyhow!("该循环封禁任务正在执行中，请勿重复触发"));
            }
        }
        let result = self.run_loop_ban_task_inner(task_id, require_due).await;
        {
            let mut in_flight = self.loop_ban_in_flight.lock().await;
            in_flight.remove(task_id);
        }
        result
    }

    async fn run_loop_ban_task_inner(
        &self,
        task_id: &str,
        require_due: bool,
    ) -> Result<LoopBanRun> {
        let mut task = self
            .store
            .get_loop_ban(task_id)
            .await?
            .ok_or_else(|| anyhow!("未找到循环封禁任务"))?;
        let resume_unblocked = !require_due
            && task.status == LoopBanStatus::Paused
            && task
                .last_error
                .as_deref()
                .is_some_and(|reason| reason.contains("解除封禁"));
        if task.status != LoopBanStatus::Active && !resume_unblocked {
            if require_due {
                return Ok(LoopBanRun::Skipped);
            }
            return Err(anyhow!("仅支持执行处于「运行中」状态的循封任务"));
        }
        let write_guard = self.lock_loop_ban_writes(task.fid).await;
        let claimed_at = Utc::now();
        if require_due && task.next_run_at > claimed_at {
            return Ok(LoopBanRun::Skipped);
        }
        // 先在数据库里原子领取再执行：桌面端与定时唤醒同时到期也只会封禁一次
        let lease_until = claimed_at + Duration::minutes(LOOP_BAN_LEASE_MINUTES);
        if !self.store.claim_loop_ban(&task, lease_until).await? {
            return Ok(LoopBanRun::Skipped);
        }
        task.status = LoopBanStatus::Active;
        if resume_unblocked {
            task.consecutive_failures = 0;
        }
        task.next_run_at = lease_until;
        // 建任务之后才加入白名单或成为吧务的用户，不再续封
        if let Some(reason) = self
            .protected_target_reason(task.fid, &task.portrait, task.user_id)
            .await?
        {
            task.status = LoopBanStatus::ErrorPaused;
            task.last_error = Some(reason.clone());
            task.updated_at = Utc::now();
            let _ = self.store.update_loop_ban_if_active(&task).await?;
            self.record_audit(
                "loop_ban",
                "loop_ban_skipped_protected",
                &format!("{}:{}", task.fname, task.nick_name),
                false,
                &reason,
            )
            .await;
            return Err(anyhow!(reason));
        }
        let (_, bduss, stoken) = match self.auth_tuple(Some(&task.account_id), true).await {
            Ok(tuple) => tuple,
            Err(e) => {
                let now = Utc::now();
                task.status = LoopBanStatus::ErrorPaused;
                task.last_error = Some(format!("账号凭据不可用，已暂停：{e}"));
                task.consecutive_failures = task.consecutive_failures.saturating_add(1);
                task.updated_at = now;
                let _ = self.store.update_loop_ban_if_active(&task).await;
                self.record_audit(
                    "scheduler",
                    "loop_ban_paused_no_auth",
                    &format!("{}:{}", task.fname, task.nick_name),
                    false,
                    &e.to_string(),
                )
                .await;
                return Err(e);
            }
        };
        let now = Utc::now();
        let mut checked_ban_list = false;
        let mut observed_expiry = None;
        // 已按实际到期时间延后的任务，到点后应按自然到期处理。
        if require_due
            && task.executed_rounds > 0
            && task.last_error.as_deref() != Some(EXACT_EXPIRY_NOTICE)
            && let Some(expected_end) = task.last_run_at.and_then(|last_run| {
                last_run.checked_add_signed(Duration::days(i64::from(task.day.max(1))))
            })
            && now < expected_end - Duration::minutes(5)
        {
            checked_ban_list = true;
            match self
                .find_current_loop_ban(&task, &bduss, stoken.as_deref())
                .await
            {
                Ok(Some(entry)) => observed_expiry = ban_entry_expiry(&entry),
                Ok(None) => {
                    if !self
                        .pause_unblocked_loop_ban(&mut task, EXTERNAL_UNBLOCK_NOTICE, Utc::now())
                        .await?
                    {
                        return Ok(LoopBanRun::Skipped);
                    }
                    drop(write_guard);
                    self.notify_loop_ban_unblock_pause(&task, "scheduler").await;
                    return Ok(LoopBanRun::Executed(Box::new(task)));
                }
                Err(err) => {
                    tracing::warn!(task_id = %task.id, %err, "续封前读取封禁名单失败");
                    let now = Utc::now();
                    return self
                        .defer_loop_ban(
                            task,
                            now,
                            now + Duration::minutes(15),
                            "读取封禁名单失败，15 分钟后重试",
                        )
                        .await;
                }
            }
        }
        if !self
            .store
            .loop_ban_claim_is_active(task_id, lease_until)
            .await?
        {
            return Ok(LoopBanRun::Skipped);
        }
        let block_result = self
            .tieba
            .block(
                &bduss,
                task.fid,
                &task.fname,
                &task.portrait,
                task.day,
                &task.reason,
                LoopBanFlagMode::Auto,
            )
            .await;
        let now = Utc::now();
        match block_result {
            Ok(()) => {
                task.executed_rounds = task.executed_rounds.saturating_add(1);
                task.last_run_at = Some(now);
                task.last_error = None;
                task.consecutive_failures = 0;
                task.updated_at = now;
                if let Some(total) = task.total_rounds
                    && task.executed_rounds >= total
                {
                    task.status = LoopBanStatus::Completed;
                } else {
                    task.status = LoopBanStatus::Active;
                    task.next_run_at = now
                        .checked_add_signed(Duration::hours(i64::from(
                            task.interval_hours.clamp(1, 8760),
                        )))
                        .unwrap_or(now);
                }
                // CR-21: 仅当任务仍为 Active 时写回，避免覆盖并发暂停/删除
                let _ = self.store.update_loop_ban_if_active(&task).await?;
                drop(write_guard);
                self.record_audit(
                    "loop_ban",
                    "loop_ban_execute",
                    &format!("{}:{}", task.fname, task.nick_name),
                    true,
                    &format!("第 {} 轮续封 {} 天成功", task.executed_rounds, task.day),
                )
                .await;
                self.dispatch_notification(NotificationPayload {
                    event_type: NotificationEventType::LoopBanExecuted,
                    fid: task.fid,
                    fname: task.fname.clone(),
                    title: format!("循环封禁已执行：{}吧", task.fname),
                    body: format!(
                        "{} 已完成第 {} 轮（{}天）续封",
                        task.nick_name, task.executed_rounds, task.day
                    ),
                    deep_link: Some(json!({ "fid": task.fid, "portrait": task.portrait })),
                    review_item_id: None,
                    created_at: now,
                })
                .await;
            }
            Err(err) => {
                let err_msg = err.to_string();
                if is_already_banned_error(&err_msg) {
                    if !checked_ban_list {
                        observed_expiry = self
                            .find_current_loop_ban(&task, &bduss, stoken.as_deref())
                            .await
                            .ok()
                            .flatten()
                            .as_ref()
                            .and_then(ban_entry_expiry);
                    }
                    let now = Utc::now();
                    if let Some(next) = observed_expiry
                        .filter(|&expiry| expiry.timestamp() > now.timestamp())
                        .and_then(|expiry| expiry.checked_add_signed(Duration::minutes(1)))
                    {
                        return self
                            .defer_loop_ban(task, now, next, EXACT_EXPIRY_NOTICE)
                            .await;
                    }
                    return self
                        .defer_loop_ban(
                            task,
                            now,
                            now + Duration::minutes(30),
                            "目标当前仍在封禁中，未能确认到期时间，30 分钟后重试",
                        )
                        .await;
                }
                task.consecutive_failures = task.consecutive_failures.saturating_add(1);
                task.last_error = Some(err_msg.clone());
                task.updated_at = now;
                if task.consecutive_failures >= MAX_LOOP_BAN_FAILURES {
                    task.status = LoopBanStatus::ErrorPaused;
                } else {
                    let backoff_mins = (5i64 * i64::from(task.consecutive_failures)).min(60);
                    task.next_run_at = now + Duration::minutes(backoff_mins);
                }
                // CR-21: 仅当任务仍为 Active 时写回，避免覆盖并发暂停/删除
                let _ = self.store.update_loop_ban_if_active(&task).await?;
                drop(write_guard);
                self.record_audit(
                    "loop_ban",
                    "loop_ban_execute",
                    &format!("{}:{}", task.fname, task.nick_name),
                    false,
                    &err_msg,
                )
                .await;
                self.dispatch_notification(NotificationPayload {
                    event_type: NotificationEventType::LoopBanFailed,
                    fid: task.fid,
                    fname: task.fname.clone(),
                    title: format!("循环封禁失败：{}吧", task.fname),
                    body: format!("{} 续封失败：{err_msg}", task.nick_name),
                    deep_link: Some(json!({ "fid": task.fid, "portrait": task.portrait })),
                    review_item_id: None,
                    created_at: now,
                })
                .await;
                // CR-22: 远端封禁失败时向调用方显式返回错误
                return Err(anyhow!("循环封禁执行失败：{err_msg}"));
            }
        }
        Ok(LoopBanRun::Executed(Box::new(task)))
    }

    pub fn try_acquire_batch_job(&self, job_id: &str) -> Option<BatchJobGuard> {
        let mut guard = self.active_batch_jobs.lock().ok()?;
        if !guard.insert(job_id.to_string()) {
            return None;
        }
        Some(BatchJobGuard {
            set: self.active_batch_jobs.clone(),
            job_id: job_id.to_string(),
        })
    }

    pub fn spawn_batch_job(&self, job_id: String) -> bool {
        let Some(guard) = self.try_acquire_batch_job(&job_id) else {
            return false;
        };
        self.spawn_batch_job_with_guard(job_id, guard);
        true
    }

    pub fn spawn_batch_job_with_guard(&self, job_id: String, guard: BatchJobGuard) {
        let state = self.clone();
        tokio::spawn(async move {
            let _ = tieba_prime_tieba::with_background_read_lane(
                state.execute_batch_job_inner(&job_id, guard),
            )
            .await;
        });
    }

    pub async fn execute_batch_job(&self, job_id: &str) -> Result<BatchBanJob> {
        let Some(guard) = self.try_acquire_batch_job(job_id) else {
            return Err(anyhow!("批量任务正在执行中，请勿并发重入"));
        };
        if let Ok(mut set) = self.cancelled_batch_jobs.lock() {
            set.remove(job_id);
        }
        self.execute_batch_job_inner(job_id, guard).await
    }

    async fn execute_batch_job_inner(
        &self,
        job_id: &str,
        _guard: BatchJobGuard,
    ) -> Result<BatchBanJob> {
        let mut job = self
            .store
            .get_batch_job(job_id)
            .await?
            .ok_or_else(|| anyhow!("未找到批量任务"))?;
        let (_, bduss, _) = self
            .auth_tuple(
                if job.account_id.is_empty() {
                    None
                } else {
                    Some(&job.account_id)
                },
                true,
            )
            .await?;

        job.status = BatchJobStatus::Running;
        job.updated_at = Utc::now();
        self.store.upsert_batch_job(&job).await?;
        self.read_cache.invalidate_blocks(job.fid);
        self.ws.publish(WsEvent::BatchProgress(job.clone()));

        let mut completed = 0u32;
        let mut failed = 0u32;

        let job_fid = job.fid;
        let job_fname = job.fname.clone();
        let job_day = job.day;
        let job_reason = job.reason.clone();

        // GAP-02: 执行前拉取当前吧务成员列表，统一拦截保护对象
        let bawu_members = self
            .tieba
            .get_bawu_info(job_fid)
            .await
            .unwrap_or_default();
        let guard = self.effective_test_guard();
        let mut seen_portraits = HashSet::new();

        for idx in 0..job.items.len() {
            let is_cancelled = self
                .cancelled_batch_jobs
                .lock()
                .map(|s| s.contains(&job.id))
                .unwrap_or(false);
            if is_cancelled {
                job.status = BatchJobStatus::Cancelled;
                job.updated_at = Utc::now();
                let _ = self.store.upsert_batch_job(&job).await;
                self.ws.publish(WsEvent::BatchProgress(job.clone()));
                if let Ok(mut set) = self.cancelled_batch_jobs.lock() {
                    set.remove(&job.id);
                }
                return Ok(job);
            }
            let item = &mut job.items[idx];
            // CR-16: 跳过已完成、已跳过与受保护对象，严禁重复封禁或误封保护名单
            if matches!(
                item.status.as_str(),
                "ok" | "skipped" | "skipped_protected"
            ) {
                if item.status == "ok" {
                    completed += 1;
                }
                if !item.portrait.is_empty() {
                    seen_portraits.insert(normalize_portrait(&item.portrait));
                }
                continue;
            }
            let pre_norm = normalize_portrait(&item.portrait);
            if !pre_norm.is_empty() && seen_portraits.contains(&pre_norm) {
                item.status = "skipped".to_string();
                item.error = Some("重复目标（同 portrait 已处理）".to_string());
                job.completed = completed;
                job.failed = failed;
                job.updated_at = Utc::now();
                let _ = self.store.upsert_batch_job(&job).await;
                self.ws.publish(WsEvent::BatchProgress(job.clone()));
                continue;
            }
            // 第一步：优先解析用户输入（UID / 贴吧号 / 用户名 / 昵称）得到规范 portrait，
            // 再做本人、本地白名单与本吧吧务保护检查，防止以非 portrait 形式绕过保护。
            if !self.config.fixture_mode {
                let jitter = 80 + (rand::random::<u64>() % 100);
                tokio::time::sleep(std::time::Duration::from_millis(jitter)).await;
            }
            let has_valid_portrait =
                !item.portrait.trim().is_empty() && item.portrait.trim().contains("tb.1.");
            let resolved_user = if has_valid_portrait {
                Ok(UserCard {
                    portrait: item.portrait.trim().to_string(),
                    user_id: 0,
                    tieba_uid: 0,
                    user_name: String::new(),
                    nick_name: if item.nick_name.trim().is_empty() {
                        item.raw_input.clone()
                    } else {
                        item.nick_name.clone()
                    },
                    avatar_url: String::new(),
                    tb_age: String::new(),
                    ip_location: String::new(),
                    intro: String::new(),
                    post_num: 0,
                    fan_num: 0,
                    follow_num: 0,
                    like_forum_num: 0,
                    total_agree_num: 0,
                    is_followed: false,
                    sex: 0,
                    is_svip: false,
                    is_hide_posts: false,
                    local_note: None,
                    managed_forum_statuses: Vec::new(),
                    recent_posts: Vec::new(),
                    local_snapshots: Vec::new(),
                })
            } else {
                let target = if !item.portrait.is_empty() {
                    item.portrait.clone()
                } else {
                    item.raw_input.clone()
                };
                self.tieba.resolve_user(&target, &bduss).await
            };
            let user = match resolved_user {
                Ok(u) => {
                    item.portrait = u.portrait.clone();
                    item.nick_name = u.nick_name.clone();
                    u
                }
                Err(err) => {
                    item.status = "failed".to_string();
                    item.error = Some(err.to_string());
                    failed += 1;
                    job.completed = completed;
                    job.failed = failed;
                    job.updated_at = Utc::now();
                    let _ = self.store.upsert_batch_job(&job).await;
                    self.ws.publish(WsEvent::BatchProgress(job.clone()));
                    continue;
                }
            };
            // D3-05: 解析出真实 portrait 后再次按规范化 portrait 去重，避免别名/UID/portrait 重复封禁
            let canon_portrait = normalize_portrait(&user.portrait);
            if !canon_portrait.is_empty() && !seen_portraits.insert(canon_portrait) {
                item.status = "skipped".to_string();
                item.error = Some("重复目标（解析后与前项为同一用户）".to_string());
                completed += 1;
                job.completed = completed;
                job.failed = failed;
                job.updated_at = Utc::now();
                let _ = self.store.upsert_batch_job(&job).await;
                self.ws.publish(WsEvent::BatchProgress(job.clone()));
                continue;
            }

            // 第二步：R8-P2-01 + P0-3 统一保护检查（本人、本地白名单 fail-closed、本吧吧务）
            let protected_reason = match self
                .protected_target_reason(job_fid, &user.portrait, user.user_id)
                .await
            {
                Ok(reason) => reason,
                Err(err) => {
                    tracing::warn!(
                        portrait = %user.portrait,
                        "批量封禁校验白名单失败，已安全跳过：{err}"
                    );
                    Some("校验本地白名单失败，已安全跳过".to_string())
                }
            };
            let is_bawu_fallback = bawu_members.iter().any(|m| {
                (!user.portrait.is_empty() && m.portrait == user.portrait)
                    || (user.user_id > 0 && m.user_id == user.user_id)
                    || (!item.raw_input.is_empty() && m.user_name == item.raw_input)
            });
            if protected_reason.is_some() || is_bawu_fallback {
                item.status = "skipped_protected".to_string();
                item.error = Some(protected_reason.unwrap_or_else(|| {
                    "对方是本吧吧务，不能直接封禁".to_string()
                }));
                job.completed = completed;
                job.failed = failed;
                job.updated_at = Utc::now();
                let _ = self.store.upsert_batch_job(&job).await;
                self.ws.publish(WsEvent::BatchProgress(job.clone()));
                continue;
            }
            if guard.enabled
                && let Err(err) = guard.check_user_write(job_fid, user.user_id, &user.portrait)
            {
                item.status = "failed".to_string();
                item.error = Some(err.to_string());
                failed += 1;
                job.completed = completed;
                job.failed = failed;
                job.updated_at = Utc::now();
                let _ = self.store.upsert_batch_job(&job).await;
                self.ws.publish(WsEvent::BatchProgress(job.clone()));
                continue;
            }
            let resolved: Result<UserCard, tieba_prime_tieba::TiebaError> = Ok(user);
            match resolved {
                Ok(user) => {
                    item.portrait = user.portrait.clone();
                    item.nick_name = user.nick_name.clone();
                    match self
                        .tieba
                        .block(
                            &bduss,
                            job_fid,
                            &job_fname,
                            &user.portrait,
                            job_day,
                            &job_reason,
                            LoopBanFlagMode::Auto,
                        )
                        .await
                    {
                        Ok(()) => {
                            self.user_card_cache.invalidate_user(
                                &user.portrait,
                                (user.user_id > 0).then_some(user.user_id),
                            );
                            item.status = "ok".to_string();
                            item.error = None;
                            completed += 1;
                        }
                        Err(e) => {
                            item.status = "failed".to_string();
                            item.error = Some(e.to_string());
                            failed += 1;
                        }
                    }
                }
                Err(e) => {
                    item.status = "failed".to_string();
                    item.error = Some(e.to_string());
                    failed += 1;
                }
            }
            job.completed = completed;
            job.failed = failed;
            job.updated_at = Utc::now();
            let _ = self.store.upsert_batch_job(&job).await;
            self.ws.publish(WsEvent::BatchProgress(job.clone()));
        }
        job.completed = completed;
        job.failed = failed;
        job.updated_at = Utc::now();
        let _ = self.store.upsert_batch_job(&job).await;
        self.ws.publish(WsEvent::BatchProgress(job.clone()));

        job.completed = completed;
        job.failed = failed;
        job.status = if failed == 0 {
            BatchJobStatus::Completed
        } else {
            BatchJobStatus::PartialFailed
        };
        job.updated_at = Utc::now();
        self.store.upsert_batch_job(&job).await?;
        self.read_cache.invalidate_blocks(job.fid);
        self.ws.publish(WsEvent::BatchProgress(job.clone()));

        self.dispatch_notification(NotificationPayload {
            event_type: NotificationEventType::BatchJobFinished,
            fid: job.fid,
            fname: job.fname.clone(),
            title: format!("批量封禁完成：{}吧", job.fname),
            body: format!("共 {} 人，成功 {}，失败 {}", job.total, job.completed, job.failed),
            deep_link: Some(json!({ "fid": job.fid, "batch_job_id": job.id })),
            review_item_id: None,
            created_at: Utc::now(),
        })
        .await;
        Ok(job)
    }


    pub(super) async fn resolve_batch_target_card(
        &self,
        item: &BatchLoopTargetInput,
        bduss: &str,
        strict_portrait: bool,
    ) -> Result<tieba_prime_domain::UserCard> {
        let raw_target = item.target.trim();
        let is_suspicious = tieba_prime_engine::is_suspicious_tb1_portrait(raw_target);
        if !is_suspicious {
            let user = self.tieba.resolve_user(raw_target, bduss).await?;
            let clean_p = tieba_prime_tieba::clean_portrait(&user.portrait);
            if strict_portrait && tieba_prime_engine::is_suspicious_tb1_portrait(&clean_p) {
                return Err(anyhow!(
                    "目标「{raw_target}」解析返回了异常的用户标识（{clean_p}），请先调用 harvest_forum_candidates 或 search_users 获取真实 portrait"
                ));
            }
            return Ok(user);
        }

        let mut candidates: Vec<String> = Vec::new();
        if let Some(nick) = item.nick_name.as_deref().map(str::trim)
            && !nick.is_empty()
            && !tieba_prime_engine::is_suspicious_tb1_portrait(nick)
        {
            candidates.push(nick.to_string());
        }
        if let Some(stripped) = raw_target
            .strip_prefix("tb.1.")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && !candidates.iter().any(|c| c.eq_ignore_ascii_case(stripped))
        {
            candidates.push(stripped.to_string());
        }

        for cand in &candidates {
            if let Ok(user) = self.tieba.resolve_user(cand, bduss).await {
                let clean_p = tieba_prime_tieba::clean_portrait(&user.portrait);
                if !clean_p.is_empty()
                    && (!strict_portrait
                        || !tieba_prime_engine::is_suspicious_tb1_portrait(&clean_p))
                {
                    return Ok(user);
                }
            }
            if let Ok(hits) = self.tieba.search_users(cand, bduss).await
                && let Some(hit) = hits.into_iter().find(|h| {
                    let hp = tieba_prime_tieba::clean_portrait(&h.portrait);
                    !hp.is_empty()
                        && (!strict_portrait
                            || !tieba_prime_engine::is_suspicious_tb1_portrait(&hp))
                        && (h.nick_name.trim().eq_ignore_ascii_case(cand)
                            || h.user_name.trim().eq_ignore_ascii_case(cand))
                })
            {
                let clean_p = tieba_prime_tieba::clean_portrait(&hit.portrait);
                if let Ok(card) = self.tieba.resolve_user(&clean_p, bduss).await {
                    let card_p = tieba_prime_tieba::clean_portrait(&card.portrait);
                    if !card_p.is_empty()
                        && (!strict_portrait
                            || !tieba_prime_engine::is_suspicious_tb1_portrait(&card_p))
                    {
                        return Ok(card);
                    }
                }
                return Ok(tieba_prime_domain::UserCard {
                    portrait: clean_p,
                    user_id: hit.user_id,
                    tieba_uid: hit.tieba_uid,
                    user_name: hit.user_name,
                    nick_name: hit.nick_name,
                    avatar_url: hit.avatar_url,
                    tb_age: hit.tb_age,
                    ip_location: hit.ip_location,
                    intro: hit.intro,
                    post_num: 0,
                    fan_num: hit.fans_num,
                    follow_num: 0,
                    like_forum_num: 0,
                    total_agree_num: 0,
                    is_followed: hit.is_followed,
                    sex: 0,
                    is_svip: false,
                    is_hide_posts: false,
                    local_note: None,
                    managed_forum_statuses: Vec::new(),
                    recent_posts: Vec::new(),
                    local_snapshots: Vec::new(),
                });
            }
        }

        // 离线演示模式（fixture）兼容既有测试用简写 portrait（如 tb.1.cand_alpha），未知伪标识仍会失败剔除
        if !strict_portrait
            && let Ok(user) = self.tieba.resolve_user(raw_target, bduss).await
        {
            return Ok(user);
        }

        Err(anyhow!(
            "疑似伪造或截断的用户标识「{raw_target}」无法解析为真实用户，请先调用 harvest_forum_candidates 或 search_users 获取真实 portrait"
        ))
    }

    /// 在构建 `create_batch_loop_ban` / `create_batch_ban` 确认卡前补全贴吧名称并校验/回填疑似伪造 `tb.1.xxx` 目标
    pub(crate) async fn prepare_batch_confirm_arguments(
        &self,
        mut args: Value,
        strict_portrait: bool,
    ) -> std::result::Result<Value, String> {
        let (_, bduss, stoken) = self
            .auth_tuple_or_guest(None)
            .await
            .map_err(|e| format!("读取当前账号状态失败：{e}"))?;

        let Some(obj) = args.as_object_mut() else {
            return Ok(args);
        };

        let fid = obj
            .get("fid")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
            })
            .filter(|&n| n > 0);
        let has_valid_fname = obj
            .get("fname")
            .or_else(|| obj.get("forum_name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .is_some_and(|s| !s.is_empty() && !s.starts_with("fid_"));
        if !has_valid_fname && let Some(fid) = fid {
            let forum = self.resolve_forum_by_fid(fid, &bduss, stoken.as_deref()).await;
            let trimmed = forum.fname.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("fid_") {
                obj.insert("fname".to_string(), Value::String(trimmed.to_string()));
            }
        }

        let Some(raw_targets) = obj.get("targets").and_then(Value::as_array).cloned() else {
            return Ok(args);
        };

        let mut sanitized: Vec<Value> = Vec::with_capacity(raw_targets.len());
        let mut dropped: Vec<String> = Vec::new();
        for entry in raw_targets {
            let (raw_target, orig_nick) = match &entry {
                Value::String(s) => (s.trim().to_string(), None),
                Value::Object(map) => {
                    let t = map
                        .get("target")
                        .or_else(|| map.get("portrait"))
                        .or_else(|| map.get("user"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let nick = map
                        .get("nick_name")
                        .or_else(|| map.get("name"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string);
                    (t, nick)
                }
                _ => continue,
            };
            if raw_target.is_empty() {
                continue;
            }
            if !tieba_prime_engine::is_suspicious_tb1_portrait(&raw_target) {
                sanitized.push(entry);
                continue;
            }
            let input = BatchLoopTargetInput {
                target: raw_target.clone(),
                nick_name: orig_nick.clone(),
            };
            match self
                .resolve_batch_target_card(&input, &bduss, strict_portrait)
                .await
            {
                Ok(card) => {
                    let real_p = tieba_prime_tieba::clean_portrait(&card.portrait);
                    if real_p.is_empty()
                        || (strict_portrait
                            && tieba_prime_engine::is_suspicious_tb1_portrait(&real_p))
                    {
                        dropped.push(raw_target);
                        continue;
                    }
                    let resolved_nick = if !card.nick_name.trim().is_empty() {
                        card.nick_name.trim().to_string()
                    } else if !card.user_name.trim().is_empty() {
                        card.user_name.trim().to_string()
                    } else {
                        orig_nick.clone().unwrap_or_default()
                    };
                    match entry {
                        Value::Object(mut map) => {
                            map.insert("target".to_string(), Value::String(real_p));
                            if !resolved_nick.is_empty()
                                && orig_nick.as_deref().is_none_or(|n| n == raw_target)
                            {
                                map.insert("nick_name".to_string(), Value::String(resolved_nick));
                            }
                            sanitized.push(Value::Object(map));
                        }
                        _ => {
                            let mut map = serde_json::Map::new();
                            map.insert("target".to_string(), Value::String(real_p));
                            if !resolved_nick.is_empty() {
                                map.insert("nick_name".to_string(), Value::String(resolved_nick));
                            }
                            sanitized.push(Value::Object(map));
                        }
                    }
                }
                Err(_) => {
                    dropped.push(raw_target);
                }
            }
        }

        if sanitized.is_empty() {
            let reason = if dropped.is_empty() {
                "targets 中未包含有效用户".to_string()
            } else {
                format!(
                    "未能验证到任何真实目标用户（已拦截无法解析的伪造标识：{}）",
                    dropped.join("、")
                )
            };
            return Err(format!(
                "{reason}，请先调用 harvest_forum_candidates 或 search_users 获取真实 portrait 后再生成确认卡"
            ));
        }
        obj.insert("targets".to_string(), Value::Array(sanitized));
        Ok(args)
    }

    /// 一次性批量封禁并写入/更新循环封禁队列（支持确认卡逐人剔除、保护白名单跳过与 TestWriteGuard 硬围栏）
    pub async fn execute_batch_loop_ban(
        &self,
        args: &Value,
        default_day: u32,
    ) -> Result<(String, Value)> {
        let fid = args
            .get("fid")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
            })
            .filter(|&n| n > 0)
            .ok_or_else(|| anyhow!("缺少有效的管辖吧编号 fid"))?;

        let day_i64 = args
            .get("day")
            .and_then(Value::as_i64)
            .unwrap_or(i64::from(default_day));
        if !(1..=90).contains(&day_i64) {
            return Err(anyhow!("封禁天数必须在 1 到 90 天之间"));
        }
        let day = day_i64 as u32;

        let interval_hours = match args.get("interval_hours").and_then(Value::as_i64) {
            Some(h) if h > 0 => h as u32,
            Some(_) => return Err(anyhow!("续封间隔小时数必须大于 0")),
            None => batch_loop_interval_hours(day),
        };

        let total_rounds = match args.get("total_rounds") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let r = v
                    .as_i64()
                    .ok_or_else(|| anyhow!("循环次数必须为正整数或 null"))?;
                if r <= 0 {
                    return Err(anyhow!("循环次数必须大于 0"));
                }
                Some(r as u32)
            }
        };

        let also_block_now = args
            .get("also_block_now")
            .and_then(Value::as_bool)
            .unwrap_or(true);

        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("批量循封处置")
            .to_string();

        let parsed_targets = parse_batch_loop_ban_targets(args)?;
        let total_requested = parsed_targets.len();

        let excluded_matcher = extract_excluded_targets(args);
        let mut remaining_targets = Vec::with_capacity(parsed_targets.len());
        let mut excluded_count: usize = 0;
        for item in parsed_targets {
            if is_target_excluded(&item.target, item.nick_name.as_deref(), &excluded_matcher) {
                excluded_count += 1;
            } else {
                remaining_targets.push(item);
            }
        }

        if remaining_targets.is_empty() {
            let summary = format!(
                "已剔除全部 {} 个目标，未执行任何封禁或循封操作",
                total_requested
            );
            return Ok((
                summary,
                json!({
                    "fid": fid,
                    "day": day,
                    "interval_hours": interval_hours,
                    "also_block_now": also_block_now,
                    "total_requested": total_requested,
                    "excluded_count": excluded_count,
                    "skipped_whitelist": 0,
                    "loop_bans_created": 0,
                    "loop_bans_updated": 0,
                    "block_succeeded": 0,
                    "block_failed": 0,
                    "batch_job_id": Value::Null,
                    "errors": [],
                }),
            ));
        }

        // 测试模式下先校验目标 fid 是否在允许白名单内
        let guard = self.effective_test_guard();
        if guard.enabled {
            guard
                .check_forum_write(fid)
                .map_err(|e| anyhow!("{e}"))?;
        }

        let (acc_id, bduss, stoken) = self.auth_tuple(None, true).await?;
        let forum = self.resolve_forum_by_fid(fid, &bduss, stoken.as_deref()).await;
        let bawu_members = self.tieba.get_bawu_info(fid).await.unwrap_or_default();
        let existing_loop_bans = self.store.list_loop_bans(Some(fid)).await.unwrap_or_default();

        struct ResolvedActionTarget {
            user: tieba_prime_domain::UserCard,
            norm_portrait: String,
            display_nick: String,
        }

        let mut seen_portraits: HashSet<String> = HashSet::new();
        let mut actionable: Vec<ResolvedActionTarget> = Vec::new();
        let mut skipped_whitelist: usize = 0;
        let mut errors: Vec<String> = Vec::new();

        let strict_portrait = !self.config.fixture_mode;
        // 先全量解析并完成双白名单护栏 + 保护白名单 + 吧务/本人校验，避免中途越界造成半截写入
        for item in remaining_targets {
            match self
                .resolve_batch_target_card(&item, &bduss, strict_portrait)
                .await
            {
                Ok(user) => {
                    let norm_portrait = normalize_harvest_portrait(&user.portrait);
                    let dedup_key = if !norm_portrait.is_empty() {
                        norm_portrait.to_ascii_lowercase()
                    } else if user.user_id > 0 {
                        format!("u:{}", user.user_id)
                    } else {
                        item.target.to_ascii_lowercase()
                    };
                    if !seen_portraits.insert(dedup_key) {
                        continue;
                    }

                    // 优先核对本地保护白名单，以便准确计入 skipped_whitelist
                    let note_res = match self.store.get_user_note(&user.portrait).await {
                        Ok(Some(n)) => Ok(Some(n)),
                        Ok(None) if !norm_portrait.is_empty() && norm_portrait != user.portrait => {
                            self.store.get_user_note(&norm_portrait).await
                        }
                        other => other,
                    };
                    match note_res {
                        Ok(Some(note)) if is_whitelisted_note(&note) => {
                            skipped_whitelist += 1;
                            continue;
                        }
                        Err(err) => {
                            errors.push(format!(
                                "{}: 白名单核对失败，已安全跳过（{}）",
                                item.target, err
                            ));
                            continue;
                        }
                        _ => {}
                    }

                    // TestWriteGuard 双白名单硬围栏：任意越界目标立即整批拒绝，绝不部分写入
                    if guard.enabled {
                        guard
                            .check_user_write(fid, user.user_id, &user.portrait)
                            .map_err(|e| anyhow!("{e}"))?;
                    }

                    // 保护当前登录本人与本吧吧务
                    match self
                        .protected_target_reason(fid, &user.portrait, user.user_id)
                        .await
                    {
                        Ok(Some(protected)) => {
                            errors.push(format!("{}: {}", item.target, protected));
                            continue;
                        }
                        Err(err) => {
                            errors.push(format!(
                                "{}: 保护状态核对失败，已安全跳过（{}）",
                                item.target, err
                            ));
                            continue;
                        }
                        Ok(None) => {}
                    }
                    let is_bawu = bawu_members.iter().any(|m| {
                        (!norm_portrait.is_empty()
                            && normalize_harvest_portrait(&m.portrait)
                                .eq_ignore_ascii_case(&norm_portrait))
                            || (user.user_id > 0 && m.user_id == user.user_id)
                    });
                    if is_bawu {
                        errors.push(format!("{}: 目标为本吧吧务成员，已跳过", item.target));
                        continue;
                    }

                    let display_nick = item
                        .nick_name
                        .filter(|s| !s.trim().is_empty())
                        .or_else(|| {
                            let n = user.nick_name.trim();
                            (!n.is_empty()).then(|| n.to_string())
                        })
                        .unwrap_or_else(|| user.user_name.clone());

                    actionable.push(ResolvedActionTarget {
                        user,
                        norm_portrait,
                        display_nick,
                    });
                }
                Err(err) => {
                    if guard.enabled {
                        let parsed_uid = item.target.parse::<i64>().unwrap_or(0);
                        guard
                            .check_user_write(fid, parsed_uid, &item.target)
                            .map_err(|e| anyhow!("{e}"))?;
                    }
                    errors.push(format!("{}: 解析用户失败（{}）", item.target, err));
                }
            }
        }

        // 写入或更新 loop_bans（enabled = true 即 LoopBanStatus::Active）
        let now = Utc::now();
        let mut loop_bans_created: usize = 0;
        let mut loop_bans_updated: usize = 0;
        let mut task_by_portrait: HashMap<String, LoopBanTask> = HashMap::new();

        for target in &actionable {
            let existing = existing_loop_bans.iter().find(|t| {
                t.account_id == acc_id
                    && t.fid == fid
                    && ((!target.norm_portrait.is_empty()
                        && normalize_harvest_portrait(&t.portrait)
                            .eq_ignore_ascii_case(&target.norm_portrait))
                        || (target.user.user_id > 0 && t.user_id == target.user.user_id))
            });

            let task = if let Some(prev) = existing {
                let mut updated = prev.clone();
                updated.fname = forum.fname.clone();
                updated.user_id = target.user.user_id;
                updated.nick_name = target.display_nick.clone();
                updated.portrait = target.user.portrait.clone();
                updated.day = day;
                updated.interval_hours = interval_hours;
                updated.total_rounds = total_rounds;
                updated.reason = reason.clone();
                updated.status = tieba_prime_domain::LoopBanStatus::Active;
                updated.next_run_at = checked_next_run_at(now, interval_hours)?;
                updated.last_error = None;
                updated.consecutive_failures = 0;
                updated.updated_at = now;
                loop_bans_updated += 1;
                updated
            } else {
                loop_bans_created += 1;
                LoopBanTask {
                    id: Uuid::new_v4().to_string(),
                    account_id: acc_id.clone(),
                    fid,
                    fname: forum.fname.clone(),
                    user_id: target.user.user_id,
                    nick_name: target.display_nick.clone(),
                    portrait: target.user.portrait.clone(),
                    day,
                    interval_hours,
                    total_rounds,
                    executed_rounds: 0,
                    reason: reason.clone(),
                    status: tieba_prime_domain::LoopBanStatus::Active,
                    next_run_at: checked_next_run_at(now, interval_hours)?,
                    last_run_at: None,
                    last_error: None,
                    consecutive_failures: 0,
                    created_at: now,
                    updated_at: now,
                }
            };

            self.store.upsert_loop_ban(&task).await?;
            if !target.norm_portrait.is_empty() {
                task_by_portrait.insert(target.norm_portrait.to_ascii_lowercase(), task);
            }
        }

        if loop_bans_created + loop_bans_updated > 0 {
            self.loop_ban_notify.notify_one();
        }

        // 若 also_block_now == true，通过现有批量封禁链路执行首轮封禁并立刻失效本吧 blocks 缓存
        let mut block_succeeded: u32 = 0;
        let mut block_failed: u32 = 0;
        let mut batch_job_id: Option<String> = None;

        if also_block_now && !actionable.is_empty() {
            let job_id = Uuid::new_v4().to_string();
            let job = BatchBanJob {
                id: job_id.clone(),
                account_id: acc_id.clone(),
                fid,
                fname: forum.fname.clone(),
                day,
                reason: reason.clone(),
                status: BatchJobStatus::Pending,
                total: actionable.len() as u32,
                completed: 0,
                failed: 0,
                items: actionable
                    .iter()
                    .map(|t| BatchBanItem {
                        id: Uuid::new_v4().to_string(),
                        raw_input: if !t.user.portrait.is_empty() {
                            t.user.portrait.clone()
                        } else {
                            t.user.user_name.clone()
                        },
                        portrait: t.user.portrait.clone(),
                        nick_name: t.display_nick.clone(),
                        status: "pending".to_string(),
                        error: None,
                    })
                    .collect(),
                created_at: Utc::now(),
                updated_at: Utc::now(),
            };
            self.store.upsert_batch_job(&job).await?;
            let finished = self.execute_batch_job(&job_id).await?;
            self.read_cache.invalidate_blocks(fid);

            block_succeeded = finished.completed;
            block_failed = finished.failed;
            batch_job_id = Some(finished.id.clone());

            let done_at = Utc::now();
            for item in &finished.items {
                if item.status == "ok" {
                    let key = if !item.portrait.trim().is_empty() {
                        normalize_harvest_portrait(&item.portrait)
                    } else {
                        normalize_harvest_portrait(&item.raw_input)
                    }
                    .to_ascii_lowercase();
                    if let Some(mut task) = task_by_portrait.remove(&key) {
                        task.executed_rounds += 1;
                        task.last_run_at = Some(done_at);
                        task.updated_at = done_at;
                        if let Some(max_rounds) = task.total_rounds
                            && task.executed_rounds >= max_rounds
                        {
                            task.status = tieba_prime_domain::LoopBanStatus::Completed;
                        }
                        let _ = self.store.upsert_loop_ban(&task).await;
                    }
                } else if item.status == "failed" {
                    let label = if !item.nick_name.trim().is_empty() {
                        item.nick_name.as_str()
                    } else {
                        item.raw_input.as_str()
                    };
                    errors.push(format!(
                        "{}: {}",
                        label,
                        item.error.as_deref().unwrap_or("首轮封禁失败")
                    ));
                }
            }
        }

        self.record_audit(
            "assistant",
            "create_batch_loop_ban",
            &format!("fid:{fid}"),
            block_failed == 0 && errors.is_empty(),
            &format!(
                "requested={total_requested} excluded={excluded_count} whitelist={skipped_whitelist} loop_created={loop_bans_created} loop_updated={loop_bans_updated} block_ok={block_succeeded} block_fail={block_failed}"
            ),
        )
        .await;

        let summary = if also_block_now {
            format!(
                "已完成 {}吧 批量循封：新增循封 {} 人、更新 {} 人，首轮封禁成功 {} 人、失败 {} 人（剔除 {} 人、白名单跳过 {} 人）",
                forum.fname,
                loop_bans_created,
                loop_bans_updated,
                block_succeeded,
                block_failed,
                excluded_count,
                skipped_whitelist
            )
        } else {
            format!(
                "已将目标加入 {}吧 循环封禁队列：新增 {} 人、更新 {} 人（剔除 {} 人、白名单跳过 {} 人）",
                forum.fname,
                loop_bans_created,
                loop_bans_updated,
                excluded_count,
                skipped_whitelist
            )
        };

        let payload = json!({
            "fid": fid,
            "day": day,
            "interval_hours": interval_hours,
            "also_block_now": also_block_now,
            "total_requested": total_requested,
            "excluded_count": excluded_count,
            "skipped_whitelist": skipped_whitelist,
            "loop_bans_created": loop_bans_created,
            "loop_bans_updated": loop_bans_updated,
            "block_succeeded": block_succeeded,
            "block_failed": block_failed,
            "batch_job_id": batch_job_id,
            "errors": errors,
        });

        Ok((summary, payload))
    }

}

pub(super) fn batch_loop_interval_hours(day: u32) -> u32 {
    if day >= 2 {
        (day - 1).saturating_mul(24)
    } else {
        23
    }
}

#[derive(Debug, Clone)]
pub(super) struct BatchLoopTargetInput {
    pub(super) target: String,
    pub(super) nick_name: Option<String>,
}

pub(super) fn parse_batch_loop_ban_targets(args: &Value) -> Result<Vec<BatchLoopTargetInput>> {
    let arr = args
        .get("targets")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("缺少 targets 数组"))?;
    if arr.is_empty() || arr.len() > 100 {
        return Err(anyhow!("目标用户数量必须在 1 到 100 之间"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        match item {
            Value::String(s) => {
                let t = s.trim();
                if !t.is_empty() {
                    out.push(BatchLoopTargetInput {
                        target: t.to_string(),
                        nick_name: None,
                    });
                }
            }
            Value::Object(map) => {
                let t = map
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if !t.is_empty() {
                    let nick = map
                        .get("nick_name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string);
                    out.push(BatchLoopTargetInput {
                        target: t.to_string(),
                        nick_name: nick,
                    });
                }
            }
            _ => {}
        }
    }
    if out.is_empty() {
        return Err(anyhow!("targets 中未包含有效目标"));
    }
    Ok(out)
}

pub(super) fn extract_excluded_targets(args: &Value) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Some(arr) = args.get("excluded_targets").and_then(Value::as_array) {
        for v in arr {
            if let Some(s) = v.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    set.insert(trimmed.to_ascii_lowercase());
                    let norm = normalize_harvest_portrait(trimmed).to_ascii_lowercase();
                    if !norm.is_empty() {
                        set.insert(norm);
                    }
                }
            }
        }
    }
    set
}

pub(super) fn is_target_excluded(target: &str, nick_name: Option<&str>, excluded: &HashSet<String>) -> bool {
    if excluded.is_empty() {
        return false;
    }
    let t_lower = target.trim().to_ascii_lowercase();
    let t_norm = normalize_harvest_portrait(target).to_ascii_lowercase();
    if excluded.contains(&t_lower) || (!t_norm.is_empty() && excluded.contains(&t_norm)) {
        return true;
    }
    if let Some(nick) = nick_name {
        let n_lower = nick.trim().to_ascii_lowercase();
        if !n_lower.is_empty() && excluded.contains(&n_lower) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json,
        extract::{Path, State},
    };
    use std::sync::atomic::AtomicU32;
    use tieba_prime_tieba::{BawuMember, Page, QrLoginPoll, Result as TiebaResult, SelfInfo};

    use crate::routes::moderation::{
        HandleAppealsRequest, UnblockRequest, handle_appeals, unblock,
    };

    #[derive(Default)]
    struct LoopBanGateway {
        blocks: Vec<BanListEntry>,
        appeals: Vec<UnblockAppeal>,
        list_error: bool,
        block_error: Option<&'static str>,
        block_calls: AtomicU32,
        list_calls: AtomicU32,
        unblock_calls: AtomicU32,
        approved_calls: AtomicU32,
    }

    #[async_trait]
    impl TiebaGateway for LoopBanGateway {
        async fn get_self_info(&self, _: &str, _: Option<&str>) -> TiebaResult<SelfInfo> {
            unreachable!()
        }

        async fn qr_login_start(&self) -> TiebaResult<QrLoginSession> {
            unreachable!()
        }

        async fn qr_login_poll(&self, _: &str) -> TiebaResult<QrLoginPoll> {
            unreachable!()
        }

        async fn resolve_forum(&self, _: &str, _: &str, _: Option<&str>) -> TiebaResult<Forum> {
            unreachable!()
        }

        async fn get_follow_forums(&self, _: &str) -> TiebaResult<Vec<Forum>> {
            unreachable!()
        }

        async fn get_bawu_info(&self, _: i64) -> TiebaResult<Vec<BawuMember>> {
            Ok(Vec::new())
        }

        async fn get_threads(
            &self,
            _: i64,
            _: &str,
            _: u32,
            _: i32,
            _: &str,
        ) -> TiebaResult<Page<ThreadSummary>> {
            unreachable!()
        }

        async fn get_posts(&self, _: i64, _: u32, _: bool, _: &str) -> TiebaResult<ThreadDetail> {
            unreachable!()
        }

        async fn get_comments(
            &self,
            _: i64,
            _: i64,
            _: u32,
            _: &str,
        ) -> TiebaResult<Page<CommentItem>> {
            unreachable!()
        }

        async fn resolve_user(&self, _: &str, _: &str) -> TiebaResult<UserCard> {
            Err(TiebaError::NotFound("用户"))
        }

        async fn get_user_posts(
            &self,
            _: &str,
            _: u32,
            _: &str,
        ) -> TiebaResult<Vec<ContentSnapshot>> {
            unreachable!()
        }

        async fn block(
            &self,
            _: &str,
            _: i64,
            _: &str,
            _: &str,
            _: u32,
            _: &str,
            _: LoopBanFlagMode,
        ) -> TiebaResult<()> {
            self.block_calls.fetch_add(1, Ordering::Relaxed);
            if let Some(message) = self.block_error {
                return Err(TiebaError::remote_msg(77, message));
            }
            Ok(())
        }

        async fn unblock(
            &self,
            _: &str,
            _: Option<&str>,
            _: i64,
            _: i64,
            _: &str,
        ) -> TiebaResult<()> {
            self.unblock_calls.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }

        async fn get_blocks(
            &self,
            _: &str,
            stoken: Option<&str>,
            _: i64,
            page: u32,
        ) -> TiebaResult<Vec<BanListEntry>> {
            assert_eq!(stoken, Some("mock-stoken"));
            self.list_calls.fetch_add(1, Ordering::Relaxed);
            if self.list_error {
                return Err(TiebaError::Network("timeout"));
            }
            Ok(self
                .blocks
                .iter()
                .skip(20 * (page as usize - 1))
                .take(20)
                .cloned()
                .collect())
        }

        async fn del_thread(&self, _: &str, _: Option<&str>, _: i64, _: i64) -> TiebaResult<()> {
            unreachable!()
        }

        async fn del_post(
            &self,
            _: &str,
            _: Option<&str>,
            _: i64,
            _: i64,
            _: i64,
        ) -> TiebaResult<()> {
            unreachable!()
        }

        async fn recover_thread(
            &self,
            _: &str,
            _: Option<&str>,
            _: i64,
            _: i64,
        ) -> TiebaResult<()> {
            unreachable!()
        }

        async fn recover_post(
            &self,
            _: &str,
            _: Option<&str>,
            _: i64,
            _: i64,
            _: i64,
        ) -> TiebaResult<()> {
            unreachable!()
        }

        async fn get_unblock_appeals(
            &self,
            _: &str,
            _: Option<&str>,
            _: i64,
            page: u32,
        ) -> TiebaResult<Vec<UnblockAppeal>> {
            assert_eq!(self.approved_calls.load(Ordering::Relaxed), 0);
            Ok(self
                .appeals
                .iter()
                .skip(50 * (page as usize - 1))
                .take(50)
                .cloned()
                .collect())
        }

        async fn handle_unblock_appeals(
            &self,
            _: &str,
            _: Option<&str>,
            _: i64,
            ids: &[i64],
            refuse: bool,
        ) -> TiebaResult<()> {
            assert_eq!(ids, &[51]);
            if !refuse {
                self.approved_calls.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        }

        async fn get_bawu_postlogs(
            &self,
            _: &str,
            _: Option<&str>,
            _: i64,
            _: u32,
        ) -> TiebaResult<Vec<BawuLogItem>> {
            unreachable!()
        }

        async fn get_bawu_userlogs(
            &self,
            _: &str,
            _: Option<&str>,
            _: i64,
            _: u32,
        ) -> TiebaResult<Vec<BawuLogItem>> {
            unreachable!()
        }
    }

    async fn seed_loop_ban(
        gateway: Arc<LoopBanGateway>,
        time_since_seal: Duration,
    ) -> (AppState, LoopBanTask) {
        let (state, account_id) = test_make_state(gateway).await;
        let now = Utc::now();
        let task = LoopBanTask {
            id: "loop-ban".into(),
            account_id,
            fid: 2345,
            fname: "测试".into(),
            portrait: "tb.1.target?t=first".into(),
            user_id: 42,
            nick_name: "测试目标".into(),
            day: 1,
            interval_hours: 22,
            reason: "测试".into(),
            total_rounds: None,
            executed_rounds: 1,
            status: LoopBanStatus::Active,
            last_run_at: Some(now - time_since_seal),
            next_run_at: now - Duration::seconds(1),
            last_error: None,
            consecutive_failures: 0,
            created_at: now - time_since_seal,
            updated_at: now,
        };
        state.store.upsert_loop_ban(&task).await.unwrap();
        (state, task)
    }

    async fn loop_ban_unblock_notification_id(
        events: &mut tokio::sync::broadcast::Receiver<WsEvent>,
    ) -> String {
        let (title, body, link) = tokio::time::timeout(StdDuration::from_secs(2), async {
            loop {
                if let WsEvent::NativeNotify {
                    title,
                    body,
                    deep_link,
                    ..
                } = events.recv().await.unwrap()
                {
                    break (title, body, deep_link.unwrap());
                }
            }
        })
        .await
        .expect("unblock notification");
        assert_eq!(title, "自动续封已暂停：测试吧");
        assert!(body.contains("你自动续期的封禁"));
        assert!(body.contains("查看详情选择是否继续续期"));
        assert_eq!(link["kind"], "loop_ban");
        link["loop_ban_task_id"].as_str().unwrap().to_owned()
    }

    async fn assert_loop_ban_status(
        state: &AppState,
        id: &str,
        status: LoopBanStatus,
    ) -> LoopBanTask {
        let task = state.store.get_loop_ban(id).await.unwrap().unwrap();
        assert_eq!(task.status, status);
        task
    }

    #[test]
    fn loop_ban_recognizes_already_banned_messages_and_codes() {
        for error in [
            "该用户已被封禁，请勿重复封禁",
            "该用户正在封禁",
            "该用户已经在小黑屋",
            "Already banned",
            "贴吧未能完成此操作（错误码 300001）",
            "贴吧未能完成此操作（错误码 3150003）",
        ] {
            assert!(is_already_banned_error(error), "{error}");
        }
        assert!(!is_already_banned_error("贴吧未能完成此操作（错误码 31500030）"));
    }

    #[tokio::test]
    async fn loop_ban_in_app_unblock_pauses_only_matching_active_tasks_and_notifies() {
        let gateway = Arc::new(LoopBanGateway::default());
        let (state, task) = seed_loop_ban(gateway.clone(), Duration::hours(22)).await;
        for (id, fid, user_id, portrait, status) in [
            (
                "by-portrait",
                task.fid,
                0,
                "tb.1.target?t=other",
                LoopBanStatus::Active,
            ),
            (
                "by-id",
                task.fid,
                task.user_id,
                "tb.1.other",
                LoopBanStatus::Active,
            ),
            (
                "wrong-forum",
                task.fid + 1,
                task.user_id,
                "tb.1.target",
                LoopBanStatus::Active,
            ),
            (
                "wrong-user",
                task.fid,
                5,
                "tb.1.other",
                LoopBanStatus::Active,
            ),
            (
                "already-paused",
                task.fid,
                task.user_id,
                "tb.1.target",
                LoopBanStatus::Paused,
            ),
        ] {
            state
                .store
                .upsert_loop_ban(&LoopBanTask {
                    id: id.into(),
                    fid,
                    user_id,
                    portrait: portrait.into(),
                    status,
                    ..task.clone()
                })
                .await
                .unwrap();
        }
        let mut events = state.ws.subscribe();
        let _ = unblock(
            State(state.clone()),
            Json(UnblockRequest {
                account_id: None,
                fid: task.fid,
                target: None,
                portrait: Some(" tb.1.target?t=request ".into()),
                user_id: Some(task.user_id),
            }),
        )
        .await
        .unwrap();

        assert_eq!(gateway.unblock_calls.load(Ordering::Relaxed), 1);
        for id in ["loop-ban", "by-portrait", "by-id"] {
            let paused = assert_loop_ban_status(&state, id, LoopBanStatus::Paused).await;
            assert_eq!(paused.last_error.as_deref(), Some(IN_APP_UNBLOCK_NOTICE));
            assert_eq!(paused.executed_rounds, 1);
        }
        let mut notified = [
            loop_ban_unblock_notification_id(&mut events).await,
            loop_ban_unblock_notification_id(&mut events).await,
            loop_ban_unblock_notification_id(&mut events).await,
        ];
        notified.sort();
        assert_eq!(notified, ["by-id", "by-portrait", "loop-ban"]);
        assert!(events.try_recv().is_err());
        assert_loop_ban_status(&state, "wrong-forum", LoopBanStatus::Active).await;
        assert_loop_ban_status(&state, "wrong-user", LoopBanStatus::Active).await;
        let already_paused =
            assert_loop_ban_status(&state, "already-paused", LoopBanStatus::Paused).await;
        assert_eq!(already_paused.last_error, None);
        let audit = state.store.list_audit_events(20).await.unwrap();
        assert_eq!(
            audit
                .iter()
                .filter(|event| event.action == "loop_ban_auto_paused_unblocked")
                .count(),
            3
        );
    }

    #[tokio::test]
    async fn loop_ban_applies_only_approved_appeals_and_checks_later_pages() {
        let gateway = Arc::new(LoopBanGateway {
            appeals: (1..=51)
                .map(|id| UnblockAppeal {
                    appeal_id: id,
                    user_id: if id == 51 { 42 } else { id + 100 },
                    portrait: String::new(),
                    nick_name: String::new(),
                    appeal_reason: String::new(),
                    punisher_name: String::new(),
                    punish_day: 1,
                    punish_reason: String::new(),
                    appeal_time: Utc::now().timestamp(),
                })
                .collect(),
            ..Default::default()
        });
        let (state, task) = seed_loop_ban(gateway.clone(), Duration::hours(22)).await;
        state
            .store
            .upsert_forum(&Forum {
                fid: task.fid,
                fname: task.fname.clone(),
                avatar_url: String::new(),
                slogan: String::new(),
                member_num: 1,
                post_num: 1,
                thread_num: 1,
                nav_tabs: Vec::new(),
                bawu_role: BawuRole::Manager,
                mod_check_status: ModCheckStatus::Confirmed,
                managed_by_account_id: Some(task.account_id.clone()),
                is_pinned: false,
                patrol_enabled: false,
                active_preset_id: None,
                updated_at: Utc::now(),
            })
            .await
            .unwrap();

        let mut events = state.ws.subscribe();
        for refuse in [true, false] {
            let _ = handle_appeals(
                State(state.clone()),
                Path(task.fid),
                Json(HandleAppealsRequest {
                    appeal_ids: vec![51],
                    refuse,
                }),
            )
            .await
            .unwrap();
            let status = if refuse {
                LoopBanStatus::Active
            } else {
                LoopBanStatus::Paused
            };
            assert_loop_ban_status(&state, &task.id, status).await;
        }
        assert_eq!(gateway.approved_calls.load(Ordering::Relaxed), 1);
        assert_eq!(loop_ban_unblock_notification_id(&mut events).await, task.id);
    }

    #[tokio::test]
    async fn loop_ban_scheduled_early_unblock_pauses_without_blocking_and_continue_runs_now() {
        let gateway = Arc::new(LoopBanGateway::default());
        let (state, task) = seed_loop_ban(gateway.clone(), Duration::hours(22)).await;
        let mut events = state.ws.subscribe();

        assert!(state.run_due_loop_ban_task(&task.id).await.is_ok());
        let paused = assert_loop_ban_status(&state, &task.id, LoopBanStatus::Paused).await;
        assert_eq!(paused.last_error.as_deref(), Some(EXTERNAL_UNBLOCK_NOTICE));
        assert_eq!(paused.consecutive_failures, 0);
        assert_eq!(gateway.list_calls.load(Ordering::Relaxed), 1);
        assert_eq!(gateway.block_calls.load(Ordering::Relaxed), 0);
        assert_eq!(loop_ban_unblock_notification_id(&mut events).await, task.id);

        let resumed = state.run_loop_ban_task(&task.id).await.unwrap();
        assert_eq!(resumed.status, LoopBanStatus::Active);
        assert_eq!(resumed.executed_rounds, 2);
        assert_eq!(resumed.last_error, None);
        assert_eq!(gateway.list_calls.load(Ordering::Relaxed), 1);
        assert_eq!(gateway.block_calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn loop_ban_scheduled_after_expiry_blocks_without_list_lookup() {
        let gateway = Arc::new(LoopBanGateway::default());
        let (state, task) = seed_loop_ban(gateway.clone(), Duration::hours(25)).await;

        assert!(state.run_due_loop_ban_task(&task.id).await.is_ok());

        let saved = assert_loop_ban_status(&state, &task.id, LoopBanStatus::Active).await;
        assert_eq!(saved.executed_rounds, 2);
        assert_eq!(gateway.list_calls.load(Ordering::Relaxed), 0);
        assert_eq!(gateway.block_calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn loop_ban_failed_list_lookup_defers_without_blocking_or_counting_a_failure() {
        let gateway = Arc::new(LoopBanGateway {
            list_error: true,
            ..Default::default()
        });
        let (state, task) = seed_loop_ban(gateway.clone(), Duration::hours(22)).await;

        assert!(state.run_due_loop_ban_task(&task.id).await.is_ok());

        let saved = assert_loop_ban_status(&state, &task.id, LoopBanStatus::Active).await;
        assert_eq!(saved.next_run_at, saved.updated_at + Duration::minutes(15));
        assert_eq!(saved.last_run_at, task.last_run_at);
        assert_eq!(saved.consecutive_failures, 0);
        assert_eq!(gateway.block_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn loop_ban_already_banned_reschedules_at_real_expiry_plus_one_minute() {
        let block_time = (Utc::now() - Duration::hours(1)).timestamp();
        let gateway = Arc::new(LoopBanGateway {
            block_error: Some("该用户已被封禁，请勿重复封禁"),
            blocks: (0..21)
                .map(|index| BanListEntry {
                    user_id: if index == 20 { 0 } else { 201 + index },
                    user_name: String::new(),
                    nick_name: String::new(),
                    portrait: if index == 20 {
                        "tb.1.target?t=list".into()
                    } else {
                        String::new()
                    },
                    day: 3,
                    block_time,
                })
                .collect(),
            ..Default::default()
        });

        for hours_since_seal in [22, 25] {
            let (state, task) =
                seed_loop_ban(gateway.clone(), Duration::hours(hours_since_seal)).await;
            gateway.block_calls.store(0, Ordering::Relaxed);
            gateway.list_calls.store(0, Ordering::Relaxed);
            assert!(state.run_due_loop_ban_task(&task.id).await.is_ok());

            let saved = assert_loop_ban_status(&state, &task.id, LoopBanStatus::Active).await;
            assert_eq!(saved.next_run_at.timestamp(), block_time + 3 * 86_400 + 60);
            assert_eq!(saved.last_error.as_deref(), Some(EXACT_EXPIRY_NOTICE));
            assert_eq!(saved.consecutive_failures, 0);
            assert_eq!(saved.last_run_at, task.last_run_at);
            assert_eq!(saved.executed_rounds, 1);
            assert_eq!(gateway.list_calls.load(Ordering::Relaxed), 2);
            assert_eq!(gateway.block_calls.load(Ordering::Relaxed), 1);
        }
    }

    #[tokio::test]
    async fn loop_ban_already_banned_without_an_expiry_retries_in_thirty_minutes() {
        let gateway = Arc::new(LoopBanGateway {
            block_error: Some("该用户已被封禁，请勿重复封禁"),
            list_error: true,
            ..Default::default()
        });
        let (state, task) = seed_loop_ban(gateway.clone(), Duration::hours(25)).await;

        assert!(state.run_due_loop_ban_task(&task.id).await.is_ok());

        let saved = assert_loop_ban_status(&state, &task.id, LoopBanStatus::Active).await;
        assert_eq!(saved.next_run_at, saved.updated_at + Duration::minutes(30));
        assert_eq!(saved.consecutive_failures, 0);
        assert_eq!(gateway.block_calls.load(Ordering::Relaxed), 1);
    }
}
