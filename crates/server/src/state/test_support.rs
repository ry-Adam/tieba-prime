//! Shared test gateway and state constructor for unit tests.

use super::*;

#[cfg(test)]
#[derive(Default)]
pub(crate) struct W1cMockGateway {
    pub fail_bawu: std::sync::atomic::AtomicBool,
    pub fail_probe_level: std::sync::atomic::AtomicBool,
    pub del_thread_called: std::sync::atomic::AtomicBool,
    pub del_post_pids: std::sync::Mutex<Vec<i64>>,
    pub del_order: std::sync::Mutex<Vec<String>>,
    pub unfollowed: std::sync::Mutex<Vec<i64>>,
    pub user_posts: std::sync::Mutex<Vec<ContentSnapshot>>,
    pub follow_forums: std::sync::Mutex<Vec<Forum>>,
    /// `lookup_user_portrait` 收到过的 uid；uid 666 固定返回错误
    pub portrait_lookups: std::sync::Mutex<Vec<i64>>,
    pub search_blocks_entries: std::sync::Mutex<Vec<BanListEntry>>,
    pub search_blocks_words: std::sync::Mutex<Vec<String>>,
}

#[cfg(test)]
#[async_trait::async_trait]
impl TiebaGateway for W1cMockGateway {
    async fn lookup_user_portrait(
        &self,
        user_id: i64,
        _user_name: &str,
        _bduss: &str,
    ) -> tieba_prime_tieba::Result<Option<String>> {
        self.portrait_lookups.lock().unwrap().push(user_id);
        if user_id == 666 {
            return Err(TiebaError::Protocol("portrait"));
        }
        Ok(Some(format!("tb.1.p{user_id}")))
    }
    async fn qr_login_start(&self) -> tieba_prime_tieba::Result<QrLoginSession> {
        Err(TiebaError::Protocol("unused"))
    }
    async fn qr_login_poll(
        &self,
        _sign: &str,
    ) -> tieba_prime_tieba::Result<tieba_prime_tieba::QrLoginPoll> {
        Err(TiebaError::Protocol("unused"))
    }
    async fn get_self_info(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> tieba_prime_tieba::Result<tieba_prime_tieba::SelfInfo> {
        Ok(tieba_prime_tieba::SelfInfo {
            user_id: 100,
            tieba_uid: 1000,
            user_name: "me_test".to_string(),
            nick_name: "me".to_string(),
            portrait: "tb.1.me".to_string(),
            avatar_url: String::new(),
            is_svip: false,
            max_block_days: 10,
        })
    }
    async fn get_follow_forums(&self, _b: &str) -> tieba_prime_tieba::Result<Vec<Forum>> {
        Ok(self.follow_forums.lock().unwrap().clone())
    }
    async fn resolve_forum(
        &self,
        _fname: &str,
        _b: &str,
        _s: Option<&str>,
    ) -> tieba_prime_tieba::Result<Forum> {
        Err(TiebaError::Protocol("unused"))
    }
    async fn unfollow_forum(
        &self,
        _b: &str,
        _s: Option<&str>,
        fid: i64,
        _fname: &str,
    ) -> tieba_prime_tieba::Result<()> {
        self.unfollowed.lock().unwrap().push(fid);
        Ok(())
    }
    async fn get_threads(
        &self,
        _fid: i64,
        _f: &str,
        _p: u32,
        _sort: i32,
        _b: &str,
    ) -> tieba_prime_tieba::Result<tieba_prime_tieba::Page<ThreadSummary>> {
        Ok(tieba_prime_tieba::Page {
            items: vec![],
            has_more: false,
        })
    }
    async fn get_posts(
        &self,
        _t: i64,
        _p: u32,
        _l: bool,
        _b: &str,
    ) -> tieba_prime_tieba::Result<ThreadDetail> {
        Err(TiebaError::Protocol("unused"))
    }
    async fn get_comments(
        &self,
        _t: i64,
        _pid: i64,
        _p: u32,
        _b: &str,
    ) -> tieba_prime_tieba::Result<tieba_prime_tieba::Page<CommentItem>> {
        Ok(tieba_prime_tieba::Page {
            items: vec![],
            has_more: false,
        })
    }
    async fn get_user_posts(
        &self,
        _portrait: &str,
        page: u32,
        _b: &str,
    ) -> tieba_prime_tieba::Result<Vec<ContentSnapshot>> {
        if page > 1 {
            return Ok(vec![]);
        }
        Ok(self.user_posts.lock().unwrap().clone())
    }
    async fn get_bawu_info(
        &self,
        _fid: i64,
    ) -> tieba_prime_tieba::Result<Vec<tieba_prime_tieba::BawuMember>> {
        if self.fail_bawu.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(TiebaError::Protocol("network timeout"));
        }
        Ok(vec![])
    }
    async fn resolve_user(
        &self,
        _target: &str,
        _b: &str,
    ) -> tieba_prime_tieba::Result<tieba_prime_domain::UserCard> {
        Err(TiebaError::Protocol("unused"))
    }
    async fn get_recycle_bin(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<tieba_prime_tieba::Page<RecycleBinItem>> {
        Ok(tieba_prime_tieba::Page {
            items: vec![],
            has_more: false,
        })
    }
    async fn block(
        &self,
        _b: &str,
        _fid: i64,
        _fname: &str,
        _portrait: &str,
        _day: u32,
        _reason: &str,
        _flag_mode: LoopBanFlagMode,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn unblock(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _uid: i64,
        _portrait: &str,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn get_blocks(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<BanListEntry>> {
        Ok(vec![])
    }
    async fn search_blocks(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        word: &str,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<BanListEntry>> {
        self.search_blocks_words
            .lock()
            .unwrap()
            .push(word.to_string());
        Ok(self.search_blocks_entries.lock().unwrap().clone())
    }
    async fn del_thread(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        tid: i64,
    ) -> tieba_prime_tieba::Result<()> {
        self.del_thread_called
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.del_order.lock().unwrap().push(format!("thread:{tid}"));
        Ok(())
    }
    async fn del_post(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _tid: i64,
        pid: i64,
    ) -> tieba_prime_tieba::Result<()> {
        self.del_post_pids.lock().unwrap().push(pid);
        self.del_order.lock().unwrap().push(format!("post:{pid}"));
        Ok(())
    }
    async fn recover_thread(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _tid: i64,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn recover_post(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _tid: i64,
        _pid: i64,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn get_unblock_appeals(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<UnblockAppeal>> {
        Ok(vec![])
    }
    async fn handle_unblock_appeals(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _appeal_ids: &[i64],
        _refuse: bool,
    ) -> tieba_prime_tieba::Result<()> {
        Ok(())
    }
    async fn get_bawu_postlogs(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<BawuLogItem>> {
        Ok(vec![])
    }
    async fn get_bawu_userlogs(
        &self,
        _b: &str,
        _s: Option<&str>,
        _fid: i64,
        _p: u32,
    ) -> tieba_prime_tieba::Result<Vec<BawuLogItem>> {
        Ok(vec![])
    }
    async fn probe_user_forum_level(
        &self,
        fid: i64,
        fname: &str,
        _portrait: &str,
        _bduss: &str,
    ) -> tieba_prime_tieba::Result<Option<UserForumFootprint>> {
        if self
            .fail_probe_level
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(TiebaError::Protocol("probe timeout"));
        }
        Ok(Some(UserForumFootprint {
            fid,
            fname: fname.to_string(),
            avatar_url: String::new(),
            is_follow: Some(true),
            level: 5,
            level_name: "LV5".to_string(),
            post_count: 0,
            sign_days: None,
            bawu_role: BawuRole::None,
            sources: vec![FootprintSource::ProbedLevel],
            last_active_at: None,
        }))
    }
}

#[cfg(test)]
pub(crate) async fn test_make_state(gateway: Arc<dyn TiebaGateway>) -> (AppState, String) {
    let cfg = ServerConfig {
        fixture_mode: false,
        database_url: "sqlite::memory:".to_string(),
        ..Default::default()
    };
    let mut state = AppState::init(cfg).await.expect("init test state");
    state.tieba = gateway;
    let acc_id = "acc-test".to_string();
    let now = Utc::now();
    let acc = Account {
        id: acc_id.clone(),
        label: "测试号".to_string(),
        role: AccountRole::Moderator,
        user_id: 100,
        tieba_uid: 1000,
        user_name: "me_test".to_string(),
        nick_name: "me".to_string(),
        portrait: "tb.1.me".to_string(),
        avatar_url: String::new(),
        is_svip: false,
        max_block_days: 10,
        health: AccountHealth::Active,
        has_stoken: true,
        is_default: true,
        created_at: now,
        updated_at: now,
    };
    state
        .store
        .upsert_account(&acc, "mock-bduss", Some("mock-stoken"))
        .await
        .unwrap();
    (state, acc_id)
}
