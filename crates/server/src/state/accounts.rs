//! Account resolution, auth tuple builders, read health tracking, and SVIP self-healing.

use super::*;

impl AppState {
    pub async fn resolve_account(
        &self,
        account_id: Option<&str>,
        prefer_moderator: bool,
    ) -> Result<Option<AccountWithSecrets>> {
        if let Some(id) = account_id.filter(|s| !s.trim().is_empty()) {
            return self.store.get_account_with_secrets(id).await;
        }
        let accounts = self.store.list_accounts_with_secrets().await?;
        if prefer_moderator {
            if let Some(acc) = accounts
                .iter()
                .find(|a| a.account.is_default && a.account.role == AccountRole::Moderator)
            {
                return Ok(Some(acc.clone()));
            }
            if let Some(acc) = accounts
                .iter()
                .find(|a| a.account.role == AccountRole::Moderator)
            {
                return Ok(Some(acc.clone()));
            }
        }
        Ok(accounts
            .iter()
            .find(|a| a.account.is_default)
            .cloned()
            .or_else(|| accounts.into_iter().next()))
    }

    pub async fn auth_tuple(
        &self,
        account_id: Option<&str>,
        prefer_moderator: bool,
    ) -> Result<(String, String, Option<String>)> {
        match self.resolve_account(account_id, prefer_moderator).await? {
            Some(a) => Ok((a.account.id, a.bduss, a.stoken)),
            // 明确指定了账号却找不到时必须报错，绝不改用其他账号
            None if account_id.is_some_and(|s| !s.trim().is_empty()) => {
                Err(anyhow!("未找到指定的贴吧账号，请重新选择"))
            }
            None if self.config.fixture_mode => Ok((
                "demo-moderator".to_string(),
                "fixture-bduss".to_string(),
                Some("fixture-stoken".to_string()),
            )),
            None => Err(anyhow!("尚未绑定可用账号，请先添加贴吧账号")),
        }
    }

    /// 按目标贴吧解析执行吧务操作的账号凭据：
    /// 1. 明确指定 `account_id` 时严格使用该账号；
    /// 2. 未指定时优先使用该贴吧绑定的 `managed_by_account_id`，同时预热吧名缓存；
    /// 3. 否则回退到 `auth_tuple(None, prefer_moderator)`。
    pub async fn forum_auth_tuple(
        &self,
        fid: i64,
        account_id: Option<&str>,
        prefer_moderator: bool,
    ) -> Result<(String, String, Option<String>)> {
        if account_id.is_some_and(|s| !s.trim().is_empty()) {
            return self.auth_tuple(account_id, prefer_moderator).await;
        }
        if fid > 0
            && let Ok(Some(forum)) = self.store.get_forum(fid).await
        {
            self.tieba.seed_forum_name_cache(forum.fid, &forum.fname);
            if let Some(bound_id) = forum
                .managed_by_account_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                && let Ok(bound) = self.auth_tuple(Some(bound_id), prefer_moderator).await
            {
                return Ok(bound);
            }
        }
        self.auth_tuple(None, prefer_moderator).await
    }

    /// 浏览公开内容用的身份：一个账号都没有时以访客身份读取（账号与凭据为空），
    /// 指定了账号则严格使用该账号。
    pub async fn auth_tuple_or_guest(
        &self,
        account_id: Option<&str>,
    ) -> Result<(Option<String>, String, Option<String>)> {
        let explicit = account_id.is_some_and(|s| !s.trim().is_empty());
        if !explicit && !self.config.fixture_mode && self.store.list_accounts().await?.is_empty() {
            return Ok((None, String::new(), None));
        }
        let (id, bduss, stoken) = self.auth_tuple(account_id, false).await?;
        Ok((Some(id), bduss, stoken))
    }

    /// 读写分离读通道选号：优先选择未冷却的爬虫/采集小号，其次浏览号，最后默认账号，保护主吧务号少吃风控。
    pub async fn auth_tuple_for_read(
        &self,
        preferred: Option<&str>,
    ) -> Result<(String, String, Option<String>)> {
        if let Some(id) = preferred.filter(|s| !s.trim().is_empty()) {
            return self.auth_tuple(Some(id), false).await;
        }
        let accounts = self.store.list_accounts_with_secrets().await?;
        if accounts.is_empty() {
            if self.config.fixture_mode {
                return Ok((
                    "demo-moderator".to_string(),
                    "fixture-bduss".to_string(),
                    Some("fixture-stoken".to_string()),
                ));
            }
            return Err(anyhow!("尚未绑定可用账号，请先添加贴吧账号"));
        }

        let pick = |predicate: &dyn Fn(&AccountWithSecrets) -> bool| {
            accounts
                .iter()
                .find(|a| !self.risk_breaker.is_cooling_down(&a.account.id) && predicate(a))
        };

        let chosen = pick(&|a| a.account.role == AccountRole::Crawler)
            .or_else(|| pick(&|a| a.account.role == AccountRole::Reader))
            .or_else(|| pick(&|a| a.account.is_default))
            .or_else(|| {
                accounts
                    .iter()
                    .find(|a| !self.risk_breaker.is_cooling_down(&a.account.id))
            })
            .or_else(|| {
                accounts
                    .iter()
                    .find(|a| a.account.role == AccountRole::Crawler)
            })
            .or_else(|| {
                accounts
                    .iter()
                    .find(|a| a.account.role == AccountRole::Reader)
            })
            .or_else(|| accounts.iter().find(|a| a.account.is_default))
            .or_else(|| accounts.first())
            .ok_or_else(|| anyhow!("尚未绑定可用账号，请先添加贴吧账号"))?;
        Ok((
            chosen.account.id.clone(),
            chosen.bduss.clone(),
            chosen.stoken.clone(),
        ))
    }

    pub fn record_read_success(&self, account_id: &str) {
        if !account_id.is_empty() {
            self.risk_breaker.record_success(account_id);
            let me = self.clone();
            tokio::spawn(async move {
                me.persist_breakers().await;
            });
        }
    }

    pub fn record_read_error(&self, account_id: &str, err: &TiebaError) {
        if !account_id.is_empty()
            && err.is_rate_limited_or_risk()
            && let Some(cooldown) = self.risk_breaker.record_risk(account_id)
        {
            tracing::warn!(
                account_id = %account_id,
                cooldown_secs = cooldown.as_secs(),
                err = %err,
                "账号触发贴吧限流或风控，已自动进入冷却退避"
            );
            let me = self.clone();
            tokio::spawn(async move {
                me.persist_breakers().await;
            });
        }
    }


    pub(super) async fn update_account_svip_state(
        &self,
        account_id: &str,
        is_svip: bool,
        cached_accounts: &mut [Account],
    ) {
        let max_block_days = if is_svip { 90 } else { 10 };
        if let Err(err) = self.store.set_account_svip(account_id, is_svip).await {
            tracing::warn!(account_id = %account_id, is_svip, "回写账号会员自愈状态失败：{err}");
            return;
        }
        if let Some(acc) = cached_accounts.iter_mut().find(|a| a.id == account_id) {
            acc.is_svip = is_svip;
            acc.max_block_days = max_block_days;
        }
        self.user_card_cache.clear();
        self.ws.publish(WsEvent::AccountUpdated {
            account_id: account_id.to_string(),
            is_svip,
            max_block_days,
        });
        tracing::info!(account_id = %account_id, is_svip, max_block_days, "已根据封禁结果自动修正账号超级会员状态");
    }

    /// 启动后后台静默复核活跃但未标记为超级会员的账号资料，发现变更即落库并推送更新。
    pub async fn self_heal_account_svip_profiles(&self) {
        let accounts = match self.store.list_accounts_with_secrets().await {
            Ok(list) => list,
            Err(err) => {
                tracing::debug!("后台会员状态自愈读取账号列表失败：{err}");
                return;
            }
        };
        for mut item in accounts {
            if item.account.health != AccountHealth::Active || item.account.is_svip {
                continue;
            }
            let me = match self
                .tieba
                .get_self_info(&item.bduss, item.stoken.as_deref())
                .await
            {
                Ok(info) => info,
                Err(err) => {
                    tracing::debug!(account_id = %item.account.id, "后台会员状态自愈跳过：{err}");
                    continue;
                }
            };
            let svip_changed = me.is_svip != item.account.is_svip
                || me.max_block_days != item.account.max_block_days;
            let profile_changed = (!me.nick_name.is_empty() && me.nick_name != item.account.nick_name)
                || (!me.avatar_url.is_empty() && me.avatar_url != item.account.avatar_url);
            if !svip_changed && !profile_changed {
                continue;
            }
            item.account.is_svip = me.is_svip;
            item.account.max_block_days = me.max_block_days;
            if !me.nick_name.is_empty() {
                item.account.nick_name = me.nick_name;
            }
            if !me.avatar_url.is_empty() {
                item.account.avatar_url = me.avatar_url;
            }
            item.account.updated_at = Utc::now();
            if self
                .store
                .upsert_account(&item.account, &item.bduss, item.stoken.as_deref())
                .await
                .is_ok()
            {
                if svip_changed {
                    self.user_card_cache.clear();
                }
                self.ws.publish(WsEvent::AccountUpdated {
                    account_id: item.account.id.clone(),
                    is_svip: item.account.is_svip,
                    max_block_days: item.account.max_block_days,
                });
                tracing::info!(
                    account_id = %item.account.id,
                    is_svip = item.account.is_svip,
                    max_block_days = item.account.max_block_days,
                    "后台静默复核已更新账号资料与会员状态"
                );
            }
        }
    }
}

pub(super) fn is_svip_block_limit_error(err: &TiebaError) -> bool {
    let lower = err.to_string().to_ascii_lowercase();
    ["超级会员", "会员", "天数", "30天", "90天", "权限不足", "svip"]
        .iter()
        .any(|kw| lower.contains(kw))
}
