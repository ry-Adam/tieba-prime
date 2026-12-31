//! Round 7 核心运行设施：统一吧务权限护栏、5 分钟单次计划池、异步有界归档器、
//! 用户卡片短期缓存、CSV 公式注入中和、HTML 防脚本安全导出与文件名清洗。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use crate::db::AccountWithSecrets;
use tieba_prime_domain::{
    BatchPlanTarget, BawuRole, ContentSnapshot, Forum, ForumBlacklistEntry, OfficialNoticesPage,
    PrivateMessageContactsResponse, ThreadDetail, ThreadExportFormat, ThreadExportResult,
    UnfollowPreviewItem, UserCard, UserDossier, UserSearchResponse,
};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;

/// 服务端已核验的贴吧吧务上下文（`R7-PRE-01` 统一入口产出；故意不派生 Debug 防止误打凭据）。
#[derive(Clone)]
pub struct VerifiedForumModContext {
    pub forum: Forum,
    pub account: AccountWithSecrets,
    pub role: BawuRole,
}

impl VerifiedForumModContext {
    pub fn auth_tuple(&self) -> (&str, Option<&str>) {
        (
            self.account.bduss.as_str(),
            self.account.stoken.as_deref(),
        )
    }
}

/// 吧务角色等级数值（供最小角色校验：严格按权限递增，杜绝语音小编越权）。
pub fn role_rank(role: BawuRole) -> u8 {
    match role {
        BawuRole::None => 0,
        BawuRole::Assistant => 1,
        BawuRole::Manager => 2,
        BawuRole::Admin => 3,
    }
}

// -----------------------------------------------------------------------------
// 5 分钟单次消费批量动作计划池
// -----------------------------------------------------------------------------

pub const PLAN_TTL_SECS: i64 = 300;
pub const MAX_PENDING_PLANS: usize = 256;

#[derive(Debug, Clone)]
pub enum BatchPlanPayload {
    PurgeUser {
        fid: i64,
        fname: String,
        account_id: String,
        target_portrait: String,
        target_user_id: i64,
        items: Vec<BatchPlanTarget>,
    },
    BlacklistSync {
        source_fid: i64,
        account_id: String,
        targets: Vec<(i64, String, Vec<ForumBlacklistEntry>)>,
    },
    Unfollow {
        account_id: String,
        items: Vec<UnfollowPreviewItem>,
    },
    SelfClean {
        account_id: String,
        portrait: String,
        items: Vec<BatchPlanTarget>,
    },
}

#[derive(Debug, Clone)]
struct StoredPlan {
    expires_at: DateTime<Utc>,
    payload: BatchPlanPayload,
}

#[derive(Clone, Default)]
pub struct BatchPlanStore {
    inner: Arc<Mutex<HashMap<String, StoredPlan>>>,
}

impl BatchPlanStore {
    pub fn insert(&self, payload: BatchPlanPayload) -> (String, DateTime<Utc>) {
        let plan_id = Uuid::new_v4().to_string();
        let now = Utc::now();
        let expires_at = now + chrono::Duration::seconds(PLAN_TTL_SECS);
        if let Ok(mut map) = self.inner.lock() {
            map.retain(|_, p| p.expires_at > now);
            if map.len() >= MAX_PENDING_PLANS
                && let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, p)| p.expires_at)
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
            map.insert(
                plan_id.clone(),
                StoredPlan {
                    expires_at,
                    payload,
                },
            );
        }
        (plan_id, expires_at)
    }

    /// 原子消费一个计划：过期或不存在一律返回 None（防重放与双执行）。
    pub fn consume(&self, plan_id: &str) -> Option<BatchPlanPayload> {
        let now = Utc::now();
        let mut map = self.inner.lock().ok()?;
        let stored = map.remove(plan_id)?;
        if stored.expires_at <= now {
            return None;
        }
        Some(stored.payload)
    }

    /// 清除与指定账号关联的所有待执行计划（删除账号时调用）。
    pub fn invalidate_account(&self, account_id: &str) {
        if let Ok(mut map) = self.inner.lock() {
            map.retain(|_, stored| match &stored.payload {
                BatchPlanPayload::PurgeUser { account_id: id, .. }
                | BatchPlanPayload::BlacklistSync { account_id: id, .. }
                | BatchPlanPayload::Unfollow { account_id: id, .. }
                | BatchPlanPayload::SelfClean { account_id: id, .. } => id != account_id,
            });
        }
    }
}

// -----------------------------------------------------------------------------
// 后台异步有界归档通道
// -----------------------------------------------------------------------------

pub const ARCHIVE_CHANNEL_CAPACITY: usize = 256;

pub struct ArchiveSyncStateUpdate {
    pub tid: i64,
    pub fid: i64,
    pub fname: String,
    pub title: String,
    pub author_name: String,
    pub max_floor: i64,
    pub last_page: u32,
    pub synced_at: DateTime<Utc>,
}

enum ArchiveJob {
    Archive {
        items: Vec<(ContentSnapshot, i64, String)>,
        sync_state: Option<ArchiveSyncStateUpdate>,
    },
    Flush(tokio::sync::oneshot::Sender<()>),
}

#[derive(Clone)]
pub struct ArchiveQueue {
    tx: mpsc::Sender<ArchiveJob>,
}

impl ArchiveQueue {
    pub fn spawn(store: crate::db::Store) -> (Self, tokio::task::JoinHandle<()>) {
        let (tx, mut rx) = mpsc::channel::<ArchiveJob>(ARCHIVE_CHANNEL_CAPACITY);
        let handle = tokio::spawn(async move {
            while let Some(job) = rx.recv().await {
                match job {
                    ArchiveJob::Archive { items, sync_state } => {
                        let mut succeeded = 0usize;
                        for (snap, create_time, ip_location) in items {
                            match store.archive_post(&snap, create_time, &ip_location).await {
                                Ok(()) => succeeded += 1,
                                Err(err) => {
                                    tracing::debug!("异步归档快照写入跳过：{err}");
                                }
                            }
                        }
                        // P1-23: 先落库完整帖子与楼层记录并确认成功，再更新 sync_state，杜绝 post_count === 0 竞态
                        if succeeded > 0
                            && let Some(meta) = sync_state
                            && let Err(err) = store
                                .upsert_archive_sync_state(
                                    meta.tid,
                                    meta.fid,
                                    &meta.fname,
                                    &meta.title,
                                    &meta.author_name,
                                    meta.max_floor,
                                    meta.last_page,
                                    meta.synced_at,
                                )
                                .await
                        {
                            tracing::debug!("更新归档同步状态失败：{err}");
                        }
                    }
                    ArchiveJob::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        (Self { tx }, handle)
    }

    /// 非阻塞入队；满载时安静丢弃低优先级快照，绝不阻塞读接口或产生反压。
    pub fn try_enqueue(&self, items: Vec<(ContentSnapshot, i64, String)>) {
        self.try_enqueue_with_sync(items, None);
    }

    /// 非阻塞入队归档快照及其关联的 `archive_sync_state`，确保先落盘楼层再推进同步水位。
    pub fn try_enqueue_with_sync(
        &self,
        items: Vec<(ContentSnapshot, i64, String)>,
        sync_state: Option<ArchiveSyncStateUpdate>,
    ) {
        if items.is_empty() {
            return;
        }
        let _ = self.tx.try_send(ArchiveJob::Archive { items, sync_state });
    }

    /// 停机时发送排空屏障，等待此前已入队的全部归档任务写完。
    pub async fn drain(&self) {
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        if self.tx.send(ArchiveJob::Flush(done_tx)).await.is_ok() {
            let _ = done_rx.await;
        }
    }
}

/// 通用按 Key 互斥的 RAII in-flight 守卫（Drop 时自动释放，异常/提前返回也不会永久锁死）。
#[derive(Clone, Default)]
pub struct InFlightSet<K>
where
    K: Eq + std::hash::Hash + Clone + Send + Sync + 'static,
{
    keys: Arc<Mutex<HashSet<K>>>,
}

impl<K> InFlightSet<K>
where
    K: Eq + std::hash::Hash + Clone + Send + Sync + 'static,
{
    pub fn try_acquire(&self, key: K) -> Option<InFlightKeyGuard<K>> {
        let mut guard = self.keys.lock().unwrap_or_else(|e| e.into_inner());
        if guard.insert(key.clone()) {
            Some(InFlightKeyGuard {
                keys: Arc::clone(&self.keys),
                key,
            })
        } else {
            None
        }
    }
}

pub struct InFlightKeyGuard<K>
where
    K: Eq + std::hash::Hash + Clone + Send + Sync + 'static,
{
    keys: Arc<Mutex<HashSet<K>>>,
    key: K,
}

impl<K> Drop for InFlightKeyGuard<K>
where
    K: Eq + std::hash::Hash + Clone + Send + Sync + 'static,
{
    fn drop(&mut self) {
        let mut guard = self.keys.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&self.key);
    }
}

// -----------------------------------------------------------------------------
// 用户卡片短期缓存（30s TTL，按账号维度隔离）
// -----------------------------------------------------------------------------

pub const USER_CARD_TTL: Duration = Duration::from_secs(30);
pub const USER_CARD_MAX_ENTRIES: usize = 256;

#[derive(Clone, Default)]
pub struct UserCardCache {
    inner: Arc<Mutex<HashMap<String, (UserCard, Instant)>>>,
}

impl UserCardCache {
    pub fn get(&self, key: &str) -> Option<UserCard> {
        let mut map = self.inner.lock().ok()?;
        let now = Instant::now();
        if let Some((card, exp)) = map.get(key) {
            if *exp > now {
                return Some(card.clone());
            }
            map.remove(key);
        }
        None
    }

    pub fn insert(&self, key: String, card: UserCard) {
        if let Ok(mut map) = self.inner.lock() {
            let now = Instant::now();
            if map.len() >= USER_CARD_MAX_ENTRIES && !map.contains_key(&key) {
                map.retain(|_, (_, exp)| *exp > now);
                if map.len() >= USER_CARD_MAX_ENTRIES
                    && let Some(oldest) = map.iter().min_by_key(|(_, (_, exp))| *exp).map(|(k, _)| k.clone())
                {
                    map.remove(&oldest);
                }
            }
            map.insert(key, (card, now + USER_CARD_TTL));
        }
    }

    pub fn invalidate_user(&self, portrait: &str, user_id: Option<i64>) {
        let p = portrait.trim().to_lowercase();
        let uid_s = user_id.filter(|id| *id > 0).map(|id| id.to_string());
        if p.is_empty() && uid_s.is_none() {
            return;
        }
        if let Ok(mut map) = self.inner.lock() {
            map.retain(|k, (card, _)| {
                let match_p = !p.is_empty()
                    && (card.portrait.to_lowercase() == p || k.ends_with(&format!(":{p}")));
                let match_u = uid_s.as_deref().is_some_and(|id| {
                    (card.user_id > 0 && card.user_id.to_string() == id)
                        || k.ends_with(&format!(":{id}"))
                });
                !(match_p || match_u)
            });
        }
    }

    pub fn clear(&self) {
        if let Ok(mut map) = self.inner.lock() {
            map.clear();
        }
    }
}

/// 官方通知（`GET /api/messages/official`）按账号隔离的 60 秒 TTL 进程内缓存。
/// 支持标记已读时就地更新未读计数，避免下次打开消息页重新走 IM WebSocket 握手。
#[derive(Clone)]
pub struct OfficialNoticesCache {
    inner: Arc<Mutex<HashMap<String, (Instant, OfficialNoticesPage)>>>,
    ttl: Duration,
    max_entries: usize,
}

impl Default for OfficialNoticesCache {
    fn default() -> Self {
        Self::new(Duration::from_secs(60), 64)
    }
}

impl OfficialNoticesCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            ttl,
            max_entries: max_entries.max(8),
        }
    }

    pub fn get(&self, account_id: &str) -> Option<OfficialNoticesPage> {
        let now = Instant::now();
        let mut map = self.inner.lock().ok()?;
        if let Some((at, page)) = map.get(account_id) {
            if now.saturating_duration_since(*at) <= self.ttl {
                return Some(page.clone());
            }
            map.remove(account_id);
        }
        None
    }

    pub fn put(&self, account_id: String, page: OfficialNoticesPage) {
        let now = Instant::now();
        if let Ok(mut map) = self.inner.lock() {
            map.retain(|_, (at, _)| now.saturating_duration_since(*at) <= self.ttl);
            if map.len() >= self.max_entries && !map.contains_key(&account_id)
                && let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
            map.insert(account_id, (now, page));
        }
    }

    pub fn invalidate_account(&self, account_id: &str) {
        if let Ok(mut map) = self.inner.lock() {
            map.remove(account_id);
        }
    }

    /// 同步清理该账号对应分组的未读标记并返回更新后的页面（未命中返回 `None`）。
    pub fn mark_read(&self, account_id: &str, category: Option<&str>) -> Option<OfficialNoticesPage> {
        let now = Instant::now();
        let norm_cat = category.map(|s| s.trim().to_ascii_lowercase());
        let mut map = self.inner.lock().ok()?;
        let (at, page) = map.get_mut(account_id)?;
        if now.saturating_duration_since(*at) > self.ttl {
            map.remove(account_id);
            return None;
        }
        let match_all = norm_cat
            .as_deref()
            .is_none_or(|c| c.is_empty() || c == "all");
        for item in &mut page.items {
            if match_all
                || norm_cat
                    .as_deref()
                    .is_some_and(|c| item.category.eq_ignore_ascii_case(c))
            {
                item.unread = false;
            }
        }
        page.unread_bazhu = page
            .items
            .iter()
            .filter(|i| i.unread && i.category == "bazhu")
            .count() as u32;
        page.unread_broadcast = page
            .items
            .iter()
            .filter(|i| i.unread && i.category == "broadcast")
            .count() as u32;
        page.unread_station = page
            .items
            .iter()
            .filter(|i| i.unread && i.category == "station")
            .count() as u32;
        page.unread_system = page
            .items
            .iter()
            .filter(|i| i.unread && i.category == "system")
            .count() as u32;
        Some(page.clone())
    }

    pub fn clear(&self) {
        if let Ok(mut map) = self.inner.lock() {
            map.clear();
        }
    }
}

/// 用户搜索（`GET /api/users/search`）按规范化关键词 + 账号隔离的 60 秒 TTL 进程内缓存。
#[derive(Clone)]
pub struct UserSearchCache {
    inner: Arc<Mutex<HashMap<String, (Instant, UserSearchResponse)>>>,
    ttl: Duration,
    max_entries: usize,
}

impl Default for UserSearchCache {
    fn default() -> Self {
        Self::new(Duration::from_secs(60), 256)
    }
}

impl UserSearchCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            ttl,
            max_entries: max_entries.max(16),
        }
    }

    pub fn get(&self, key: &str) -> Option<UserSearchResponse> {
        let now = Instant::now();
        let mut map = self.inner.lock().ok()?;
        if let Some((at, res)) = map.get(key) {
            if now.saturating_duration_since(*at) <= self.ttl {
                return Some(res.clone());
            }
            map.remove(key);
        }
        None
    }

    pub fn put(&self, key: String, res: UserSearchResponse) {
        let now = Instant::now();
        if let Ok(mut map) = self.inner.lock() {
            map.retain(|_, (at, _)| now.saturating_duration_since(*at) <= self.ttl);
            if map.len() >= self.max_entries && !map.contains_key(&key)
                && let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
            map.insert(key, (now, res));
        }
    }

    pub fn clear(&self) {
        if let Ok(mut map) = self.inner.lock() {
            map.clear();
        }
    }
}

/// 私信联系人列表（`GET /api/messages/private/contacts`）按账号与偏移隔离的 30 秒 TTL 缓存。
#[derive(Clone)]
pub struct PrivateContactsCache {
    inner: Arc<Mutex<HashMap<String, (Instant, PrivateMessageContactsResponse)>>>,
    ttl: Duration,
    max_entries: usize,
}

impl Default for PrivateContactsCache {
    fn default() -> Self {
        Self::new(Duration::from_secs(30), 64)
    }
}

impl PrivateContactsCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            ttl,
            max_entries: max_entries.max(8),
        }
    }

    pub fn get(&self, key: &str) -> Option<PrivateMessageContactsResponse> {
        let now = Instant::now();
        let mut map = self.inner.lock().ok()?;
        if let Some((at, res)) = map.get(key) {
            if now.saturating_duration_since(*at) <= self.ttl {
                return Some(res.clone());
            }
            map.remove(key);
        }
        None
    }

    pub fn put(&self, key: String, res: PrivateMessageContactsResponse) {
        let now = Instant::now();
        if let Ok(mut map) = self.inner.lock() {
            map.retain(|_, (at, _)| now.saturating_duration_since(*at) <= self.ttl);
            if map.len() >= self.max_entries
                && !map.contains_key(&key)
                && let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
            map.insert(key, (now, res));
        }
    }

    pub fn invalidate_account(&self, account_id: &str) {
        let prefix = format!("{account_id}:");
        if let Ok(mut map) = self.inner.lock() {
            map.retain(|k, _| !k.starts_with(&prefix));
        }
    }

    pub fn clear(&self) {
        if let Ok(mut map) = self.inner.lock() {
            map.clear();
        }
    }
}

type DossierFlightResult = Result<UserDossier, String>;

#[derive(Default)]
struct UserDossierCacheInner {
    entries: HashMap<String, (Instant, UserDossier)>,
    inflight: HashMap<String, watch::Sender<Option<DossierFlightResult>>>,
}

/// 查成分档案（`GET /api/users/:id/dossier`）60 秒 TTL + 并发单飞（singleflight）去重缓存。
#[derive(Clone)]
pub struct UserDossierCache {
    inner: Arc<Mutex<UserDossierCacheInner>>,
    ttl: Duration,
    max_entries: usize,
}

impl Default for UserDossierCache {
    fn default() -> Self {
        Self::new(Duration::from_secs(60), 128)
    }
}

impl UserDossierCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(UserDossierCacheInner::default())),
            ttl,
            max_entries: max_entries.max(16),
        }
    }

    pub fn get(&self, key: &str) -> Option<UserDossier> {
        let now = Instant::now();
        let mut guard = self.inner.lock().ok()?;
        if let Some((at, dossier)) = guard.entries.get(key) {
            if now.saturating_duration_since(*at) <= self.ttl {
                return Some(dossier.clone());
            }
            guard.entries.remove(key);
        }
        None
    }

    pub fn put(&self, key: String, dossier: UserDossier) {
        let now = Instant::now();
        if let Ok(mut guard) = self.inner.lock() {
            guard
                .entries
                .retain(|_, (at, _)| now.saturating_duration_since(*at) <= self.ttl);
            if guard.entries.len() >= self.max_entries && !guard.entries.contains_key(&key)
                && let Some(oldest) = guard
                    .entries
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
            {
                guard.entries.remove(&oldest);
            }
            guard.entries.insert(key, (now, dossier));
        }
    }

    pub async fn get_or_try_build<F, Fut>(
        &self,
        key: String,
        builder: F,
    ) -> anyhow::Result<UserDossier>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = anyhow::Result<UserDossier>>,
    {
        loop {
            let role = {
                let now = Instant::now();
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((at, dossier)) = guard.entries.get(&key) {
                    if now.saturating_duration_since(*at) <= self.ttl {
                        return Ok(dossier.clone());
                    }
                    guard.entries.remove(&key);
                }
                if let Some(tx) = guard.inflight.get(&key) {
                    Err(tx.subscribe())
                } else {
                    let (tx, _rx) = watch::channel(None);
                    guard.inflight.insert(key.clone(), tx.clone());
                    Ok(tx)
                }
            };

            match role {
                Ok(tx) => {
                    struct Cleanup<'a> {
                        cache: &'a UserDossierCache,
                        key: String,
                        armed: bool,
                    }
                    impl Drop for Cleanup<'_> {
                        fn drop(&mut self) {
                            if self.armed
                                && let Ok(mut guard) = self.cache.inner.lock()
                            {
                                guard.inflight.remove(&self.key);
                            }
                        }
                    }
                    let mut cleanup = Cleanup {
                        cache: self,
                        key: key.clone(),
                        armed: true,
                    };
                    let res = builder().await;
                    let shared = match &res {
                        Ok(dossier) => {
                            self.put(key.clone(), dossier.clone());
                            Ok(dossier.clone())
                        }
                        Err(err) => Err(err.to_string()),
                    };
                    if let Ok(mut guard) = self.inner.lock() {
                        guard.inflight.remove(&key);
                    }
                    cleanup.armed = false;
                    let _ = tx.send(Some(shared));
                    return res;
                }
                Err(mut rx) => {
                    loop {
                        if let Some(done) = rx.borrow().clone() {
                            return done.map_err(|msg| anyhow::anyhow!(msg));
                        }
                        if rx.changed().await.is_err() {
                            break;
                        }
                    }
                }
            }
        }
    }

    pub fn invalidate_user(&self, portrait_or_id: &str) {
        let needle = portrait_or_id.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.inner.lock() {
            guard.entries.retain(|k, (_, d)| {
                !k.to_ascii_lowercase().contains(&needle)
                    && !d.card.portrait.eq_ignore_ascii_case(&needle)
            });
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.entries.clear();
            guard.inflight.clear();
        }
    }
}

// -----------------------------------------------------------------------------
// 账号级同步单飞锁
// -----------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct SyncInFlight {
    active: Arc<Mutex<HashSet<String>>>,
}

pub struct SyncInFlightGuard {
    active: Arc<Mutex<HashSet<String>>>,
    key: String,
}

impl Drop for SyncInFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.active.lock() {
            set.remove(&self.key);
        }
    }
}

impl SyncInFlight {
    pub fn try_acquire(&self, key: &str) -> Option<SyncInFlightGuard> {
        let mut set = self.active.lock().ok()?;
        if set.insert(key.to_string()) {
            Some(SyncInFlightGuard {
                active: self.active.clone(),
                key: key.to_string(),
            })
        } else {
            None
        }
    }

    pub fn is_idle(&self, key: &str) -> bool {
        self.active
            .lock()
            .map(|set| !set.contains(key))
            .unwrap_or(true)
    }
}

// -----------------------------------------------------------------------------
// CSV 公式注入中和（UTF-8 BOM + RFC 4180）
// -----------------------------------------------------------------------------

pub fn escape_csv_cell(raw: &str) -> String {
    let leading_dangerous = raw
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r' | '\n'));
    let trimmed_dangerous = raw
        .trim_start()
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r' | '\n'));
    let guarded = if leading_dangerous || trimmed_dangerous {
        format!("'{raw}")
    } else {
        raw.to_string()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

pub fn render_bawu_stats_csv(stats: &tieba_prime_domain::BawuStatsResponse) -> String {
    let mut out = String::from("\u{feff}");
    out.push_str("操作者,删帖数,封禁数,恢复数,加精置顶数,其他操作,总操作数\r\n");
    for op in &stats.operators {
        let line = [
            escape_csv_cell(&op.operator),
            op.post_deletes.to_string(),
            op.user_bans.to_string(),
            op.recovers.to_string(),
            op.goods_and_tops.to_string(),
            op.other_actions.to_string(),
            op.total_actions.to_string(),
        ]
        .join(",");
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out
}

// -----------------------------------------------------------------------------
// 导出文件名严格清洗（防路径穿越与 Windows 保留设备名）
// -----------------------------------------------------------------------------

pub fn sanitize_export_filename(title: &str, tid: i64, ext: &str) -> String {
    let mut cleaned: String = title
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(60)
        .collect();
    cleaned = cleaned
        .replace("..", "_")
        .trim()
        .trim_matches(|c| c == '.' || c == '_' || c == ' ')
        .to_string();
    if cleaned.is_empty() {
        cleaned = format!("tieba-thread-{tid}");
    }
    let upper = cleaned.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or(&upper);
    let is_win_reserved = matches!(
        stem,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_win_reserved {
        cleaned = format!("thread-{tid}-{cleaned}");
    }
    format!("{cleaned}.{ext}")
}

// -----------------------------------------------------------------------------
// HTML 实体转义与安全离线存档渲染
// -----------------------------------------------------------------------------

pub fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub const ARCHIVE_HTML_CSP: &str = "default-src 'none'; img-src https: http: data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none';";

pub fn render_thread_export(
    detail: &ThreadDetail,
    format: ThreadExportFormat,
    inlined_map: &HashMap<String, String>,
    pages_fetched: u32,
    inlined_images: u32,
    degraded_images: u32,
    warnings: Vec<String>,
) -> ThreadExportResult {
    let tid = detail.thread.tid;
    let title = &detail.thread.title;
    let (ext, content_type, content) = match format {
        ThreadExportFormat::Markdown => {
            let mut md = format!(
                "# {}\n\n> 贴吧：{}吧 · 帖号：{} · 楼主：{}\n\n",
                title, detail.thread.fname, tid, detail.thread.author.nick_name
            );
            for post in &detail.posts {
                md.push_str(&format!(
                    "## {} 楼 · {}\n\n{}\n\n",
                    post.floor, post.author.nick_name, post.content
                ));
                for m in &post.images {
                    let src = inlined_map.get(&m.origin_url).unwrap_or(&m.origin_url);
                    if src.starts_with("data:image/") {
                        md.push_str(&format!("![图片]({src})\n\n"));
                    } else if src.starts_with("https://") || src.starts_with("http://") {
                        let safe_md_url = src
                            .replace('(', "%28")
                            .replace(')', "%29")
                            .replace(' ', "%20")
                            .replace(['\n', '\r'], "");
                        md.push_str(&format!("![图片]({safe_md_url})\n\n"));
                    } else {
                        md.push_str("（已过滤不安全的图片链接）\n\n");
                    }
                }
                for c in &post.comments {
                    md.push_str(&format!("> **{}**：{}\n\n", c.author.nick_name, c.content));
                }
            }
            ("md", "text/markdown; charset=utf-8", md)
        }
        ThreadExportFormat::Html => {
            let mut body = String::from(
                "<!DOCTYPE html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\">",
            );
            body.push_str(&format!(
                "<meta http-equiv=\"Content-Security-Policy\" content=\"{ARCHIVE_HTML_CSP}\">"
            ));
            body.push_str(&format!("<title>{}</title>", escape_html(title)));
            body.push_str("<style>body{font-family:system-ui,-apple-system,sans-serif;max-width:860px;margin:2rem auto;padding:0 1rem;color:#1f2328;line-height:1.65;}article{border:1px solid #e5e7eb;border-radius:10px;padding:1rem;margin:1rem 0;}header{color:#6b7280;font-size:.9rem;margin-bottom:.5rem;}blockquote{border-left:3px solid #d1d5db;margin:.5rem 0;padding:.25rem .75rem;color:#374151;background:#f9fafb;}img{max-width:100%;border-radius:8px;margin-top:.5rem;}</style></head><body>");
            body.push_str(&format!("<h1>{}</h1>", escape_html(title)));
            body.push_str(&format!(
                "<p>{}吧 · 帖号 {} · 楼主 {}</p>",
                escape_html(&detail.thread.fname),
                tid,
                escape_html(&detail.thread.author.nick_name)
            ));
            for post in &detail.posts {
                body.push_str("<article>");
                body.push_str(&format!(
                    "<header>{} 楼 · {}</header>",
                    post.floor,
                    escape_html(&post.author.nick_name)
                ));
                body.push_str(&format!("<p>{}</p>", escape_html(&post.content)));
                for m in &post.images {
                    let raw_src = inlined_map.get(&m.origin_url).unwrap_or(&m.origin_url);
                    let safe_src = if raw_src.starts_with("data:image/")
                        || raw_src.starts_with("https://")
                        || raw_src.starts_with("http://")
                    {
                        escape_html(raw_src)
                    } else {
                        String::new()
                    };
                    if !safe_src.is_empty() {
                        body.push_str(&format!("<img src=\"{safe_src}\" alt=\"图片\" loading=\"lazy\">"));
                    }
                }
                for c in &post.comments {
                    body.push_str(&format!(
                        "<blockquote><strong>{}</strong>：{}</blockquote>",
                        escape_html(&c.author.nick_name),
                        escape_html(&c.content)
                    ));
                }
                body.push_str("</article>");
            }
            body.push_str("</body></html>");
            ("html", "text/html; charset=utf-8", body)
        }
        ThreadExportFormat::Json => {
            let content = serde_json::to_string_pretty(detail).unwrap_or_else(|_| "{}".to_string());
            ("json", "application/json; charset=utf-8", content)
        }
    };
    ThreadExportResult {
        tid,
        title: title.clone(),
        format,
        filename: sanitize_export_filename(title, tid, ext),
        content_type: content_type.to_string(),
        content,
        pages_fetched,
        posts_count: detail.posts.len() as u32,
        inlined_images,
        degraded_images,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tieba_prime_domain::{AuthorBrief, DisplayMode, PostItem, ThreadSummary};

    fn test_author(nick: &str) -> AuthorBrief {
        AuthorBrief {
            user_id: 1,
            user_name: "a".into(),
            nick_name: nick.into(),
            portrait: "tb.1.x".into(),
            avatar_url: String::new(),
            level: 1,
            is_bawu: false,
            ip_location: String::new(),
            tieba_uid: 0,
            local_note: None,
        }
    }

    #[test]
    fn csv_neutralizes_formula_injection_and_adds_bom() {
        assert_eq!(escape_csv_cell("=cmd|' /C calc'!A0"), "'=cmd|' /C calc'!A0");
        assert_eq!(escape_csv_cell("+1+1"), "'+1+1");
        assert_eq!(escape_csv_cell("-2+3"), "'-2+3");
        assert_eq!(escape_csv_cell("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(escape_csv_cell("正常\"昵称,吧务"), "\"正常\"\"昵称,吧务\"");
        let stats = tieba_prime_domain::BawuStatsResponse {
            fid: 1,
            fname: "测试吧".into(),
            sample_pages: 1,
            total_post_logs: 1,
            total_user_logs: 0,
            operators: vec![tieba_prime_domain::BawuOperatorStat {
                operator: "=HYPERLINK(\"http://evil\")".into(),
                post_deletes: 1,
                user_bans: 0,
                recovers: 0,
                goods_and_tops: 0,
                other_actions: 0,
                total_actions: 1,
            }],
            generated_at: Utc::now(),
        };
        let csv = render_bawu_stats_csv(&stats);
        assert!(csv.starts_with('\u{feff}'));
        assert!(csv.contains("\"'=HYPERLINK(\"\"http://evil\"\")\""));
    }

    #[test]
    fn html_export_escapes_xss_and_sets_csp() {
        let detail = ThreadDetail {
            thread: ThreadSummary {
                tid: 99,
                fid: 1,
                fname: "测试".into(),
                title: "<script>alert(1)</script>".into(),
                snippet: String::new(),
                author: test_author("<b>evil</b>"),
                reply_num: 1,
                view_num: 1,
                agree_num: 0,
                is_top: false,
                is_good: false,
                is_ad: false,
                create_time: 0,
                last_time: 0,
                images: Vec::new(),
                badges: Vec::new(),
                display_mode: DisplayMode::Normal,
            },
            posts: vec![PostItem {
                pid: 1,
                tid: 99,
                fid: 1,
                floor: 1,
                author: test_author("x"),
                content: "<img src=x onerror=alert(1)>".into(),
                create_time: 0,
                agree_num: 0,
                images: Vec::new(),
                videos: Vec::new(),
                sub_comment_num: 0,
                comments: Vec::new(),
                is_thread_author: true,
                badges: Vec::new(),
                display_mode: DisplayMode::Normal,
            }],
            video: None,
            page: 1,
            total_pages: 1,
            has_more: false,
        };
        let res = render_thread_export(
            &detail,
            ThreadExportFormat::Html,
            &HashMap::new(),
            1,
            0,
            0,
            Vec::new(),
        );
        assert!(res.content.contains("Content-Security-Policy"));
        assert!(!res.content.contains("<script>"));
        assert!(!res.content.contains("<img src=x onerror="));
        assert!(res.content.contains("&lt;script&gt;"));
    }

    #[test]
    fn sanitize_filename_blocks_traversal_and_reserved_names() {
        assert_eq!(sanitize_export_filename("../../etc/passwd", 12, "html"), "etcpasswd.html");
        assert_eq!(sanitize_export_filename("CON", 12, "md"), "thread-12-CON.md");
        assert_eq!(sanitize_export_filename("NUL.txt", 34, "json"), "thread-34-NUL.txt.json");
        assert_eq!(sanitize_export_filename("...", 56, "md"), "tieba-thread-56.md");
    }

    #[test]
    fn batch_plan_is_single_use() {
        let store = BatchPlanStore::default();
        let (plan_id, _) = store.insert(BatchPlanPayload::Unfollow {
            account_id: "acc1".into(),
            items: Vec::new(),
        });
        assert!(store.consume(&plan_id).is_some());
        assert!(store.consume(&plan_id).is_none());
    }

    #[test]
    fn csv_guards_leading_newline_and_whitespace_formulas() {
        assert_eq!(escape_csv_cell("\n=1+1"), "\"'\n=1+1\"");
        assert_eq!(escape_csv_cell("  =CMD|'/C calc'!A0"), "'  =CMD|'/C calc'!A0");
        assert_eq!(escape_csv_cell(" \t+SUM(A1:A2)"), "' \t+SUM(A1:A2)");
        assert_eq!(escape_csv_cell("normal text"), "normal text");
    }

    #[test]
    fn markdown_export_sanitizes_image_urls() {
        let detail = ThreadDetail {
            thread: ThreadSummary {
                tid: 9,
                fid: 1,
                fname: "测试".into(),
                title: "标题".into(),
                snippet: String::new(),
                author: test_author("n"),
                reply_num: 1,
                view_num: 1,
                agree_num: 0,
                is_top: false,
                is_good: false,
                is_ad: false,
                create_time: 0,
                last_time: 0,
                images: Vec::new(),
                badges: Vec::new(),
                display_mode: DisplayMode::Normal,
            },
            posts: vec![PostItem {
                pid: 100,
                tid: 9,
                fid: 1,
                floor: 1,
                author: test_author("n"),
                content: "正文".into(),
                create_time: 0,
                agree_num: 0,
                sub_comment_num: 0,
                images: vec![
                    tieba_prime_domain::MediaItem {
                        thumb_url: String::new(),
                        origin_url: "javascript:alert(1)".into(),
                        width: None,
                        height: None,
                    },
                    tieba_prime_domain::MediaItem {
                        thumb_url: String::new(),
                        origin_url: "https://imgsa.baidu.com/a)b(c.png".into(),
                        width: None,
                        height: None,
                    },
                ],
                videos: Vec::new(),
                comments: Vec::new(),
                is_thread_author: true,
                badges: Vec::new(),
                display_mode: DisplayMode::Normal,
            }],
            video: None,
            page: 1,
            total_pages: 1,
            has_more: false,
        };
        let res = render_thread_export(
            &detail,
            ThreadExportFormat::Markdown,
            &HashMap::new(),
            1,
            0,
            0,
            Vec::new(),
        );
        assert!(!res.content.contains("javascript:alert"));
        assert!(res.content.contains("https://imgsa.baidu.com/a%29b%28c.png"));
    }

    #[test]
    fn official_notices_cache_isolates_accounts_and_marks_read() {
        let cache = OfficialNoticesCache::new(Duration::from_secs(60), 16);
        let page = OfficialNoticesPage {
            items: vec![
                tieba_prime_domain::OfficialNoticeItem {
                    id: "1".into(),
                    category: "bazhu".into(),
                    title: "吧主通知".into(),
                    content: "申诉提醒".into(),
                    forum_name: "测试".into(),
                    fid: 1001,
                    tid: 0,
                    cover_url: String::new(),
                    link_url: String::new(),
                    created_at: chrono::Utc::now(),
                    unread: true,
                },
                tieba_prime_domain::OfficialNoticeItem {
                    id: "2".into(),
                    category: "system".into(),
                    title: "系统通知".into(),
                    content: "公告".into(),
                    forum_name: String::new(),
                    fid: 0,
                    tid: 0,
                    cover_url: String::new(),
                    link_url: String::new(),
                    created_at: chrono::Utc::now(),
                    unread: true,
                },
            ],
            unread_bazhu: 1,
            unread_broadcast: 0,
            unread_station: 0,
            unread_system: 1,
        };
        cache.put("acc1".into(), page);
        assert!(cache.get("acc2").is_none(), "不同账号缓存必须隔离");
        let after_bazhu = cache.mark_read("acc1", Some("bazhu")).unwrap();
        assert_eq!(after_bazhu.unread_bazhu, 0);
        assert_eq!(after_bazhu.unread_system, 1);
        let after_all = cache.mark_read("acc1", None).unwrap();
        assert_eq!(after_all.unread_system, 0);
    }

    #[tokio::test]
    async fn user_dossier_cache_coalesces_concurrent_singleflight() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let cache = Arc::new(UserDossierCache::new(Duration::from_secs(60), 16));
        let calls = Arc::new(AtomicUsize::new(0));
        let make_dossier = || UserDossier {
            card: UserCard {
                portrait: "tb.1.sf".into(),
                user_id: 99,
                tieba_uid: 999,
                user_name: "sf".into(),
                nick_name: "单飞测试".into(),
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
            },
            aliases: Vec::new(),
            privacy: tieba_prime_domain::UserPrivacySummary {
                post_visibility: "public".into(),
                like_visibility: "public".into(),
                like_forum_count_hint: None,
                used_legacy_fallback: false,
                used_search_fallback: false,
                search_fallback_count: 0,
                summary_note: None,
            },
            forum_footprints: Vec::new(),
            timeline: Vec::new(),
            daily_activity: Vec::new(),
            hourly_activity: Vec::new(),
            top_keywords: Vec::new(),
            degraded_notes: Vec::new(),
            generated_at: chrono::Utc::now(),
        };

        let c1 = Arc::clone(&cache);
        let n1 = Arc::clone(&calls);
        let c2 = Arc::clone(&cache);
        let n2 = Arc::clone(&calls);

        let (r1, r2) = tokio::join!(
            c1.get_or_try_build("guest:tb.1.sf".into(), || async move {
                n1.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(40)).await;
                Ok(make_dossier())
            }),
            c2.get_or_try_build("guest:tb.1.sf".into(), || async move {
                n2.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(40)).await;
                Ok(make_dossier())
            })
        );
        assert_eq!(r1.unwrap().card.portrait, "tb.1.sf");
        assert_eq!(r2.unwrap().card.portrait, "tb.1.sf");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "并发查成分必须合并单飞");
    }

    #[test]
    fn private_contacts_cache_isolates_accounts_and_invalidates() {
        let cache = PrivateContactsCache::new(Duration::from_secs(30), 16);
        let resp = PrivateMessageContactsResponse {
            contacts: vec![tieba_prime_domain::PrivateMessageContact {
                uid: 1001,
                user_name: "alice".to_string(),
                nick_name: "Alice".to_string(),
                portrait: "tb.1.deadbeef.DemoFixturePortrait00001".to_string(),
                avatar_url: String::new(),
                unread: 0,
                last_msg_id: 1,
                last_read_msg_id: 1,
            }],
            ..Default::default()
        };
        cache.put("acc_a:0".to_string(), resp.clone());
        cache.put("acc_a:20".to_string(), resp.clone());
        cache.put("acc_b:0".to_string(), PrivateMessageContactsResponse::default());

        assert_eq!(cache.get("acc_a:0").unwrap().contacts.len(), 1);
        assert_eq!(cache.get("acc_b:0").unwrap().contacts.len(), 0);
        assert!(cache.get("acc_c:0").is_none());

        cache.invalidate_account("acc_a");
        assert!(cache.get("acc_a:0").is_none());
        assert!(cache.get("acc_a:20").is_none());
        assert!(cache.get("acc_b:0").is_some(), "失效 acc_a 不得影响 acc_b");

        let expired = PrivateContactsCache::new(Duration::from_secs(0), 8);
        expired.put("acc_a:0".to_string(), resp);
        std::thread::sleep(Duration::from_millis(2));
        assert!(expired.get("acc_a:0").is_none());
    }

    #[test]
    fn in_flight_set_prevents_reentry_and_releases_on_drop() {
        let set: InFlightSet<i64> = InFlightSet::default();
        let g1 = set.try_acquire(42);
        assert!(g1.is_some());
        assert!(set.try_acquire(42).is_none());
        assert!(set.try_acquire(99).is_some());
        drop(g1);
        assert!(set.try_acquire(42).is_some());
    }
}
