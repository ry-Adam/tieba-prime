use super::*;

pub const DEFAULT_MAX_CACHE_ENTRIES: usize = 2048;
/// 帖子列表默认 TTL（15 秒）。
pub const DEFAULT_THREADS_TTL: Duration = Duration::from_secs(15);
/// 贴吧详情与吧务名单默认 TTL（5 分钟）。
pub const DEFAULT_FORUM_META_TTL: Duration = Duration::from_secs(300);
/// 用户资料 / 关注贴吧 / 吧内等级 / 历史发言默认 TTL（60 秒）。
pub const DEFAULT_USER_READ_TTL: Duration = Duration::from_secs(60);
/// 未读消息汇总默认 TTL（60 秒）。
pub const DEFAULT_MESSAGE_UNREAD_TTL: Duration = Duration::from_secs(60);
/// 「回复我的」「@我的」「点赞」「粉丝」列表默认 TTL（60 秒）。
pub const DEFAULT_MESSAGE_LIST_TTL: Duration = Duration::from_secs(60);
/// 官方通知（IM WebSocket 吧主/广播/站内/系统通知）默认 TTL（60 秒）。
pub const DEFAULT_OFFICIAL_NOTICES_TTL: Duration = Duration::from_secs(60);
/// 首页个性化推荐流默认 TTL（20 秒）。
pub const DEFAULT_PERSONALIZED_FEED_TTL: Duration = Duration::from_secs(20);
/// 帖子详情默认 TTL（15 秒）。
pub const DEFAULT_POSTS_TTL: Duration = Duration::from_secs(15);
/// 贴吧热点榜与热点话题详情默认 TTL（20 秒）。
pub const DEFAULT_HOT_TOPICS_TTL: Duration = Duration::from_secs(20);
/// 楼中楼默认 TTL（20 秒）。
pub const DEFAULT_COMMENTS_TTL: Duration = Duration::from_secs(20);
/// 封禁列表与解封申诉默认 TTL（30 秒）。
pub const DEFAULT_MOD_LIST_TTL: Duration = Duration::from_secs(30);
/// 吧务日志默认 TTL（45 秒）。
pub const DEFAULT_BAWU_LOG_TTL: Duration = Duration::from_secs(45);
/// 搜索帖子默认 TTL（30 秒）。
pub const DEFAULT_SEARCH_THREADS_TTL: Duration = Duration::from_secs(30);
/// 贴吧黑名单默认 TTL（60 秒）。
pub const DEFAULT_BLACKLIST_TTL: Duration = Duration::from_secs(60);
/// 回收站列表默认 TTL（20 秒）。
pub const DEFAULT_RECYCLE_BIN_TTL: Duration = Duration::from_secs(20);
/// 同一账号同一列表两次手动刷新的最小间隔，防止连点。
pub const MIN_FORCED_REFRESH_INTERVAL: Duration = Duration::from_secs(10);
/// 消息接口触发安全限制后的暂停阶梯。
pub const MESSAGE_BACKOFF_STEPS: [Duration; 3] = [
    Duration::from_secs(10 * 60),
    Duration::from_secs(30 * 60),
    Duration::from_secs(2 * 60 * 60),
];

/// 贴吧读缓存统计快照。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReadCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub coalesced: u64,
    pub entries: usize,
    pub hit_rate: f64,
}

/// 贴吧读缓存配置（TTL 与容量上限）。
#[derive(Debug, Clone)]
pub struct ReadCacheConfig {
    pub max_entries: usize,
    pub threads_ttl: Duration,
    pub forum_detail_ttl: Duration,
    pub bawu_info_ttl: Duration,
    pub user_read_ttl: Duration,
    pub message_unread_ttl: Duration,
    pub message_list_ttl: Duration,
    /// 两次手动刷新的最小间隔
    pub forced_refresh_interval: Duration,
    /// 消息接口触发安全限制后的暂停阶梯
    pub message_backoff_steps: Vec<Duration>,
}

impl Default for ReadCacheConfig {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_CACHE_ENTRIES,
            threads_ttl: DEFAULT_THREADS_TTL,
            forum_detail_ttl: DEFAULT_FORUM_META_TTL,
            bawu_info_ttl: DEFAULT_FORUM_META_TTL,
            user_read_ttl: DEFAULT_USER_READ_TTL,
            message_unread_ttl: DEFAULT_MESSAGE_UNREAD_TTL,
            message_list_ttl: DEFAULT_MESSAGE_LIST_TTL,
            forced_refresh_interval: MIN_FORCED_REFRESH_INTERVAL,
            message_backoff_steps: MESSAGE_BACKOFF_STEPS.to_vec(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct CacheTags {
    pub(super) forum_fid: Option<i64>,
    pub(super) user_portrait: Option<String>,
    pub(super) user_id: Option<i64>,
}

impl CacheTags {
    pub(super) fn matches_forum(&self, fid: i64) -> bool {
        self.forum_fid == Some(fid)
    }

    pub(super) fn matches_user(&self, portrait: &str, user_id: Option<i64>) -> bool {
        let norm = normalize_portrait(portrait);
        let portrait_hit = !norm.is_empty()
            && self
                .user_portrait
                .as_deref()
                .is_some_and(|p| !p.is_empty() && p == norm);
        let uid_hit = user_id
            .filter(|id| *id > 0)
            .is_some_and(|id| self.user_id == Some(id));
        portrait_hit || uid_hit
    }
}

#[derive(Clone)]
pub(super) enum CachedValue {
    Threads(Page<ThreadSummary>),
    Posts(Box<ThreadDetail>),
    Comments(Page<CommentItem>),
    Forum(Forum),
    BawuInfo(Vec<BawuMember>),
    Blocks(Vec<BanListEntry>),
    Appeals(Vec<UnblockAppeal>),
    BawuLogs(Vec<BawuLogItem>),
    SearchUsers(Vec<UserSearchItem>),
    NickDiscover(Vec<(String, String, bool)>),
    SearchThreads(Page<ThreadSearchResultItem>),
    Blacklist(Page<ForumBlacklistEntry>),
    RecycleBin(Page<RecycleBinItem>),
    UserProfile(Box<UserCard>),
    UserFollows(Vec<UserForumFootprint>),
    UserForumLevel(Option<UserForumFootprint>),
    UserPosts(Vec<ContentSnapshot>),
    MessageUnread(MessageUnreadSummary),
    MessagePage(TiebaMessagePage),
    SignForumList(SignForumListSnapshot),
    ForumMetaFallback(Option<(i64, i64, i64, Vec<ForumNavTab>)>),
    SearchPosts(ForumSearchPage),
    AgreeMessages(TiebaAgreePage),
    OfficialBookmarks(OfficialBookmarkPage),
    PersonalizedFeed(PersonalizedFeedPage),
    HotTopics(Vec<HotTopicItem>),
    HotTopicDetail(Box<HotTopicDetail>),
    OfficialNotices(OfficialNoticesPage),
    UserSearchPage(Page<UserSearchItem>),
}

pub(super) struct CacheEntry {
    pub(super) value: CachedValue,
    pub(super) tags: CacheTags,
    pub(super) inserted_at: Instant,
    pub(super) fresh_until: Instant,
    pub(super) stale_until: Instant,
    pub(super) last_access: Instant,
}

/// 计算 Stale-While-Revalidate 陈旧可用期：
/// - 生产 TTL（>= 1s）：在新鲜期结束后额外保留 2–5 分钟陈旧窗口，命中时 0ms 立即返回并后台静默刷新；
/// - 测试短 TTL（< 1s）：保持 stale_ttl == ttl，确保单元测试精确验证过期语义。
pub(super) fn stale_window_for(ttl: Duration) -> Duration {
    if ttl < Duration::from_secs(1) {
        ttl
    } else {
        ttl.saturating_mul(6)
            .clamp(Duration::from_secs(120), Duration::from_secs(300))
    }
}

pub(super) struct InFlight {
    pub(super) id: u64,
    pub(super) tags: CacheTags,
    pub(super) tx: watch::Sender<Option<Result<CachedValue>>>,
}

#[derive(Default)]
pub(super) struct CacheState {
    pub(super) entries: HashMap<String, CacheEntry>,
    pub(super) inflight: HashMap<String, InFlight>,
    /// 各消息键上一次手动刷新的时间
    pub(super) forced_at: HashMap<String, Instant>,
    /// 本次运行中各账号对贴吧的关注 / 取关操作，早于下次关注列表同步生效
    pub(super) follow_changes: HashMap<(String, i64), bool>,
    pub(super) hits: u64,
    pub(super) misses: u64,
    pub(super) coalesced: u64,
}

impl CacheState {
    pub(super) fn prune_expired(&mut self, now: Instant) {
        self.entries.retain(|_, entry| entry.stale_until > now);
    }

    pub(super) fn insert_bounded(
        &mut self,
        key: String,
        value: CachedValue,
        tags: CacheTags,
        ttl: Duration,
        max_entries: usize,
        now: Instant,
    ) {
        if max_entries == 0 || ttl.is_zero() {
            return;
        }
        if !self.entries.contains_key(&key) && self.entries.len() >= max_entries {
            self.prune_expired(now);
            while self.entries.len() >= max_entries {
                let oldest_key = self
                    .entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.last_access)
                    .map(|(k, _)| k.clone());
                match oldest_key {
                    Some(k) => {
                        self.entries.remove(&k);
                    }
                    None => break,
                }
            }
        }
        self.entries.insert(
            key,
            CacheEntry {
                value,
                tags,
                inserted_at: now,
                fresh_until: now + ttl,
                stale_until: now + stale_window_for(ttl),
                last_access: now,
            },
        );
    }

    pub(super) fn stats_snapshot(&mut self, now: Instant) -> ReadCacheStats {
        self.prune_expired(now);
        let total = self
            .hits
            .saturating_add(self.misses)
            .saturating_add(self.coalesced);
        let hit_rate = if total == 0 {
            0.0
        } else {
            self.hits.saturating_add(self.coalesced) as f64 / total as f64
        };
        ReadCacheStats {
            hits: self.hits,
            misses: self.misses,
            coalesced: self.coalesced,
            entries: self.entries.len(),
            hit_rate,
        }
    }
}

pub(super) struct InFlightGuard<'a> {
    pub(super) state: &'a Mutex<CacheState>,
    pub(super) key: String,
    pub(super) id: u64,
    pub(super) active: bool,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let mut guard = lock_unpoisoned(self.state);
        if guard
            .inflight
            .get(&self.key)
            .is_some_and(|flight| flight.id == self.id)
        {
            guard.inflight.remove(&self.key);
        }
    }
}

pub(super) fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn normalize_portrait(portrait: &str) -> String {
    parse::clean(portrait.trim())
}

pub(super) fn auth_fingerprint(bduss: &str, stoken: Option<&str>) -> String {
    let stoken = stoken.unwrap_or_default();
    if bduss.is_empty() && stoken.is_empty() {
        return "anon".to_string();
    }
    let mut hasher = Sha256::new();
    hasher.update(b"tbprime-cache-auth-v1:");
    hasher.update(bduss.as_bytes());
    hasher.update(b"\x00");
    hasher.update(stoken.as_bytes());
    hex::encode(hasher.finalize())
}

impl CachedTiebaGateway<dyn TiebaGateway> {
    /// 以默认 TTL 与容量上限包装任意动态分发网关。
    pub fn new(inner: Arc<dyn TiebaGateway>) -> Self {
        Self::wrap(inner)
    }
}

impl<G: TiebaGateway + ?Sized> CachedTiebaGateway<G> {
    /// 当前内容版本号；任何写操作或缓存清空之后都会变化。
    pub fn content_version(&self) -> u64 {
        self.content_version.load(Ordering::Acquire)
    }

    pub(super) fn bump_content_version(&self) {
        self.content_version.fetch_add(1, Ordering::AcqRel);
    }

    /// 手动刷新：丢弃某帖的楼层缓存，不影响其他内容。
    pub fn refresh_thread(&self, tid: i64) {
        self.evict_matching("posts:", &format!(":{tid}:"));
    }

    /// 手动刷新：丢弃某帖的楼中楼缓存。
    pub fn refresh_comments(&self, tid: i64) {
        self.evict_matching("comments:", &format!(":{tid}:"));
    }

    /// 手动刷新：丢弃某吧的帖子列表缓存。
    pub fn refresh_threads(&self, fid: i64) {
        self.evict_matching("threads:", &format!(":{fid}:"));
    }

    /// 手动刷新：丢弃贴吧热点榜缓存。
    pub fn refresh_hot_topics(&self) {
        self.evict_matching("hot_topics:", "");
    }

    pub(super) fn evict_matching(&self, prefix: &str, needle: &str) {
        let hit = |k: &String| k.starts_with(prefix) && k.contains(needle);
        let mut guard = lock_unpoisoned(&self.state);
        guard.entries.retain(|k, _| !hit(k));
        guard.inflight.retain(|k, _| !hit(k));
    }

    /// 仅凭本地已有数据判断账号的关注状态，绝不发起网络请求。
    /// 返回 `(仍有效的关注列表缓存, 本次运行中的关注变更)`。
    pub fn local_follow_state(&self, bduss: &str) -> (Option<HashSet<i64>>, HashMap<i64, bool>) {
        let auth = auth_fingerprint(bduss, None);
        let today_key = format!("sign_forum_list:{auth}:{}", beijing_cst_date_key());
        let prefix = format!("sign_forum_list:{auth}:");
        let now = Instant::now();
        let guard = lock_unpoisoned(&self.state);
        let listed = guard
            .entries
            .get(&today_key)
            .filter(|entry| entry.stale_until > now)
            .or_else(|| {
                guard
                    .entries
                    .iter()
                    .filter(|(k, entry)| k.starts_with(&prefix) && entry.stale_until > now)
                    .max_by_key(|(_, entry)| entry.inserted_at)
                    .map(|(_, entry)| entry)
            })
            .and_then(|entry| match &entry.value {
                CachedValue::SignForumList(snap) => Some(snap.forums.iter().map(|f| f.fid).collect()),
                _ => None,
            });
        let changes = guard
            .follow_changes
            .iter()
            .filter(|((owner, _), _)| *owner == auth)
            .map(|((_, fid), followed)| (*fid, *followed))
            .collect();
        (listed, changes)
    }

    pub(super) fn record_follow_change(&self, bduss: &str, fid: i64, followed: bool) {
        lock_unpoisoned(&self.state)
            .follow_changes
            .insert((auth_fingerprint(bduss, None), fid), followed);
        self.invalidate_sign_list();
        self.invalidate_personalized_feed();
    }

    /// 主动清除首页个性化推荐流缓存（供 `refresh=true` 使用）。
    pub fn invalidate_personalized_feed(&self) {
        let mut st = lock_unpoisoned(&self.state);
        st.entries
            .retain(|k, _| !k.starts_with("personalized_feed:"));
    }

    /// 以默认配置包装任意实现了 [`TiebaGateway`] 的网关。
    pub fn wrap(inner: Arc<G>) -> Self {
        Self::with_config(inner, ReadCacheConfig::default())
    }

    /// 以自定义配置包装任意实现了 [`TiebaGateway`] 的网关。
    pub fn with_config(inner: Arc<G>, config: ReadCacheConfig) -> Self {
        let message_breaker = AccountRiskBreaker::with_policy(
            1,
            config.message_backoff_steps.clone(),
            Duration::from_secs(12 * 60 * 60),
            0.10,
        );
        Self {
            inner,
            config,
            state: Arc::new(Mutex::new(CacheState::default())),
            next_flight_id: Arc::new(AtomicU64::new(1)),
            content_version: AtomicU64::new(0),
            message_breaker,
        }
    }

    /// 消息接口统一入口：账号级退避 + 手动刷新限频 + TTL 与请求合并。
    /// 失败时只影响当前账号，绝不换用其他账号重试。
    pub(super) async fn fetch_message<Fut>(
        &self,
        key: String,
        ttl: Duration,
        auth: &str,
        force_refresh: bool,
        fetch: impl FnOnce() -> Fut,
    ) -> Result<CachedValue>
    where
        Fut: Future<Output = Result<CachedValue>>,
    {
        let cooldown = self.message_breaker.remaining_cooldown(auth);
        {
            let mut guard = lock_unpoisoned(&self.state);
            let now = Instant::now();
            let fresh = guard.entries.get(&key).is_some_and(|e| e.fresh_until > now);
            match cooldown {
                Some(left) if !fresh => {
                    return Err(TiebaError::CoolingDown {
                        retry_after_secs: left.as_secs().max(1),
                    });
                }
                Some(_) => {}
                None if force_refresh => {
                    let interval = self.config.forced_refresh_interval;
                    guard
                        .forced_at
                        .retain(|_, at| now.duration_since(*at) < interval);
                    if !guard.forced_at.contains_key(&key) {
                        guard.forced_at.insert(key.clone(), now);
                        guard.entries.remove(&key);
                    }
                }
                None => {}
            }
        }
        self.get_or_fetch(
            key,
            ttl,
            CacheTags::default(),
            || async {
                let result = fetch().await;
                match &result {
                    Ok(_) => self.message_breaker.record_success(auth),
                    Err(err) if err.is_rate_limited_or_risk() => {
                        self.message_breaker.record_risk(auth);
                    }
                    Err(_) => {}
                }
                result
            },
            |_, _| {},
        )
        .await
    }

    /// 返回当前缓存命中与条目统计快照。
    pub fn stats(&self) -> ReadCacheStats {
        let mut guard = lock_unpoisoned(&self.state);
        guard.stats_snapshot(Instant::now())
    }

    /// 清空全部缓存条目与进行中登记（不会中断已在执行的上游请求）。
    pub fn clear(&self) {
        let mut guard = lock_unpoisoned(&self.state);
        guard.entries.clear();
        guard.inflight.clear();
        guard.follow_changes.clear();
        drop(guard);
        self.bump_content_version();
    }

    /// 导出当前尚未过期的消息接口冷却记录（键为不可逆摘要，不含明文凭据）
    pub fn export_message_cooldowns(&self) -> Vec<PersistedBreakerEntry> {
        self.message_breaker.export_cooldowns()
    }

    /// 启动时恢复尚未过期的消息接口冷却记录
    pub fn restore_message_cooldowns(&self, entries: &[PersistedBreakerEntry]) {
        self.message_breaker.restore_cooldowns(entries);
    }

    /// 主动失效指定贴吧关联的缓存条目（帖子列表、贴吧详情、吧务名单、吧内等级探测）。
    pub fn invalidate_forum(&self, fid: i64) {
        if fid <= 0 {
            return;
        }
        let mut guard = lock_unpoisoned(&self.state);
        guard.entries.retain(|_, entry| !entry.tags.matches_forum(fid));
        guard
            .inflight
            .retain(|_, flight| !flight.tags.matches_forum(fid));
        drop(guard);
        self.bump_content_version();
    }

    /// 立即失效指定贴吧的封禁列表缓存（`block` / `unblock` 后确保 `GET /api/forums/:fid/blocks` 拿到最新状态）。
    pub fn invalidate_blocks(&self, fid: i64) {
        if fid <= 0 {
            return;
        }
        let fid_seg = format!(":{fid}:");
        let mut guard = lock_unpoisoned(&self.state);
        guard
            .entries
            .retain(|k, _| !(k.starts_with("blocks:") && k.contains(&fid_seg)));
        guard
            .inflight
            .retain(|k, _| !(k.starts_with("blocks:") && k.contains(&fid_seg)));
        drop(guard);
        self.bump_content_version();
    }

    /// 失效指定账号的官方通知（IM WebSocket）缓存，供 `refresh=1` / `force=1` 强制重连使用。
    pub fn invalidate_official_notices(&self, bduss: &str, stoken: Option<&str>) {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("official_notices:{auth}");
        let mut guard = lock_unpoisoned(&self.state);
        guard.entries.remove(&key);
        guard.inflight.remove(&key);
    }

    /// 同步更新指定账号官方通知缓存中的未读标记，避免标记已读后下次打开消息页重新走 IM WebSocket 握手。
    pub fn mark_official_notices_read(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        category: Option<&str>,
    ) -> Option<OfficialNoticesPage> {
        let auth = auth_fingerprint(bduss, stoken);
        let key = format!("official_notices:{auth}");
        let norm_cat = category.map(|s| s.trim().to_ascii_lowercase());
        let mut guard = lock_unpoisoned(&self.state);
        let entry = guard.entries.get_mut(&key)?;
        if let CachedValue::OfficialNotices(page) = &mut entry.value {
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
            return Some(page.clone());
        }
        None
    }

    /// 失效指定用户粉丝列表缓存（供 `refresh=1` / `force=1` 使用）。
    pub fn invalidate_user_fans(&self, user_id: i64, page: u32, bduss: Option<&str>) {
        let auth = bduss
            .map(|b| auth_fingerprint(b, None))
            .unwrap_or_else(|| "guest".into());
        let key = format!("user_fans:{auth}:{user_id}:{page}");
        let mut guard = lock_unpoisoned(&self.state);
        guard.entries.remove(&key);
        guard.inflight.remove(&key);
    }

    /// 失效指定账号的「点赞」消息缓存（供 `refresh=1` / `force=1` 使用）。
    pub fn invalidate_agree_messages(&self, bduss: &str, page: u32) {
        let auth = auth_fingerprint(bduss, None);
        let key = format!("agree_messages:{auth}:{page}");
        let mut guard = lock_unpoisoned(&self.state);
        guard.entries.remove(&key);
        guard.inflight.remove(&key);
    }

    /// 在 `max_age` 窗口内复用指定贴吧已缓存的帖子列表（优先 `sort = 0`，供规则回放等只读场景免冷拉）。
    pub fn get_cached_threads_within(
        &self,
        bduss: &str,
        fid: i64,
        page: u32,
        max_age: Duration,
    ) -> Option<Page<ThreadSummary>> {
        if fid <= 0 {
            return None;
        }
        let auth = auth_fingerprint(bduss, None);
        let prefix = format!("threads:{auth}:{fid}:");
        let preferred_suffix = format!(":{page}:0");
        let page_marker = format!(":{page}:");
        let now = Instant::now();
        let guard = lock_unpoisoned(&self.state);
        let mut fallback: Option<(Instant, Page<ThreadSummary>)> = None;
        let mut preferred: Option<(Instant, Page<ThreadSummary>)> = None;
        for (k, entry) in &guard.entries {
            if !k.starts_with(&prefix) {
                continue;
            }
            if now.saturating_duration_since(entry.inserted_at) > max_age {
                continue;
            }
            let CachedValue::Threads(threads) = &entry.value else {
                continue;
            };
            if k.ends_with(&preferred_suffix) {
                if preferred
                    .as_ref()
                    .is_none_or(|(ts, _)| entry.inserted_at > *ts)
                {
                    preferred = Some((entry.inserted_at, threads.clone()));
                }
            } else if k.contains(&page_marker)
                && fallback
                    .as_ref()
                    .is_none_or(|(ts, _)| entry.inserted_at > *ts)
            {
                fallback = Some((entry.inserted_at, threads.clone()));
            }
        }
        preferred.or(fallback).map(|(_, p)| p)
    }

    pub fn invalidate_sign_list(&self) {
        self.invalidate_prefix("sign_forum_list:");
    }

    /// 主动失效某个帖子的楼层与楼中楼缓存（点赞/回帖/删帖后立即可见）。
    pub fn invalidate_thread(&self, tid: i64) {
        if tid <= 0 {
            return;
        }
        self.refresh_thread(tid);
        self.refresh_comments(tid);
        self.bump_content_version();
    }

    pub fn invalidate_prefix(&self, prefix: &str) {
        let mut guard = lock_unpoisoned(&self.state);
        guard.entries.retain(|k, _| !k.starts_with(prefix));
        guard.inflight.retain(|k, _| !k.starts_with(prefix));
        drop(guard);
        self.bump_content_version();
    }

    /// 主动失效指定用户关联的缓存条目（资料、关注列表、吧内等级、历史发言）。
    pub fn invalidate_user(&self, portrait: &str, user_id: Option<i64>) {
        let norm = normalize_portrait(portrait);
        let uid = user_id.filter(|id| *id > 0);
        if norm.is_empty() && uid.is_none() {
            return;
        }
        let mut guard = lock_unpoisoned(&self.state);
        guard
            .entries
            .retain(|_, entry| !entry.tags.matches_user(&norm, uid));
        guard
            .inflight
            .retain(|_, flight| !flight.tags.matches_user(&norm, uid));
        drop(guard);
        self.bump_content_version();
    }

    pub(super) async fn get_or_fetch<Fut, Enrich>(
        &self,
        key: String,
        ttl: Duration,
        initial_tags: CacheTags,
        fetch: impl FnOnce() -> Fut,
        enrich_tags: Enrich,
    ) -> Result<CachedValue>
    where
        Fut: Future<Output = Result<CachedValue>>,
        Enrich: FnOnce(&CachedValue, &mut CacheTags),
    {
        let mut fetch_opt = Some(fetch);
        let mut enrich_opt = Some(enrich_tags);
        loop {
            let role = {
                let mut guard = lock_unpoisoned(&self.state);
                let now = Instant::now();
                if let Some(entry) = guard.entries.get_mut(&key) {
                    if entry.fresh_until > now {
                        entry.last_access = now;
                        let value = entry.value.clone();
                        guard.hits = guard.hits.saturating_add(1);
                        return Ok(value);
                    }
                    if entry.stale_until <= now {
                        guard.entries.remove(&key);
                    }
                }

                if let Some(flight) = guard.inflight.get(&key) {
                    let rx = flight.tx.subscribe();
                    guard.coalesced = guard.coalesced.saturating_add(1);
                    FetchRole::Waiter(rx)
                } else if let Some(fetch_fn) = fetch_opt.take() {
                    guard.misses = guard.misses.saturating_add(1);
                    let (tx, _rx) = watch::channel(None);
                    let id = self.next_flight_id.fetch_add(1, Ordering::Relaxed);
                    guard.inflight.insert(
                        key.clone(),
                        InFlight {
                            id,
                            tags: initial_tags.clone(),
                            tx: tx.clone(),
                        },
                    );
                    FetchRole::Leader {
                        id,
                        tx,
                        fetch: fetch_fn,
                    }
                } else {
                    // 仅当前任务被取消后重新竞争失败才会进入这里；回退为新等待或直查。
                    return Err(TiebaError::Network("请求已中断，请重试"));
                }
            };

            match role {
                FetchRole::Waiter(mut rx) => loop {
                    if let Some(res) = rx.borrow().clone() {
                        return res;
                    }
                    if rx.changed().await.is_err() {
                        // 领航任务提前结束（取消/panic），重新进入循环重试。
                        break;
                    }
                },
                FetchRole::Leader { id, tx, fetch } => {
                    let mut inflight_guard = InFlightGuard {
                        state: &self.state,
                        key: key.clone(),
                        id,
                        active: true,
                    };
                    let result = fetch().await;
                    let mut tags = initial_tags;
                    if let Ok(ref value) = result
                        && let Some(enrich_fn) = enrich_opt.take()
                    {
                        enrich_fn(value, &mut tags);
                    }
                    {
                        let mut guard = lock_unpoisoned(&self.state);
                        // 只有当前领航登记仍未被写失效/清空移除时，才允许回填缓存，
                        // 防止写操作之前的慢查询结果覆盖新状态。
                        let still_valid = guard
                            .inflight
                            .get(&key)
                            .is_some_and(|flight| flight.id == id);
                        if still_valid {
                            if let Ok(ref value) = result {
                                guard.insert_bounded(
                                    key.clone(),
                                    value.clone(),
                                    tags,
                                    ttl,
                                    self.config.max_entries,
                                    Instant::now(),
                                );
                            }
                            guard.inflight.remove(&key);
                        }
                        let _ = tx.send(Some(result.clone()));
                    }
                    inflight_guard.active = false;
                    return result;
                }
            }
        }
    }

    /// Stale-While-Revalidate + Singleflight 读缓存：
    /// - 命中新鲜期 -> 0ms 直接返回；
    /// - 命中陈旧可用期 -> 0ms 立即返回旧数据，同时 `tokio::spawn` 后台单飞静默刷新；
    /// - 未命中或已超出陈旧期 -> 走 singleflight 同步拉取。
    pub(super) async fn get_or_fetch_swr<Fut, Enrich>(
        &self,
        key: String,
        ttl: Duration,
        initial_tags: CacheTags,
        fetch: impl FnOnce() -> Fut + Send + 'static,
        enrich_tags: Enrich,
    ) -> Result<CachedValue>
    where
        Fut: Future<Output = Result<CachedValue>> + Send + 'static,
        Enrich: FnOnce(&CachedValue, &mut CacheTags) + Send + 'static,
    {
        if ttl.is_zero() || self.config.max_entries == 0 {
            return fetch().await;
        }

        let stale_hit = {
            let now = Instant::now();
            let mut guard = lock_unpoisoned(&self.state);
            let entry_state = guard.entries.get_mut(&key).map(|entry| {
                if entry.fresh_until > now {
                    entry.last_access = now;
                    (true, Some(entry.value.clone()))
                } else if entry.stale_until > now {
                    entry.last_access = now;
                    (false, Some(entry.value.clone()))
                } else {
                    (false, None)
                }
            });
            match entry_state {
                Some((true, Some(value))) => {
                    guard.hits = guard.hits.saturating_add(1);
                    return Ok(value);
                }
                Some((false, Some(value))) => {
                    guard.hits = guard.hits.saturating_add(1);
                    let spawn_info = if guard.inflight.contains_key(&key) {
                        None
                    } else {
                        let id = self.next_flight_id.fetch_add(1, Ordering::Relaxed);
                        let (tx, _) = watch::channel(None);
                        guard.inflight.insert(
                            key.clone(),
                            InFlight {
                                id,
                                tags: initial_tags.clone(),
                                tx: tx.clone(),
                            },
                        );
                        Some((id, tx))
                    };
                    Some((value, spawn_info))
                }
                Some((false, None)) => {
                    guard.entries.remove(&key);
                    None
                }
                _ => None,
            }
        };

        if let Some((stale_value, spawn_info)) = stale_hit {
            if let Some((id, tx)) = spawn_info {
                let state = Arc::clone(&self.state);
                let max_entries = self.config.max_entries;
                let bg_key = key;
                let mut bg_tags = initial_tags;
                tokio::spawn(async move {
                    let result = fetch().await;
                    if let Ok(ref value) = result {
                        enrich_tags(value, &mut bg_tags);
                    }
                    {
                        let mut guard = lock_unpoisoned(&state);
                        let still_valid = guard
                            .inflight
                            .get(&bg_key)
                            .is_some_and(|flight| flight.id == id);
                        if still_valid {
                            if let Ok(ref value) = result {
                                guard.insert_bounded(
                                    bg_key.clone(),
                                    value.clone(),
                                    bg_tags,
                                    ttl,
                                    max_entries,
                                    Instant::now(),
                                );
                            }
                            guard.inflight.remove(&bg_key);
                        }
                        let _ = tx.send(Some(result));
                    }
                });
            }
            return Ok(stale_value);
        }

        self.get_or_fetch(key, ttl, initial_tags, fetch, enrich_tags)
            .await
    }
}

pub(super) enum FetchRole<Fut> {
    Waiter(watch::Receiver<Option<Result<CachedValue>>>),
    Leader {
        id: u64,
        tx: watch::Sender<Option<Result<CachedValue>>>,
        fetch: Fut,
    },
}
