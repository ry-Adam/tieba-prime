//! Application state initialization, builtin knowledge pack sync, and default/fixture seeding.

use super::*;

impl AppState {
    pub async fn init(config: ServerConfig) -> Result<Self> {
        let store = Store::connect(&config.database_url, &config.master_key).await?;
        if !config.fixture_mode && config.master_key != crate::cli::DEFAULT_MASTER_KEY {
            match store
                .migrate_legacy_default_key(crate::cli::DEFAULT_MASTER_KEY)
                .await
            {
                Ok(0) => {}
                Ok(n) => {
                    tracing::info!(
                        rotated = n,
                        "已将使用历史默认密钥加密的凭据自动迁移至新主密钥"
                    );
                }
                Err(err) => {
                    tracing::warn!("检查/迁移历史默认密钥密文失败：{err}");
                }
            }
        }
        let guard = TestWriteGuard::from_env();
        let test_guard_active = guard.enabled;

        let raw_tieba: Arc<dyn TiebaGateway> = if config.fixture_mode {
            Arc::new(FixtureTiebaClient::with_guard(guard))
        } else {
            Arc::new(
                RealTiebaClient::with_guard(guard)
                    .map_err(|e| anyhow!("初始化贴吧客户端失败：{e}"))?,
            )
        };
        let read_cache = Arc::new(CachedTiebaGateway::new(raw_tieba));
        let tieba: Arc<dyn TiebaGateway> = read_cache.clone();
        let risk_breaker = Arc::new(AccountRiskBreaker::new());
        let rule_engine = Arc::new(RuleEngine::new());

        let llm_raw = Arc::new(UniversalLlmClient::new());
        let budget = Arc::new(TokenBudgetTracker::new());
        let provider_health = Arc::new(ProviderHealthRegistry::new());
        let llm: Arc<dyn LlmClient> = Arc::new(MeteredLlmClient {
            inner: llm_raw.clone(),
            budget: budget.clone(),
        });
        let llm_default = llm.clone();
        let confirm_store = Arc::new(ConfirmStore::new());
        let orchestrator = Arc::new(AssistantOrchestrator::new(confirm_store.clone()));
        let breaker = Arc::new(CircuitBreaker::new());
        let ws = WsHub::new(256);

        if let Ok(Some(saved_catalog)) = store.get_provider_catalog().await {
            let (merged, _) = tieba_prime_engine::merge_catalogs(
                &tieba_prime_engine::builtin_catalog(),
                &saved_catalog,
            );
            tieba_prime_engine::set_active_catalog(merged);
        }

        let ws_for_notify = ws.clone();
        let transport = Arc::new(DefaultNotificationTransport::new().with_desktop_sink(Arc::new(
            move |payload: NotificationPayload| {
                ws_for_notify.publish(WsEvent::NativeNotify {
                    title: payload.title,
                    body: payload.body,
                    deep_link: payload.deep_link,
                    sound: true,
                });
            },
        )));
        let notifier = Arc::new(NotificationDispatcher::new(transport));

        let auth = AuthManager::new(config.local_token.clone(), config.admin_password.clone());

        let (archive_queue, _archive_handle) =
            crate::ops::ArchiveQueue::spawn(store.clone());
        let state = Self {
            data_dir: crate::instance_lock::database_dir(&config.database_url),
            config,
            store,
            tieba,
            read_cache,
            hot_reads: crate::hot_cache::HotReadCache::default(),
            risk_breaker,
            rule_engine,
            llm_raw,
            llm,
            llm_default,
            orchestrator,
            confirm_store,
            breaker,
            budget,
            provider_health,
            notifier,
            ws,
            auth,
            test_guard_active,
            test_guard_override: None,
            loop_ban_notify: Arc::new(Notify::new()),
            thread_bump_notify: Arc::new(Notify::new()),
            bump_write_limiter: crate::bump::BumpWriteLimiter::standard(),
            patrol_notify: Arc::new(Notify::new()),
            patrol_paused: Arc::new(AtomicBool::new(false)),
            loop_ban_in_flight: Arc::new(Mutex::new(HashSet::new())),
            patrol_in_flight: crate::ops::InFlightSet::default(),
            sign_in_flight: crate::ops::InFlightSet::default(),
            radar_dedup: Arc::new(std::sync::Mutex::new(HashMap::new())),
            active_batch_jobs: Arc::new(std::sync::Mutex::new(HashSet::new())),
            cancelled_batch_jobs: Arc::new(std::sync::Mutex::new(HashSet::new())),
            assistant_permissions: Arc::new(std::sync::RwLock::new(AssistantPermissions::default())),
            started_at: Utc::now(),
            kurisu_upgrade_checked: Arc::new(AtomicBool::new(false)),
            replay_cache: Arc::new(DecisionFingerprintCache::default()),
            replay_gate: Arc::new(Mutex::new(ReplayGate::default())),
            usage_sync: Arc::new(Mutex::new(UsageSync::default())),
            usage_persisted: Arc::new(AtomicBool::new(false)),
            desktop_bridge_secret_hash: read_desktop_bridge_secret_hash(),
            locate_pid_cache: Arc::new(LocatePidCache::default()),
            moderation_reminders_cache: Arc::new(ModerationRemindersCache::default()),
            mod_check_cooldown: Arc::new(Mutex::new(HashMap::new())),
            batch_plans: crate::ops::BatchPlanStore::default(),
            archive_queue,
            user_card_cache: crate::ops::UserCardCache::default(),
            ban_portraits: crate::ban_portraits::BanPortraitCache::default(),
            user_dossier_cache: crate::ops::UserDossierCache::default(),
            official_notices_cache: crate::ops::OfficialNoticesCache::default(),
            user_search_cache: crate::ops::UserSearchCache::default(),
            private_contacts_cache: crate::ops::PrivateContactsCache::default(),
            sync_in_flight: crate::ops::SyncInFlight::default(),
            qr_scanner: tieba_prime_engine::QrScanService::new(),
            author_floor_window: Arc::new(Mutex::new(
                tieba_prime_engine::AuthorFloorWindow::default(),
            )),
            persisted_breaker_count: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        };
        // 启动时回填本地已知 fid -> fname 映射，避免重复查询贴吧详情。
        if let Ok(forums) = state.store.list_forums().await {
            for f in forums {
                state.tieba.seed_forum_name_cache(f.fid, &f.fname);
            }
        }
        // 数据目录一旦在测试围栏下用过，就记住「必须带围栏」，防止定时任务脱离围栏执行
        if state.test_guard_active {
            state
                .store
                .set_system_setting(TEST_GUARD_REQUIRED_KEY, &Value::Bool(true))
                .await?;
        }
        // 恢复当天已用的模型额度，重启不得清零
        if let Err(err) = state.persist_daily_usage().await {
            tracing::warn!("读取今日模型用量失败：{err}");
        }
        // 恢复持久化的全局巡检暂停状态（CR-31 / GAP-10）
        if let Ok(Some(Value::Bool(paused))) = state.store.get_system_setting("patrol_paused").await {
            state.patrol_paused.store(paused, Ordering::Relaxed);
        }
        // 恢复确认卡并立即作废重启前遗留的待确认卡，避免悬空确认单被误点（CR-41 / GAP-06）
        if let Ok(persisted_cards) = state.store.list_confirm_cards(200).await
            && !persisted_cards.is_empty()
        {
            state.confirm_store.hydrate_cards(persisted_cards);
            state.confirm_store.expire_all_pending();
            for card in state.confirm_store.snapshot_cards() {
                let _ = state.store.upsert_confirm_card(&card).await;
            }
        }

        // 启动迁移一次性回填 SQLite FTS5 全文检索索引
        if let Err(err) = state.store.ensure_fts5_backfilled().await {
            tracing::warn!("回填本地存档全文索引失败：{err:#}");
        }

        // 恢复尚未过期的限流/风控冷却记录（仅存不可逆账号摘要）
        state.restore_breakers().await;

        state.seed_defaults_and_fixtures().await?;
        Ok(state)
    }

    /// 幂等同步 6 个内置分层黑话词库包：
    /// - 缺失内置词条自动补齐；
    /// - `user_modified == false && builtin_version < latest` 静默升级；
    /// - `user_modified == true` 永不覆盖。
    pub async fn sync_builtin_knowledge_packs(&self) -> Result<usize> {
        let existing = self.store.list_lore_entries().await?;
        let plan = tieba_prime_engine::plan_builtin_knowledge_pack_sync(
            &existing,
            tieba_prime_engine::builtin_knowledge_packs(),
        );
        let count = plan.len();
        for entry in &plan {
            self.store.upsert_lore_entry(entry).await?;
        }
        if count > 0 {
            self.clear_decision_caches();
        }
        Ok(count)
    }

    async fn seed_defaults_and_fixtures(&self) -> Result<()> {
        if self.store.list_rule_presets().await?.is_empty() {
            for preset in default_rule_presets() {
                self.store.upsert_rule_preset(&preset).await?;
            }
        }
        // 幂等同步 6 个内置分层黑话词库包（缺失补齐 + 未改旧版静默升级 + user_modified 永不覆盖）
        self.sync_builtin_knowledge_packs().await?;
        self.restore_persisted_knowledge_sync_bundle().await;
        if self.store.list_text_cleaners().await?.is_empty() {
            for cleaner in default_cleaners() {
                self.store.upsert_text_cleaner(&cleaner).await?;
            }
        }

        // 确保默认全局助手配置已落库并同步实时权限快照
        let cfg = self.store.get_assistant_config().await?;
        self.store.save_assistant_config(&cfg).await?;
        self.set_assistant_permissions(cfg.permissions.clone());

        // 确保存在默认本机弹窗提醒渠道
        if self.store.list_notification_channels().await?.is_empty() {
            let desktop = NotificationChannel {
                id: "default-desktop".to_string(),
                name: "本机系统通知".to_string(),
                channel_type: NotificationChannelType::DesktopNative,
                enabled: true,
                config: json!({}),
                updated_at: Utc::now(),
            };
            self.store.upsert_notification_channel(&desktop).await?;
            let route = NotificationRoute {
                id: "default-route".to_string(),
                name: "默认重要事件提醒".to_string(),
                enabled: true,
                event_types: vec![
                    NotificationEventType::ReviewPending,
                    NotificationEventType::InterestRadarHit,
                    NotificationEventType::LoopBanFailed,
                    NotificationEventType::BatchJobFinished,
                    NotificationEventType::CircuitBreakerTripped,
                ],
                forum_fids: Vec::new(),
                channel_ids: vec![desktop.id],
                aggregate_window_secs: 0,
                quiet_hours_start: None,
                quiet_hours_end: None,
                sound_enabled: true,
            };
            self.store.upsert_notification_route(&route).await?;
        }

        if self.config.fixture_mode {
            if self.store.list_accounts().await?.is_empty()
                && let Ok(me) = self.tieba.get_self_info("fixture-bduss", Some("fixture-stoken")).await
            {
                let now = Utc::now();
                let acc = Account {
                    id: "demo-moderator".to_string(),
                    label: "演示吧主账号".to_string(),
                    role: AccountRole::Moderator,
                    portrait: me.portrait.clone(),
                    user_id: me.user_id,
                    tieba_uid: me.tieba_uid,
                    user_name: me.user_name,
                    nick_name: me.nick_name,
                    avatar_url: me.avatar_url,
                    is_svip: me.is_svip,
                    max_block_days: me.max_block_days,
                    has_stoken: true,
                    health: AccountHealth::Active,
                    is_default: true,
                    created_at: now,
                    updated_at: now,
                };
                self.store
                    .upsert_account(&acc, "fixture-bduss", Some("fixture-stoken"))
                    .await?;
            }

            let fixture_forums = self
                .tieba
                .get_follow_forums("fixture-bduss")
                .await
                .unwrap_or_default();
            let existing_forums = self.store.list_forums().await.unwrap_or_default();
            if existing_forums.is_empty() {
                let acc_id = self
                    .store
                    .list_accounts()
                    .await?
                    .into_iter()
                    .next()
                    .map(|a| a.id);
                for mut f in fixture_forums.clone() {
                    if f.avatar_url.is_empty()
                        && let Ok(detail) = self
                            .tieba
                            .resolve_forum(&f.fname, "fixture-bduss", Some("fixture-stoken"))
                            .await
                    {
                        f.avatar_url = detail.avatar_url;
                    }
                    f.is_pinned = true;
                    f.managed_by_account_id = acc_id.clone();
                    f.active_preset_id = Some("preset-forum-patrol-default".to_string());
                    f.updated_at = Utc::now();
                    self.store.upsert_forum(&f).await?;
                }
            } else {
                // 回填存量贴吧缺失的头像 URL（VISUAL_UX_AUDIT）
                for mut f in existing_forums {
                    if f.avatar_url.is_empty() {
                        let fallback = fixture_forums
                            .iter()
                            .find(|x| x.fid == f.fid && !x.avatar_url.is_empty())
                            .map(|x| x.avatar_url.clone());
                        let avatar = match fallback {
                            Some(a) => a,
                            None => self
                                .tieba
                                .resolve_forum(&f.fname, "fixture-bduss", Some("fixture-stoken"))
                                .await
                                .map(|d| d.avatar_url)
                                .unwrap_or_default(),
                        };
                        if !avatar.is_empty() {
                            f.avatar_url = avatar;
                            f.updated_at = Utc::now();
                            let _ = self.store.upsert_forum(&f).await;
                        }
                    }
                }
            }

            // 预置贴近真实体验的初始待审队列、活跃循封任务、备注、曾用名与近 12 周发言存档（UX-06 / VISUAL_UX_AUDIT）
            let forums_now = self.store.list_forums().await.unwrap_or_default();
            if let Some(first_forum) = forums_now
                .iter()
                .find(|f| f.bawu_role != BawuRole::None)
                .or_else(|| forums_now.first())
            {
                let threads = self
                    .tieba
                    .get_threads(first_forum.fid, &first_forum.fname, 1, 0, "fixture-bduss")
                    .await
                    .map(|p| p.items)
                    .unwrap_or_default();

                // 1. 预置 2 条贴近真实场景的待复核记录（确保不误标置顶吧规帖或正常摄影帖）
                if self
                    .store
                    .list_reviews(None, None)
                    .await
                    .unwrap_or_default()
                    .is_empty()
                {
                    let now = Utc::now();
                    let ad_thread = threads
                        .iter()
                        .find(|t| !t.is_top && (t.title.contains("兼职") || t.title.contains("领资料")));
                    let border_thread = threads.iter().find(|t| {
                        !t.is_top
                            && ad_thread.is_none_or(|ad| ad.tid != t.tid)
                            && (t.title.contains("选购")
                                || t.title.contains("推广")
                                || t.title.contains("旁轴"))
                    });

                    let spam_item = ReviewQueueItem {
                        id: "seed-review-1".to_string(),
                        fid: first_forum.fid,
                        fname: first_forum.fname.clone(),
                        tid: ad_thread.map(|t| t.tid).unwrap_or(3002),
                        pid: None,
                        cid: None,
                        floor: Some(1),
                        portrait: ad_thread
                            .map(|t| t.author.portrait.clone())
                            .unwrap_or_else(|| "tb.1.test_alt".to_string()),
                        author_name: ad_thread
                            .map(|t| t.author.nick_name.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "推广小号A".to_string()),
                        author_level: ad_thread.map(|t| t.author.level).unwrap_or(1),
                        thread_title: ad_thread
                            .map(|t| t.title.clone())
                            .unwrap_or_else(|| "兼职带路，日结，进群领资料".to_string()),
                        content: "高薪日结在家可做，加薇伩 xk8899 领全套资料，稳赚不亏".to_string(),
                        preset_name: "广告与隐蔽引流巡检".to_string(),
                        matched_lore_titles: vec!["站外引流与广告".to_string()],
                        category: "spam_ad".to_string(),
                        confidence: 0.88,
                        reason: "文本清洗还原谐音与引流特征，高概率为站外兼职广告".to_string(),
                        suggested_action: "delete_and_block".to_string(),
                        suggested_block_days: Some(3),
                        status: ReviewItemStatus::Pending,
                        account_id: None,
                        created_at: now - Duration::minutes(18),
                    };
                    let _ = self.store.upsert_review(&spam_item).await;

                    let border_item = ReviewQueueItem {
                        id: "seed-review-2".to_string(),
                        fid: first_forum.fid,
                        fname: first_forum.fname.clone(),
                        tid: border_thread.map(|t| t.tid).unwrap_or(3004),
                        pid: None,
                        cid: None,
                        floor: Some(1),
                        portrait: border_thread
                            .map(|t| t.author.portrait.clone())
                            .unwrap_or_else(|| "tb.1.fisher".to_string()),
                        author_name: border_thread
                            .map(|t| t.author.nick_name.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "风里有鱼".to_string()),
                        author_level: border_thread.map(|t| t.author.level).unwrap_or(11),
                        thread_title: border_thread
                            .map(|t| t.title.clone())
                            .unwrap_or_else(|| "出闲置相机，附带周末拼团链接".to_string()),
                        content: "整理防潮箱顺便出几台闲置器材，另外朋友建了个周末团购链接供自取参考，不确定算不算违规，麻烦吧务看看。".to_string(),
                        preset_name: "广告与隐蔽引流巡检".to_string(),
                        matched_lore_titles: vec!["二手交易与团购规范".to_string()],
                        category: "boundary_review".to_string(),
                        confidence: 0.62,
                        reason: "涉及个人闲置转让与外部拼团链接，未发现明显黑产引流特征，需人工判断".to_string(),
                        suggested_action: "review".to_string(),
                        suggested_block_days: None,
                        status: ReviewItemStatus::Pending,
                        account_id: None,
                        created_at: now - Duration::minutes(36),
                    };
                    let _ = self.store.upsert_review(&border_item).await;
                }

                // 2. 预置 1 条活跃循环封禁任务（循封标签页开箱可见）
                if self
                    .store
                    .list_loop_bans(None)
                    .await
                    .unwrap_or_default()
                    .is_empty()
                    && let Some(target_t) = threads
                        .iter()
                        // 吧务成员受保护、不可封禁，示例任务只选普通吧友
                        .find(|t| !t.author.portrait.is_empty() && !t.author.is_bawu)
                {
                    let acc_id = self
                        .store
                        .list_accounts()
                        .await
                        .ok()
                        .and_then(|v| v.into_iter().next().map(|a| a.id))
                        .unwrap_or_else(|| "fixture-mod".to_string());
                    let now = Utc::now();
                    let task = LoopBanTask {
                        id: "seed-loop-ban-1".to_string(),
                        account_id: acc_id,
                        fid: first_forum.fid,
                        fname: first_forum.fname.clone(),
                        portrait: target_t.author.portrait.clone(),
                        user_id: target_t.author.user_id,
                        nick_name: target_t.author.nick_name.clone(),
                        day: 10,
                        interval_hours: default_loop_interval(10),
                        reason: "重复发广告引流（演示示例任务，可随时暂停或删除）".to_string(),
                        total_rounds: Some(3),
                        executed_rounds: 1,
                        status: LoopBanStatus::Active,
                        last_run_at: Some(now - Duration::hours(12)),
                        next_run_at: now + Duration::hours(204),
                        last_error: None,
                        consecutive_failures: 0,
                        created_at: now - Duration::hours(12),
                        updated_at: now - Duration::hours(12),
                    };
                    let _ = self.store.upsert_loop_ban(&task).await;
                }

                // 3. 预置本地备注、曾用名历史与近 12 周多时段发言存档（UX-06）
                let now = Utc::now();
                let mut seen_portraits = HashSet::new();
                for (u_idx, t) in threads.iter().enumerate() {
                    if t.author.portrait.is_empty()
                        || !seen_portraits.insert(t.author.portrait.clone())
                    {
                        continue;
                    }
                    let portrait = &t.author.portrait;
                    if u_idx == 0 {
                        if self
                            .store
                            .get_user_note(portrait)
                            .await
                            .ok()
                            .flatten()
                            .is_none()
                        {
                            let note = UserLocalNote {
                                portrait: portrait.clone(),
                                alias: format!("{}（示例备注）", t.author.nick_name),
                                memo: "曾因标题党被口头提醒，近期回复态度正常。".to_string(),
                                tags: vec!["已提醒".to_string(), "重点关注".to_string()],
                                color: "#d97706".to_string(),
                                is_whitelisted: false,
                                violation_count: 1,
                                updated_at: now - Duration::days(2),
                            };
                            let _ = self.store.upsert_user_note(&note).await;
                        }
                        let _ = self
                            .store
                            .record_user_alias(portrait, &format!("{}（旧昵称）", t.author.nick_name))
                            .await;
                        let _ = self
                            .store
                            .record_user_alias(portrait, &t.author.nick_name)
                            .await;
                    }

                    let existing_posts = self
                        .store
                        .list_archived_posts(portrait)
                        .await
                        .unwrap_or_default();
                    if existing_posts.is_empty() {
                        let sample_hours = [9u32, 11, 13, 15, 19, 20, 21, 22, 23, 10, 14, 18, 21, 22];
                        let day_offsets = [0i64, 2, 5, 9, 14, 18, 23, 29, 36, 44, 52, 60, 68, 76];
                        let count = if u_idx == 0 { 14 } else { 8 };
                        for k in 0..count {
                            let target_forum = &forums_now[(u_idx + k) % forums_now.len()];
                            let days_ago = day_offsets[k % day_offsets.len()];
                            let hour = sample_hours[(u_idx * 3 + k) % sample_hours.len()];
                            let base_dt = (now - Duration::days(days_ago))
                                .date_naive()
                                .and_hms_opt(hour, ((k * 17) % 60) as u32, 0)
                                .map(|dt| DateTime::<Utc>::from_naive_utc_and_offset(dt, Utc))
                                .unwrap_or(now - Duration::days(days_ago));
                            let created_at = base_dt.min(now - Duration::minutes(5));
                            let pid = 900_000 + (u_idx as i64) * 100 + k as i64;
                            let _ = self
                                .store
                                .archive_post(
                                    &ContentSnapshot {
                                        id: format!("{}:{}:{pid}", target_forum.fid, t.tid + (k as i64) * 1000),
                                        fid: target_forum.fid,
                                        fname: target_forum.fname.clone(),
                                        tid: t.tid + (k as i64) * 1000,
                                        pid: if k % 2 == 1 { Some(pid) } else { None },
                                        cid: None,
                                        floor: Some((k + 1) as i64),
                                        portrait: portrait.clone(),
                                        author_name: t.author.nick_name.clone(),
                                        title: t.title.clone(),
                                        content: if t.snippet.is_empty() {
                                            format!(
                                                "在「{}」吧的历史交流记录 #{}",
                                                target_forum.fname,
                                                k + 1
                                            )
                                        } else {
                                            t.snippet.clone()
                                        },
                                        images: Vec::new(),
                                        source: "fixture".to_string(),
                                        created_at,
                                    },
                                    created_at.timestamp(),
                                    "浙江",
                                )
                                .await;
                        }
                    }
                    if seen_portraits.len() >= 4 {
                        break;
                    }
                }
            }

            if self.store.list_patrol_runs(1).await?.is_empty() {
                let _ = self
                    .store
                    .insert_patrol_run(&PatrolRunRecord {
                        id: Uuid::new_v4().to_string(),
                        fid: 22222,
                        forum_name: "数码硬件".to_string(),
                        started_at: Utc::now() - Duration::minutes(6),
                        scanned_threads: 12,
                        scanned_replies: 8,
                        scanned_images: 2,
                        cache_hits: 5,
                        llm_calls: 3,
                        queued_reviews: 1,
                        auto_executed: 0,
                        radar_alerts: 1,
                        duration_ms: 842,
                        status: "completed".to_string(),
                    })
                    .await;
            }

            if self.store.list_notification_deliveries(1).await?.is_empty() {
                let _ = self
                    .store
                    .insert_notification_delivery(&NotificationDeliveryRecord {
                        id: Uuid::new_v4().to_string(),
                        channel_id: "fixture-webhook".to_string(),
                        channel_name: "演示站内通知渠道".to_string(),
                        title: "巡检发现疑似引流广告".to_string(),
                        body: "数码硬件吧 · 主题「免费领显卡驱动加微」已进入待审核队列".to_string(),
                        status: "sent".to_string(),
                        error: None,
                        attempts: 1,
                        created_at: Utc::now() - Duration::minutes(5),
                    })
                    .await;
            }
        }

        Ok(())
    }

}
