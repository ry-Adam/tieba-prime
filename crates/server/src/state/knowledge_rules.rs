//! Rule replay gating, decision cache invalidation, preset patching, and remote knowledge pack sync.

use super::*;

/// 把助手给出的局部修改合并进策略方案；遇到不认识的字段直接报错，避免用户误以为已生效
pub(super) fn merge_rule_preset(base: &RulePreset, patch: &Value) -> Result<RulePreset> {
    fn merge(dst: &mut Value, src: &Value, path: &str) -> Result<()> {
        let (Value::Object(dst), Value::Object(src)) = (&mut *dst, src) else {
            *dst = src.clone();
            return Ok(());
        };
        for (key, value) in src {
            let slot = dst
                .get_mut(key)
                .ok_or_else(|| anyhow!("策略方案不支持字段「{path}{key}」"))?;
            merge(slot, value, &format!("{path}{key}."))?;
        }
        Ok(())
    }
    let mut patch = patch.clone();
    if let Some(obj) = patch.as_object_mut()
        && let Some(keywords) = obj.remove("keywords")
    {
        obj.entry("quick_condition")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| anyhow!("策略方案格式无效"))?
            .insert("keywords".to_string(), keywords);
    }
    let mut merged = serde_json::to_value(base)?;
    merge(&mut merged, &patch, "")?;
    serde_json::from_value(merged).context("策略方案格式无效")
}


const KNOWLEDGE_SYNC_CONFIG_KEY: &str = "knowledge_sync_config_v1";
const KNOWLEDGE_SYNC_BUNDLE_KEY: &str = "knowledge_sync_bundle_v1";
const KNOWLEDGE_SYNC_STATE_KEY: &str = "knowledge_sync_state_v1";
#[cfg(not(test))]
const KNOWLEDGE_AUTO_SYNC_INTERVAL_SECS: i64 = 12 * 3600;
#[cfg(not(test))]
const KNOWLEDGE_AUTO_SYNC_STARTUP_DELAY_SECS: u64 = 15;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct PersistedKnowledgeSyncState {
    #[serde(default)]
    last_synced_at: Option<DateTime<Utc>>,
    #[serde(default)]
    last_sync_status: String,
    #[serde(default)]
    last_sync_error: Option<String>,
}

impl AppState {
    async fn load_knowledge_sync_config(&self) -> Result<KnowledgeSyncConfig> {
        let Some(val) = self.store.get_system_setting(KNOWLEDGE_SYNC_CONFIG_KEY).await? else {
            return Ok(KnowledgeSyncConfig::default());
        };
        Ok(serde_json::from_value(val).unwrap_or_default())
    }

    async fn load_knowledge_sync_state(&self) -> Result<PersistedKnowledgeSyncState> {
        let Some(val) = self.store.get_system_setting(KNOWLEDGE_SYNC_STATE_KEY).await? else {
            return Ok(PersistedKnowledgeSyncState {
                last_synced_at: None,
                last_sync_status: "builtin".to_string(),
                last_sync_error: None,
            });
        };
        let mut st: PersistedKnowledgeSyncState = serde_json::from_value(val).unwrap_or_default();
        if st.last_sync_status.trim().is_empty() {
            st.last_sync_status = "builtin".to_string();
        }
        Ok(st)
    }

    async fn sync_active_knowledge_packs_to_db(&self) -> Result<()> {
        let existing_lore = self.store.list_lore_entries().await?;
        let sync_plan = sync_active_knowledge_packs_to_entries(&existing_lore);
        for entry in sync_plan {
            self.store.upsert_lore_entry(&entry).await?;
        }
        Ok(())
    }

    /// 启动时从 SQLite KV 秒级恢复已持久化的远端知识包叠加层（纯本地、零网络阻塞）
    pub async fn restore_persisted_knowledge_sync_bundle(&self) {
        match self.store.get_system_setting(KNOWLEDGE_SYNC_BUNDLE_KEY).await {
            Ok(Some(val)) if !val.is_null() => {
                match serde_json::from_value::<RemoteKnowledgeBundle>(val) {
                    Ok(bundle) => {
                        if let Err(err) = apply_remote_knowledge_bundle(&bundle) {
                            tracing::warn!(error = %err, "本地持久化远端知识包校验失败，已回退内置基线");
                            reset_remote_knowledge_bundle();
                        } else if let Err(err) = self.sync_active_knowledge_packs_to_db().await {
                            tracing::warn!(error = %err, "恢复远端知识包词条写入失败");
                        }
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "解析本地持久化远端知识包失败，已回退内置基线");
                        reset_remote_knowledge_bundle();
                    }
                }
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(error = %err, "读取本地远端知识包配置失败");
            }
        }

        #[cfg(not(test))]
        {
            if let Ok(cfg) = self.load_knowledge_sync_config().await
                && cfg.auto_sync_enabled
                && cfg
                    .sync_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty())
            {
                let should_refresh = match self.load_knowledge_sync_state().await {
                    Ok(st) => match st.last_synced_at {
                        None => true,
                        Some(ts) => {
                            (Utc::now() - ts).num_seconds() >= KNOWLEDGE_AUTO_SYNC_INTERVAL_SECS
                        }
                    },
                    Err(_) => true,
                };
                if should_refresh {
                    let state_bg = self.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_secs(
                            KNOWLEDGE_AUTO_SYNC_STARTUP_DELAY_SECS,
                        ))
                        .await;
                        if let Err(err) = state_bg.trigger_knowledge_sync_now(None).await {
                            tracing::warn!(error = %err, "后台自动同步远端词库与场景指南失败");
                        }
                    });
                }
            }
        }
    }

    pub async fn get_knowledge_sync_status(&self) -> Result<KnowledgeSyncStatus> {
        let cfg = self.load_knowledge_sync_config().await?;
        let st = self.load_knowledge_sync_state().await?;
        let meta = active_remote_bundle_meta();
        let (active_bundle_version, source_name, synced_pack_count, synced_playbook_count) =
            match meta {
                Some(m) => (
                    m.version,
                    m.source_name,
                    m.synced_pack_count,
                    m.synced_playbook_count,
                ),
                None => ("builtin-v1".to_string(), "内置基线".to_string(), 0, 0),
            };
        Ok(KnowledgeSyncStatus {
            sync_url: cfg.sync_url,
            auto_sync_enabled: cfg.auto_sync_enabled,
            active_bundle_version,
            source_name,
            last_synced_at: st.last_synced_at,
            last_sync_status: st.last_sync_status,
            last_sync_error: st.last_sync_error,
            synced_pack_count,
            synced_playbook_count,
            builtin_pack_count: builtin_knowledge_packs().len() as u32,
            builtin_playbook_count: BUILTIN_PLAYBOOK_COUNT,
        })
    }

    pub async fn update_knowledge_sync_config(
        &self,
        req: UpdateKnowledgeSyncConfigRequest,
    ) -> Result<KnowledgeSyncStatus> {
        let cleaned_url = req
            .sync_url
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());
        if let Some(url) = cleaned_url.as_deref() {
            validate_knowledge_sync_url(url).map_err(|e| anyhow!("{e}"))?;
        }
        let cfg = KnowledgeSyncConfig {
            sync_url: cleaned_url,
            auto_sync_enabled: req.auto_sync_enabled,
        };
        self.store
            .set_system_setting(KNOWLEDGE_SYNC_CONFIG_KEY, &serde_json::to_value(&cfg)?)
            .await?;
        self.get_knowledge_sync_status().await
    }

    pub async fn trigger_knowledge_sync_now(
        &self,
        override_url: Option<String>,
    ) -> Result<KnowledgeSyncStatus> {
        let cfg = self.load_knowledge_sync_config().await?;
        let target_url = override_url
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty())
            .or_else(|| cfg.sync_url.clone())
            .ok_or_else(|| anyhow!("请先配置远端知识包同步地址"))?;

        let bundle = match fetch_remote_knowledge_bundle(&target_url).await {
            Ok(b) => b,
            Err(err) => {
                let mut st = self.load_knowledge_sync_state().await.unwrap_or_default();
                st.last_sync_status = "error".to_string();
                st.last_sync_error = Some(err.to_string());
                let _ = self
                    .store
                    .set_system_setting(KNOWLEDGE_SYNC_STATE_KEY, &serde_json::to_value(&st)?)
                    .await;
                return Err(anyhow!("{err}"));
            }
        };

        // 先持久化到数据库，成功后再切换内存热状态并失效判定缓存，避免 DB 失败导致内存/落库分裂
        self.store
            .set_system_setting(KNOWLEDGE_SYNC_BUNDLE_KEY, &serde_json::to_value(&bundle)?)
            .await?;
        let st = PersistedKnowledgeSyncState {
            last_synced_at: Some(Utc::now()),
            last_sync_status: "ok".to_string(),
            last_sync_error: None,
        };
        self.store
            .set_system_setting(KNOWLEDGE_SYNC_STATE_KEY, &serde_json::to_value(&st)?)
            .await?;

        apply_remote_knowledge_bundle(&bundle).map_err(|e| anyhow!("{e}"))?;
        self.sync_active_knowledge_packs_to_db().await?;
        self.clear_decision_caches();

        self.get_knowledge_sync_status().await
    }

    pub async fn reset_knowledge_sync(&self) -> Result<KnowledgeSyncStatus> {
        self.store
            .set_system_setting(KNOWLEDGE_SYNC_BUNDLE_KEY, &Value::Null)
            .await?;
        let st = PersistedKnowledgeSyncState {
            last_synced_at: None,
            last_sync_status: "builtin".to_string(),
            last_sync_error: None,
        };
        self.store
            .set_system_setting(KNOWLEDGE_SYNC_STATE_KEY, &serde_json::to_value(&st)?)
            .await?;
        reset_remote_knowledge_bundle();
        self.clear_decision_caches();
        self.get_knowledge_sync_status().await
    }
}


impl AppState {
    pub async fn begin_replay(&self, fid: i64) -> Result<std::result::Result<ReplayPermit, i64>> {
        let mut gate = self.replay_gate.lock().await;
        if gate.last_started.is_none() {
            gate.last_started = Some(
                self.store
                    .get_system_setting(REPLAY_COOLDOWN_KEY)
                    .await?
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default(),
            );
        }
        let now = Utc::now();
        if gate.in_flight.contains(&fid) {
            return Ok(Err(REPLAY_COOLDOWN_SECS));
        }
        let mut last = gate.last_started.clone().unwrap_or_default();
        last.retain(|_, t| (0..REPLAY_COOLDOWN_SECS).contains(&(now - *t).num_seconds()));
        if let Some(t) = last.get(&fid) {
            return Ok(Err((REPLAY_COOLDOWN_SECS - (now - *t).num_seconds()).max(1)));
        }
        last.insert(fid, now);
        self.store
            .set_system_setting(REPLAY_COOLDOWN_KEY, &json!(last))
            .await?;
        gate.last_started = Some(last);
        gate.in_flight.insert(fid);
        Ok(Ok(ReplayPermit {
            fid,
            gate: self.replay_gate.clone(),
        }))
    }

    /// 回放在真正执行前因校验失败或上游拉取失败中止时，撤销本次冷却占位
    pub async fn rollback_replay(&self, permit: ReplayPermit) {
        let fid = permit.fid;
        drop(permit);
        let mut gate = self.replay_gate.lock().await;
        if let Some(last) = gate.last_started.as_mut()
            && last.remove(&fid).is_some()
        {
            let snapshot = last.clone();
            drop(gate);
            if let Err(err) = self
                .store
                .set_system_setting(REPLAY_COOLDOWN_KEY, &json!(snapshot))
                .await
            {
                tracing::warn!(fid, error = %err, "撤销回放冷却记录失败");
            }
        }
    }

    /// 词库、清洗规则变化后，巡检与试跑的旧判定都不能再复用
    pub fn clear_decision_caches(&self) {
        self.rule_engine.decision_cache().clear();
        self.replay_cache.clear();
    }
}
