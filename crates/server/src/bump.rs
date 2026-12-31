//! Round 8 合规低频「定时维护」后端执行器与不可绕过防滥用硬护栏。
//!
//! 硬护栏（创建 + PATCH + 执行前二次实核，一律 fail-closed）：
//! - 目标归属：仅允许本人发帖（`thread.author.portrait == acc.portrait`）或经 `forum_mod_auth(fid, Manager)`
//!   返回 `Confirmed` 的管辖吧帖子（且 `thread.fid == fid`）；
//! - 频率硬墙：`interval_hours >= 6`、单账号激活态 `<= 5` 条、单账号按北京时间（UTC+8）每日执行总次数
//!   （含失败尝试）`<= 5` 次、单帖至多 1 条维护任务；
//! - 独立写限流器：`BumpWriteLimiter` 按账号串行 + 最小间隔，绝不与封禁/删帖桶争抢；
//! - 正文防灌水校验：trimmed `5..=500` 字符、含有效中文或字母文字、拒绝与该任务最近 3 条已发正文归一化重复；
//! - 风控即停（零绕过）：验证码 / 风控 / 鉴权失效 → `HaltedRisk`；删帖 / 锁定 / 不存在 → `HaltedDeleted`；
//!   禁言 / 封禁 / 权限丧失 → `HaltedMuted`；连续其他错误 `>= 2` → `Paused`。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use tieba_prime_domain::{
    BawuRole, NotificationEventType, ThreadBumpLogEntry, ThreadBumpStatus, ThreadBumpTask, WsEvent,
};
use tieba_prime_engine::NotificationPayload;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::db::AccountWithSecrets;
use crate::automation_store::{
    THREAD_BUMP_DAILY_CAP, THREAD_BUMP_MAX_ACTIVE, THREAD_BUMP_MAX_MSG_CHARS,
    THREAD_BUMP_MIN_INTERVAL_HOURS, THREAD_BUMP_MIN_MSG_CHARS, bump_status_to_str,
    normalize_bump_message,
};
use crate::state::AppState;

const BUMP_LEASE_SECS: i64 = 120;
const BUMP_CONSECUTIVE_ERROR_PAUSE_THRESHOLD: u32 = 2;
const BUMP_MIN_ACCOUNT_GAP_MS: u64 = 1500;

type AccountBumpGate = Arc<Mutex<Option<Instant>>>;

/// 定时维护专用独立写限流器（按账号串行 + 最小间隔，与吧务封禁/删帖桶隔离）。
#[derive(Clone, Default)]
pub struct BumpWriteLimiter {
    gates: Arc<Mutex<HashMap<String, AccountBumpGate>>>,
    min_gap: Duration,
}

impl BumpWriteLimiter {
    pub fn new(min_gap: Duration) -> Self {
        Self {
            gates: Arc::new(Mutex::new(HashMap::new())),
            min_gap,
        }
    }

    pub fn standard() -> Self {
        Self::new(Duration::from_millis(BUMP_MIN_ACCOUNT_GAP_MS))
    }

    pub async fn acquire_slot(&self, account_id: &str) -> tokio::sync::OwnedMutexGuard<Option<Instant>> {
        let gate = {
            let mut map = self.gates.lock().await;
            map.entry(account_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(None)))
                .clone()
        };
        let mut guard = gate.lock_owned().await;
        if let Some(last) = *guard {
            let elapsed = last.elapsed();
            if elapsed < self.min_gap {
                tokio::time::sleep(self.min_gap - elapsed).await;
            }
        }
        *guard = Some(Instant::now());
        guard
    }
}

pub fn validate_bump_interval(interval_hours: u32) -> Result<u32, (u16, String)> {
    if interval_hours < THREAD_BUMP_MIN_INTERVAL_HOURS {
        return Err((
            400,
            format!("定时维护间隔不能低于 {THREAD_BUMP_MIN_INTERVAL_HOURS} 小时（推荐设为 24 小时）"),
        ));
    }
    Ok(interval_hours.min(24 * 30))
}

/// 校验维护正文列表（去空白后 5..=500 字符、含有效中文或字母文字、不与近期 3 条重复）。
pub fn validate_bump_messages(
    raw_messages: &[String],
    recent_norms: &[String],
) -> Result<Vec<String>, (u16, String)> {
    if raw_messages.is_empty() {
        return Err((400, "请至少填写 1 条定时维护内容".to_string()));
    }
    let mut cleaned = Vec::with_capacity(raw_messages.len());
    for (idx, item) in raw_messages.iter().enumerate() {
        let trimmed = item.trim();
        let char_len = trimmed.chars().count();
        if char_len < THREAD_BUMP_MIN_MSG_CHARS {
            return Err((
                400,
                format!(
                    "第 {} 条定时维护内容过短，请至少输入 {THREAD_BUMP_MIN_MSG_CHARS} 个字符",
                    idx + 1
                ),
            ));
        }
        if char_len > THREAD_BUMP_MAX_MSG_CHARS {
            return Err((
                400,
                format!(
                    "第 {} 条定时维护内容过长，最多支持 {THREAD_BUMP_MAX_MSG_CHARS} 个字符",
                    idx + 1
                ),
            ));
        }
        // 必须包含至少一个中文汉字或拉丁字母，拒绝纯空白/纯数字/纯标点符号
        let has_meaningful_text = trimmed.chars().any(|c| {
            c.is_alphabetic()
                || ('\u{4E00}'..='\u{9FFF}').contains(&c)
                || ('\u{3400}'..='\u{4DBF}').contains(&c)
        });
        if !has_meaningful_text {
            return Err((
                400,
                format!(
                    "第 {} 条定时维护内容需包含有效文字，不能为纯数字或纯符号",
                    idx + 1
                ),
            ));
        }
        let norm = normalize_bump_message(trimmed);
        if recent_norms.iter().any(|prev| prev == &norm) {
            return Err((
                400,
                format!(
                    "第 {} 条定时维护内容与近期已发送内容重复，请换一种表达",
                    idx + 1
                ),
            ));
        }
        cleaned.push(trimmed.to_string());
    }
    Ok(cleaned)
}

fn preview_text(s: &str) -> String {
    s.chars().take(120).collect()
}

fn is_manager_role(role: BawuRole) -> bool {
    matches!(role, BawuRole::Admin | BawuRole::Manager)
}

impl AppState {
    /// Fail-closed 核实定时维护目标归属：
    /// 仅允许两类：① `thread.author.portrait == acc.portrait`（本人发帖）；
    /// ② `forum_mod_auth(fid, BawuRole::Manager)` 返回 `Ok(ctx)` 且 `ctx.account.account.id == acc.account.id`
    ///    （确认是该账号本人管辖的贴吧，且 `thread.fid == fid`）。
    pub async fn verify_bump_target_ownership(
        &self,
        acc: &AccountWithSecrets,
        fid: i64,
        tid: i64,
    ) -> Result<(String, String), (u16, String)> {
        if fid <= 0 || tid <= 0 {
            return Err((400, "贴吧或帖子编号无效".to_string()));
        }
        let detail = self
            .tieba
            .get_posts(tid, 1, false, &acc.bduss)
            .await
            .map_err(|e| {
                if e.is_thread_deleted_or_locked() {
                    (404, "目标帖子已删除、锁定或不存在，无法执行定时维护".to_string())
                } else {
                    (
                        502,
                        format!("无法核实目标帖子归属（{e}），按安全策略拒绝执行"),
                    )
                }
            })?;
        // R8-P2-02: fail-closed —— 当上游未返回有效 fid（<= 0）时严禁跳过归属核实
        if detail.thread.fid <= 0 || detail.thread.fid != fid {
            return Err((403, "目标帖子不属于指定贴吧，已拒绝定时维护".to_string()));
        }
        let my_portrait = acc.account.portrait.trim();
        let thread_portrait = detail.thread.author.portrait.trim();
        let is_own_thread = !my_portrait.is_empty()
            && !thread_portrait.is_empty()
            && my_portrait.eq_ignore_ascii_case(thread_portrait);
        if is_own_thread {
            let fname = if !detail.thread.fname.trim().is_empty() {
                detail.thread.fname.clone()
            } else {
                self.store
                    .get_forum(fid)
                    .await
                    .ok()
                    .flatten()
                    .map(|f| f.fname)
                    .unwrap_or_default()
            };
            return Ok((fname, detail.thread.title));
        }

        // 非本人帖：必须经吧务权限实核 Confirmed，且管辖账号必须是当前执行账号本人
        match self.forum_mod_auth(fid, BawuRole::Manager).await {
            Ok(ctx)
                if is_manager_role(ctx.role)
                    && ctx.account.account.id == acc.account.id =>
            {
                let fname = if !detail.thread.fname.trim().is_empty() {
                    detail.thread.fname.clone()
                } else {
                    ctx.forum.fname
                };
                Ok((fname, detail.thread.title))
            }
            _ => Err((
                403,
                "仅支持为本人发帖或管辖贴吧内的帖子配置定时维护".to_string(),
            )),
        }
    }

    /// 推送定时维护停用通知并记录审计日志（零重试绕过）。
    async fn halt_thread_bump_task(
        &self,
        task: &mut ThreadBumpTask,
        status: ThreadBumpStatus,
        reason: &str,
        error_log: &str,
        content_preview: &str,
        content_norm: &str,
    ) -> ThreadBumpLogEntry {
        let now = Utc::now();
        task.status = status;
        task.next_run_at = None;
        task.last_run_at = Some(now);
        task.last_error = Some(reason.to_string());
        task.updated_at = now;
        let _ = self.store.update_thread_bump_task(task).await;
        let _ = self.store.release_thread_bump_lease(&task.id).await;

        let log = ThreadBumpLogEntry {
            id: Uuid::new_v4().to_string(),
            task_id: task.id.clone(),
            account_id: task.account_id.clone(),
            fid: task.fid,
            tid: task.tid,
            pid: None,
            content_preview: content_preview.to_string(),
            status: bump_status_to_str(status).to_string(),
            error: Some(error_log.to_string()),
            created_at: now,
        };
        let _ = self.store.insert_thread_bump_log(&log, content_norm).await;
        task.today_executed = self
            .store
            .count_thread_bump_attempts_today_cst(&task.account_id, now)
            .await
            .unwrap_or(task.today_executed.saturating_add(1));

        self.ws.publish(WsEvent::ThreadBumpUpdated(task.clone()));
        self.dispatch_notification(NotificationPayload {
            event_type: NotificationEventType::ThreadBumpHalted,
            fid: task.fid,
            fname: task.fname.clone(),
            title: format!("定时维护已暂停：{}", task.thread_title),
            body: reason.to_string(),
            deep_link: Some(serde_json::json!({ "fid": task.fid, "tid": task.tid })),
            review_item_id: None,
            created_at: now,
        })
        .await;
        self.record_audit(
            "scheduler",
            "thread_bump_halted",
            &format!("{}:{}", task.fname, task.tid),
            false,
            reason,
        )
        .await;
        log
    }

    /// 执行单条定时维护任务（带原子租约锁、二次归属实核、日上限、内容防重、独立写限流与风控即停）。
    pub async fn execute_thread_bump_task(
        &self,
        task_id: &str,
        force_now: bool,
    ) -> Result<ThreadBumpLogEntry, (u16, String)> {
        let now = Utc::now();
        let mut task = self
            .store
            .get_thread_bump_task(task_id)
            .await
            .map_err(|e| (500, format!("读取定时维护任务失败：{e}")))?
            .ok_or_else(|| (404, "未找到该定时维护任务".to_string()))?;

        if !force_now && task.status != ThreadBumpStatus::Active {
            return Err((409, "当前定时维护任务未处于运行中".to_string()));
        }
        if force_now && task.status == ThreadBumpStatus::Completed {
            return Err((409, "该定时维护任务已完成全部轮次，无法再次执行".to_string()));
        }
        if force_now && task.status == ThreadBumpStatus::HaltedDeleted {
            return Err((409, "目标帖子已删除或锁定，无法再次执行".to_string()));
        }
        if force_now && task.status == ThreadBumpStatus::HaltedRisk {
            return Err((409, "任务因安全验证或风控已停用，请核查账号状态后再恢复".to_string()));
        }
        if force_now && task.status == ThreadBumpStatus::HaltedMuted {
            return Err((409, "任务因禁言或权限变更已停用，请核查后再恢复".to_string()));
        }

        // 所有执行（含暂停/失败态立即执行）均无条件领取原子租约锁，防止并发双击重复发送
        let lease_until = now + chrono::Duration::seconds(BUMP_LEASE_SECS);
        let claimed = self
            .store
            .claim_thread_bump_lease(&task.id, now, lease_until, force_now)
            .await
            .map_err(|e| (500, format!("领取任务执行锁失败：{e}")))?;
        if !claimed {
            return Err((409, "该定时维护任务正在执行中，请稍候".to_string()));
        }

        // 强制 >= 6h 冷却校验（同时核对任务自身 last_run_at 与该帖历史日志，防连续双击与删建绕过）
        let min_cooldown = chrono::Duration::hours(i64::from(THREAD_BUMP_MIN_INTERVAL_HOURS));
        let latest_thread_attempt = self
            .store
            .latest_bump_attempt_for_thread(&task.account_id, task.fid, task.tid)
            .await
            .unwrap_or(None);
        let last_attempt = match (task.last_run_at, latest_thread_attempt) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        if let Some(last) = last_attempt
            && now - last < min_cooldown
        {
            // Wave 3C (R5-P2-4): 推进 next_run_at 到冷却结束时刻，避免 30s 调度器持续空转触发 429
            task.next_run_at = Some(last + min_cooldown);
            task.updated_at = now;
            let _ = self.store.update_thread_bump_task(&task).await;
            let _ = self.store.release_thread_bump_lease(&task.id).await;
            let wait_mins = (min_cooldown - (now - last)).num_minutes().max(1);
            return Err((
                429,
                format!(
                    "距离上次执行不足 {THREAD_BUMP_MIN_INTERVAL_HOURS} 小时冷却时间，请约 {wait_mins} 分钟后再试"
                ),
            ));
        }

        let result = self.run_thread_bump_inner(&mut task, now).await;
        let _ = self.store.release_thread_bump_lease(&task.id).await;
        result
    }

    /// 统一校验并更新定时维护任务（供 REST `PATCH /api/thread-bumps/{id}` 与 AI 工具 `update_thread_bump` 共用）。
    pub async fn update_thread_bump_task_checked(
        &self,
        id: &str,
        account_id: Option<&str>,
        interval_hours: Option<u32>,
        max_rounds: Option<Option<u32>>,
        messages: Option<&[String]>,
        status: Option<ThreadBumpStatus>,
    ) -> Result<ThreadBumpTask, (u16, String)> {
        let acc = if let Some(aid) = account_id.filter(|s| !s.trim().is_empty()) {
            self.store
                .get_account_with_secrets(aid)
                .await
                .map_err(|e| (500, format!("读取账号失败：{e}")))?
                .ok_or_else(|| (404, "未找到指定账号".to_string()))?
        } else {
            let accounts = self
                .store
                .list_accounts()
                .await
                .map_err(|e| (500, format!("读取账号列表失败：{e}")))?;
            let active = accounts
                .iter()
                .find(|a| a.is_default)
                .or_else(|| accounts.first())
                .ok_or_else(|| (400, "请先登录贴吧账号".to_string()))?;
            self.store
                .get_account_with_secrets(&active.id)
                .await
                .map_err(|e| (500, format!("读取账号凭据失败：{e}")))?
                .ok_or_else(|| (404, "当前账号信息已失效".to_string()))?
        };

        let mut task = self
            .store
            .get_thread_bump_task(id)
            .await
            .map_err(|e| (500, format!("读取定时维护计划失败：{e}")))?
            .ok_or_else(|| (404, "未找到该定时维护计划".to_string()))?;
        if task.account_id != acc.account.id {
            return Err((403, "无权操作其他账号的定时维护计划".to_string()));
        }

        if let Some(hours) = interval_hours {
            task.interval_hours = validate_bump_interval(hours)?;
        }
        if let Some(max_rounds_patch) = max_rounds {
            if let Some(r) = max_rounds_patch
                && r == 0
            {
                return Err((400, "执行轮次上限至少为 1".to_string()));
            }
            task.max_rounds = max_rounds_patch;
        }
        if let Some(raw_messages) = messages {
            let recent_norms = self
                .store
                .recent_bump_success_norms(&task.id, 3)
                .await
                .unwrap_or_default();
            let cleaned = validate_bump_messages(raw_messages, &recent_norms)?;
            task.messages = cleaned;
            task.next_msg_index = 0;
        }

        let now = Utc::now();
        let mut should_notify = false;
        if let Some(next_status) = status {
            match next_status {
                ThreadBumpStatus::Paused => {
                    task.status = ThreadBumpStatus::Paused;
                    task.next_run_at = None;
                }
                ThreadBumpStatus::Active => {
                    if task.status == ThreadBumpStatus::HaltedDeleted {
                        return Err((409, "目标帖子已删除或锁定，无法恢复定时维护".to_string()));
                    }
                    if task.max_rounds.is_some_and(|m| task.executed_rounds >= m) {
                        return Err((
                            409,
                            "任务已达到最大执行轮次上限，请先提高 max_rounds 再恢复".to_string(),
                        ));
                    }
                    if task.status != ThreadBumpStatus::Active {
                        let active_count = self
                            .store
                            .count_active_thread_bumps(&acc.account.id)
                            .await
                            .map_err(|e| (500, format!("校验启用数量失败：{e}")))?;
                        if active_count >= THREAD_BUMP_MAX_ACTIVE {
                            return Err((
                                409,
                                format!(
                                    "单账号最多同时启用 {THREAD_BUMP_MAX_ACTIVE} 条定时维护计划"
                                ),
                            ));
                        }
                        // 恢复前二次实核目标归属（fail-closed）
                        let (fname, title) = self
                            .verify_bump_target_ownership(&acc, task.fid, task.tid)
                            .await?;
                        task.fname = fname;
                        task.thread_title = title;
                    }
                    task.status = ThreadBumpStatus::Active;
                    task.last_error = None;
                    task.next_run_at =
                        Some(now + chrono::Duration::hours(i64::from(task.interval_hours)));
                    let _ = self.store.set_bump_consecutive_errors(&task.id, 0).await;
                    should_notify = true;
                }
                _ => {
                    return Err((400, "仅支持切换为运行中或已暂停状态".to_string()));
                }
            }
        } else if task.max_rounds.is_some_and(|m| task.executed_rounds >= m)
            && task.status != ThreadBumpStatus::HaltedDeleted
        {
            task.status = ThreadBumpStatus::Completed;
            task.next_run_at = None;
        } else if task.status == ThreadBumpStatus::Active && interval_hours.is_some() {
            task.next_run_at = Some(now + chrono::Duration::hours(i64::from(task.interval_hours)));
            should_notify = true;
        }

        task.updated_at = now;
        self.store
            .update_thread_bump_task(&task)
            .await
            .map_err(|e| (500, format!("保存定时维护计划失败：{e}")))?;
        task.today_executed = self
            .store
            .count_thread_bump_attempts_today_cst(&acc.account.id, now)
            .await
            .unwrap_or(0);
        self.ws.publish(WsEvent::ThreadBumpUpdated(task.clone()));
        if should_notify {
            self.thread_bump_notify.notify_one();
        }
        Ok(task)
    }

    async fn run_thread_bump_inner(
        &self,
        task: &mut ThreadBumpTask,
        now: chrono::DateTime<Utc>,
    ) -> Result<ThreadBumpLogEntry, (u16, String)> {
        // 1) 单账号每日执行总次数硬墙（北京时间 UTC+8，含失败尝试！）
        let today_count = self
            .store
            .count_thread_bump_attempts_today_cst(&task.account_id, now)
            .await
            .map_err(|e| (500, format!("校验每日执行上限失败：{e}")))?;
        if today_count >= THREAD_BUMP_DAILY_CAP {
            let next_run = now + chrono::Duration::hours(i64::from(task.interval_hours.max(THREAD_BUMP_MIN_INTERVAL_HOURS)));
            task.next_run_at = Some(next_run);
            task.last_error = Some(format!("已达今日定时维护上限（{THREAD_BUMP_DAILY_CAP} 次），将在冷却后顺延"));
            task.updated_at = now;
            let _ = self.store.update_thread_bump_task(task).await;
            self.ws.publish(WsEvent::ThreadBumpUpdated(task.clone()));
            return Err((
                429,
                format!("当前账号今日定时维护次数已达硬上限（{THREAD_BUMP_DAILY_CAP} 次，含失败尝试）"),
            ));
        }

        // 2) 拉取账号凭据（严格不进日志）
        let acc = match self.store.get_account_with_secrets(&task.account_id).await {
            Ok(Some(a)) => a,
            Ok(None) => {
                let log = self
                    .halt_thread_bump_task(
                        task,
                        ThreadBumpStatus::HaltedRisk,
                        "关联账号已不存在，定时维护已自动停用",
                        "账号不存在",
                        "",
                        "",
                    )
                    .await;
                return Ok(log);
            }
            Err(e) => return Err((500, format!("读取账号信息失败：{e}"))),
        };

        // 3) 执行前二次实核目标归属（fail-closed）
        if let Err((code, reason)) = self
            .verify_bump_target_ownership(&acc, task.fid, task.tid)
            .await
        {
            let status = if code == 404 {
                ThreadBumpStatus::HaltedDeleted
            } else if code == 403 {
                ThreadBumpStatus::HaltedMuted
            } else {
                ThreadBumpStatus::Paused
            };
            if status == ThreadBumpStatus::Paused {
                let errs = self.store.bump_consecutive_errors(&task.id).await.unwrap_or(0) + 1;
                let _ = self.store.set_bump_consecutive_errors(&task.id, errs).await;
                if errs < BUMP_CONSECUTIVE_ERROR_PAUSE_THRESHOLD {
                    let log = ThreadBumpLogEntry {
                        id: Uuid::new_v4().to_string(),
                        task_id: task.id.clone(),
                        account_id: task.account_id.clone(),
                        fid: task.fid,
                        tid: task.tid,
                        pid: None,
                        content_preview: String::new(),
                        status: "failed".to_string(),
                        error: Some(reason.clone()),
                        created_at: now,
                    };
                    let _ = self.store.insert_thread_bump_log(&log, "").await;
                    task.last_run_at = Some(now);
                    task.last_error = Some(reason);
                    task.next_run_at = Some(now + chrono::Duration::hours(i64::from(task.interval_hours)));
                    task.updated_at = now;
                    let _ = self.store.update_thread_bump_task(task).await;
                    task.today_executed = today_count.saturating_add(1);
                    self.ws.publish(WsEvent::ThreadBumpUpdated(task.clone()));
                    return Ok(log);
                }
            }
            let log = self
                .halt_thread_bump_task(task, status, &reason, &reason, "", "")
                .await;
            return Ok(log);
        }

        // 4) 轮换挑选下一条正文并校验近 3 条不重复
        if task.messages.is_empty() {
            let log = self
                .halt_thread_bump_task(
                    task,
                    ThreadBumpStatus::Paused,
                    "未配置有效维护内容，已暂停任务",
                    "正文列表为空",
                    "",
                    "",
                )
                .await;
            return Ok(log);
        }
        let recent_norms = self
            .store
            .recent_bump_success_norms(&task.id, 3)
            .await
            .unwrap_or_default();
        let mut chosen: Option<(usize, String, String)> = None;
        for offset in 0..task.messages.len() {
            let idx = ((task.next_msg_index as usize) + offset) % task.messages.len();
            let candidate = task.messages[idx].trim().to_string();
            let norm = normalize_bump_message(&candidate);
            if !recent_norms.iter().any(|p| p == &norm) {
                chosen = Some((idx, candidate, norm));
                break;
            }
        }
        let Some((chosen_idx, message, msg_norm)) = chosen else {
            let reason = "可选维护内容均与最近 3 条已发送内容重复，已暂停请补充新内容";
            let log = self
                .halt_thread_bump_task(task, ThreadBumpStatus::Paused, reason, reason, "", "")
                .await;
            return Ok(log);
        };
        let preview = preview_text(&message);

        // 5) 独立写限流器（按账号串行 + 最小间隔）
        let _slot = self.bump_write_limiter.acquire_slot(&task.account_id).await;

        let stoken = acc.stoken.as_deref().unwrap_or("");
        match self
            .tieba
            .reply_thread(task.fid, &task.fname, task.tid, &message, &acc.bduss, stoken)
            .await
        {
            Ok(pid) => {
                let _ = self.store.set_bump_consecutive_errors(&task.id, 0).await;
                let log = ThreadBumpLogEntry {
                    id: Uuid::new_v4().to_string(),
                    task_id: task.id.clone(),
                    account_id: task.account_id.clone(),
                    fid: task.fid,
                    tid: task.tid,
                    pid: Some(pid),
                    content_preview: preview,
                    status: "executed".to_string(),
                    error: None,
                    created_at: now,
                };
                let _ = self.store.insert_thread_bump_log(&log, &msg_norm).await;
                task.executed_rounds = task.executed_rounds.saturating_add(1);
                task.next_msg_index = ((chosen_idx + 1) % task.messages.len()) as u32;
                task.last_run_at = Some(now);
                task.last_error = None;
                task.updated_at = now;
                if let Some(max_r) = task.max_rounds
                    && task.executed_rounds >= max_r
                {
                    task.status = ThreadBumpStatus::Completed;
                    task.next_run_at = None;
                } else {
                    task.next_run_at = Some(
                        now + chrono::Duration::hours(i64::from(
                            task.interval_hours.max(THREAD_BUMP_MIN_INTERVAL_HOURS),
                        )),
                    );
                }
                let _ = self.store.update_thread_bump_task(task).await;
                task.today_executed = self
                    .store
                    .count_thread_bump_attempts_today_cst(&task.account_id, now)
                    .await
                    .unwrap_or(today_count.saturating_add(1));

                self.ws.publish(WsEvent::ThreadBumpUpdated(task.clone()));
                self.dispatch_notification(NotificationPayload {
                    event_type: NotificationEventType::ThreadBumpExecuted,
                    fid: task.fid,
                    fname: task.fname.clone(),
                    title: format!("已完成定时维护：{}", task.thread_title),
                    body: format!("{} 吧 · 已执行第 {} 轮", task.fname, task.executed_rounds),
                    deep_link: Some(serde_json::json!({ "fid": task.fid, "tid": task.tid })),
                    review_item_id: None,
                    created_at: now,
                })
                .await;
                self.record_audit(
                    "scheduler",
                    "thread_bump_executed",
                    &format!("{}:{}", task.fname, task.tid),
                    true,
                    &format!("第 {} 轮维护成功（回复编号 {pid}）", task.executed_rounds),
                )
                .await;
                Ok(log)
            }
            Err(err) => {
                let err_msg = err.to_string();
                if err.is_rate_limited_or_risk() || err.is_auth_expired() {
                    let reason = if err.is_auth_expired() {
                        "账号登录状态失效，定时维护已自动停用"
                    } else {
                        "贴吧返回安全验证或频繁限制，定时维护已立即停用"
                    };
                    let log = self
                        .halt_thread_bump_task(
                            task,
                            ThreadBumpStatus::HaltedRisk,
                            reason,
                            &err_msg,
                            &preview,
                            &msg_norm,
                        )
                        .await;
                    return Ok(log);
                }
                if err.is_thread_deleted_or_locked() {
                    let log = self
                        .halt_thread_bump_task(
                            task,
                            ThreadBumpStatus::HaltedDeleted,
                            "目标帖子已删除、锁定或不存在，定时维护已自动停用",
                            &err_msg,
                            &preview,
                            &msg_norm,
                        )
                        .await;
                    return Ok(log);
                }
                if err.is_muted_or_forbidden() {
                    let log = self
                        .halt_thread_bump_task(
                            task,
                            ThreadBumpStatus::HaltedMuted,
                            "账号被禁言、封禁或已失去权限，定时维护已自动停用",
                            &err_msg,
                            &preview,
                            &msg_norm,
                        )
                        .await;
                    return Ok(log);
                }
                // 其他错误：连续 >= 2 次自动暂停
                let errs = self.store.bump_consecutive_errors(&task.id).await.unwrap_or(0) + 1;
                let _ = self.store.set_bump_consecutive_errors(&task.id, errs).await;
                if errs >= BUMP_CONSECUTIVE_ERROR_PAUSE_THRESHOLD {
                    let reason = format!("连续执行失败 {errs} 次，定时维护已自动暂停：{err_msg}");
                    let log = self
                        .halt_thread_bump_task(
                            task,
                            ThreadBumpStatus::Paused,
                            &reason,
                            &err_msg,
                            &preview,
                            &msg_norm,
                        )
                        .await;
                    return Ok(log);
                }
                let log = ThreadBumpLogEntry {
                    id: Uuid::new_v4().to_string(),
                    task_id: task.id.clone(),
                    account_id: task.account_id.clone(),
                    fid: task.fid,
                    tid: task.tid,
                    pid: None,
                    content_preview: preview,
                    status: "failed".to_string(),
                    error: Some(err_msg.clone()),
                    created_at: now,
                };
                let _ = self.store.insert_thread_bump_log(&log, &msg_norm).await;
                task.last_run_at = Some(now);
                task.last_error = Some(err_msg);
                task.next_run_at = Some(now + chrono::Duration::hours(i64::from(task.interval_hours)));
                task.updated_at = now;
                let _ = self.store.update_thread_bump_task(task).await;
                task.today_executed = self
                    .store
                    .count_thread_bump_attempts_today_cst(&task.account_id, now)
                    .await
                    .unwrap_or(today_count.saturating_add(1));
                self.ws.publish(WsEvent::ThreadBumpUpdated(task.clone()));
                Ok(log)
            }
        }
    }

    /// 定时调度器入口：到期任务最多补跑 1 次，严格遵守原子租约、冷却与日上限。
    pub async fn dispatch_due_thread_bumps(&self) {
        let now = Utc::now();
        let Ok(due) = self.store.list_due_thread_bumps(now).await else {
            return;
        };
        for task in due {
            if let Err((code, msg)) = self.execute_thread_bump_task(&task.id, false).await
                && code != 409
                && code != 429
            {
                tracing::warn!(task_id = %task.id, code, reason = %msg, "定时维护任务调度未完成");
            }
        }
    }
}
