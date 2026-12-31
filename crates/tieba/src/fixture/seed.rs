use super::*;

pub(super) const SAMPLE: &str = include_str!("../../../../tests/fixtures/sample_tieba.json");
#[derive(Deserialize)]
pub(super) struct Recording {
    pub(super) self_id: i64,
    pub(super) is_svip: bool,
    pub(super) user_list: Vec<w::User>,
    #[serde(default)]
    pub(super) hidden_follow_user_ids: HashSet<i64>,
    pub(super) forums: Vec<RecordedForum>,
}
#[derive(Deserialize)]
pub(super) struct RecordedForum {
    pub(super) forum: Value,
    #[serde(default)]
    pub(super) user_levels: HashMap<i64, Value>,
    pub(super) bawu_team_list: Vec<w::Group>,
    pub(super) threads: Vec<RecordedThread>,
    pub(super) blocks: Vec<BanListEntry>,
    pub(super) appeal_list: Vec<Value>,
    pub(super) logs: Vec<BawuLogItem>,
}
#[derive(Deserialize)]
pub(super) struct RecordedThread {
    pub(super) thread: w::Thread,
    pub(super) post_list: Vec<w::Post>,
}

pub(super) struct Board {
    pub(super) info: Forum,
    pub(super) levels: HashMap<i64, UserForumFootprint>,
    pub(super) members: Vec<BawuMember>,
    pub(super) threads: Vec<ThreadDetail>,
    pub(super) blocks: Vec<BanListEntry>,
    pub(super) blacklist: Vec<ForumBlacklistEntry>,
    pub(super) appeals: Vec<UnblockAppeal>,
    pub(super) logs: Vec<BawuLogItem>,
    pub(super) deleted: HashSet<(i64, Option<i64>)>,
    pub(super) signed: HashSet<String>,
    pub(super) unfollowed: bool,
}
pub(super) struct State {
    pub(super) me: SelfInfo,
    pub(super) users: Vec<UserCard>,
    pub(super) followed_portraits: HashSet<String>,
    pub(super) hidden_follow_user_ids: HashSet<i64>,
    pub(super) boards: Vec<Board>,
    pub(super) feed_threads: Vec<ThreadDetail>,
    pub(super) qr: HashMap<String, QrLoginStatus>,
    pub(super) reply_error: Option<TiebaError>,
    pub(super) reply_calls: Vec<(i64, i64, String)>,
    pub(super) next_tid: i64,
    pub(super) next_pid: i64,
    pub(super) keyword_items: HashMap<i64, Vec<KeywordIdentifyItem>>,
}

impl FixtureTiebaClient {
    /// 注入回帖模拟错误（用于测试风控/验证码/删帖/禁言等停机路径）。
    pub async fn set_reply_error(&self, err: Option<TiebaError>) {
        self.state.write().await.reply_error = err;
    }

    /// 获取已记录的模拟回帖调用 `(fid, tid, content)`。
    pub async fn reply_calls(&self) -> Vec<(i64, i64, String)> {
        self.state.read().await.reply_calls.clone()
    }

    /// 清空已记录的模拟回帖调用。
    pub async fn clear_reply_calls(&self) {
        self.state.write().await.reply_calls.clear();
    }

    /// 在测试中向指定帖子追加一条模拟楼层（便于验证增量同步）。
    pub async fn append_mock_post(
        &self,
        fid: i64,
        tid: i64,
        author_portrait: &str,
        author_name: &str,
        content: &str,
    ) -> Result<i64> {
        let mut s = self.state.write().await;
        let pid = s.next_pid;
        s.next_pid += 1;
        let b = s.board_mut(fid)?;
        let Some(detail) = b.threads.iter_mut().find(|t| t.thread.tid == tid) else {
            return Err(TiebaError::NotFound("帖子"));
        };
        let next_floor = detail.posts.iter().map(|p| p.floor).max().unwrap_or(0) + 1;
        detail.posts.push(PostItem {
            pid,
            tid,
            fid,
            floor: next_floor,
            author: AuthorBrief {
                portrait: author_portrait.to_string(),
                user_id: 0,
                tieba_uid: 0,
                user_name: author_name.to_string(),
                nick_name: author_name.to_string(),
                avatar_url: fixture_user_avatar(author_portrait, author_name),
                level: 1,
                ip_location: "北京".to_string(),
                is_bawu: false,
                local_note: None,
            },
            content: content.to_string(),
            images: Vec::new(),
            videos: Vec::new(),
            create_time: Utc::now().timestamp(),
            agree_num: 0,
            sub_comment_num: 0,
            comments: Vec::new(),
            is_thread_author: author_portrait == detail.thread.author.portrait,
            badges: Vec::new(),
            display_mode: DisplayMode::Normal,
        });
        detail.thread.reply_num += 1;
        detail.total_pages = detail.posts.len().div_ceil(30).max(1) as u32;
        Ok(pid)
    }

    /// 修改模拟帖子作者（便于测试本人帖/非本人帖权限边界）。
    pub async fn set_thread_author(&self, fid: i64, tid: i64, portrait: &str, nick_name: &str) {
        let mut s = self.state.write().await;
        if let Ok(b) = s.board_mut(fid)
            && let Some(detail) = b.threads.iter_mut().find(|t| t.thread.tid == tid)
        {
            detail.thread.author.portrait = portrait.to_string();
            detail.thread.author.nick_name = nick_name.to_string();
        }
    }

    /// 将当前账号在指定贴吧的角色改为指定值（便于测试非管辖吧/权限丧失）。
    pub async fn set_forum_role(&self, fid: i64, role: BawuRole) {
        let mut s = self.state.write().await;
        let me_id = s.me.user_id;
        let me_portrait = s.me.portrait.clone();
        if let Ok(b) = s.board_mut(fid) {
            b.info.bawu_role = role;
            if role == BawuRole::None {
                b.members.retain(|m| m.user_id != me_id && m.portrait != me_portrait);
            } else if let Some(m) = b
                .members
                .iter_mut()
                .find(|m| m.user_id == me_id || m.portrait == me_portrait)
            {
                m.role = role;
            }
        }
    }
}

pub(super) fn paginate<T>(items: impl IntoIterator<Item = T>, p: u32, size: usize) -> Result<Page<T>> {
    if p == 0 {
        return Err(TiebaError::Invalid("页码无效"));
    }
    let mut items: Vec<_> = items
        .into_iter()
        .skip((p as usize - 1).saturating_mul(size))
        .take(size + 1)
        .collect();
    let has_more = items.len() > size;
    items.truncate(size);
    Ok(Page { items, has_more })
}

impl Board {
    pub(super) fn visible(&self) -> impl Iterator<Item = &ThreadDetail> {
        self.threads
            .iter()
            .filter(|d| !self.deleted.contains(&(d.thread.tid, None)))
    }
    pub(super) fn posts<'a>(&'a self, d: &'a ThreadDetail) -> impl Iterator<Item = &'a PostItem> {
        d.posts
            .iter()
            .filter(|p| !self.deleted.contains(&(p.tid, Some(p.pid))))
    }
    pub(super) fn has_comment(&self, tid: i64, cid: i64) -> bool {
        !self.deleted.contains(&(tid, Some(cid)))
    }
    pub(super) fn summary(&self, d: &ThreadDetail) -> ThreadSummary {
        let mut t = d.thread.clone();
        let hidden = d.posts.len() - self.posts(d).count();
        t.reply_num = (t.reply_num - hidden as i64).max(0);
        t
    }
    pub(super) fn log(&mut self, operator: String, kind: &str, target: String, action: &str, detail: String) {
        self.logs.insert(
            0,
            BawuLogItem {
                id: uuid::Uuid::new_v4().to_string(),
                log_type: kind.into(),
                operator,
                target,
                action: action.into(),
                detail,
                operated_at: Utc::now().timestamp(),
            },
        )
    }
}
impl State {
    pub(super) fn board(&self, fid: i64) -> Result<&Board> {
        self.boards
            .iter()
            .find(|f| f.info.fid == fid)
            .ok_or(TiebaError::NotFound("贴吧"))
    }
    pub(super) fn board_mut(&mut self, fid: i64) -> Result<&mut Board> {
        self.boards
            .iter_mut()
            .find(|f| f.info.fid == fid)
            .ok_or(TiebaError::NotFound("贴吧"))
    }
    pub(super) fn manage(&mut self, fid: i64) -> Result<&mut Board> {
        let f = self
            .boards
            .iter_mut()
            .find(|f| f.info.fid == fid)
            .ok_or(TiebaError::NotFound("贴吧"))?;
        if !matches!(f.info.bawu_role, BawuRole::Admin | BawuRole::Manager) {
            return Err(TiebaError::remote(403));
        }
        Ok(f)
    }
    pub(super) fn thread(&self, tid: i64) -> Result<(&Board, &ThreadDetail)> {
        self.boards
            .iter()
            .find_map(|f| f.visible().find(|d| d.thread.tid == tid).map(|d| (f, d)))
            .ok_or(TiebaError::NotFound("帖子"))
    }
    pub(super) fn feed_thread(&self, tid: i64) -> Option<&ThreadDetail> {
        self.feed_threads.iter().find(|t| t.thread.tid == tid)
    }
    pub(super) fn lookup(&self, query: &str) -> Result<&UserCard> {
        let find = match parse_user_target(query)? {
            UserTarget::Portrait(p) => self.users.iter().find(|u| u.portrait == p),
            UserTarget::UserName(n) => self
                .users
                .iter()
                .find(|u| u.user_name == n)
                .or_else(|| self.users.iter().find(|u| u.nick_name == n)),
            UserTarget::TiebaUid(id) => self.users.iter().find(|u| u.tieba_uid == id),
            UserTarget::Numeric(id) => self
                .users
                .iter()
                .find(|u| u.tieba_uid == id)
                .or_else(|| self.users.iter().find(|u| u.user_id == id)),
            UserTarget::Thread { tid, pid } => {
                let (board, d) = self.thread(tid)?;
                let a = match pid {
                    Some(pid) => {
                        &board
                            .posts(d)
                            .find(|p| p.pid == pid)
                            .ok_or(TiebaError::NotFound("楼层"))?
                            .author
                    }
                    None => &d.thread.author,
                };
                self.users.iter().find(|u| u.user_id == a.user_id)
            }
        };
        find.ok_or(TiebaError::NotFound("用户"))
    }
    pub(super) fn history(&self, u: &UserCard, p: u32) -> Result<Vec<ContentSnapshot>> {
        let posts = if u.is_hide_posts {
            vec![]
        } else {
            Self::snapshots(u, self.boards.iter(), "remote")
        };
        Ok(paginate(posts, p, 20)?.items)
    }
    pub(super) fn snapshots<'a>(
        u: &UserCard,
        boards: impl Iterator<Item = &'a Board>,
        source: &str,
    ) -> Vec<ContentSnapshot> {
        let mut list = vec![];
        for f in boards {
            for d in f.visible() {
                for post in f.posts(d) {
                    let mut add = |cid: Option<i64>, content: &str, ts: i64| {
                        list.push(ContentSnapshot {
                            id: match cid {
                                Some(cid) => format!("{}:{}:c:{cid}", post.fid, post.tid),
                                None => format!("{}:{}:p:{}", post.fid, post.tid, post.pid),
                            },
                            fid: post.fid,
                            fname: f.info.fname.clone(),
                            tid: post.tid,
                            pid: Some(post.pid),
                            cid,
                            floor: Some(post.floor),
                            portrait: u.portrait.clone(),
                            author_name: u.nick_name.clone(),
                            title: d.thread.title.clone(),
                            content: content.into(),
                            images: if cid.is_none() {
                                post.images.iter().map(|m| m.origin_url.clone()).collect()
                            } else {
                                vec![]
                            },
                            source: source.into(),
                            created_at: DateTime::from_timestamp(ts, 0).unwrap_or_default(),
                        });
                    };
                    if post.author.user_id == u.user_id {
                        add(None, &post.content, post.create_time)
                    }
                    for c in &post.comments {
                        if c.author.user_id == u.user_id {
                            add(Some(c.cid), &c.content, c.create_time)
                        }
                    }
                }
            }
        }
        list.sort_by_key(|s| std::cmp::Reverse(s.created_at));
        list
    }
}

impl Default for FixtureTiebaClient {
    fn default() -> Self {
        Self::new()
    }
}
impl FixtureTiebaClient {
    pub fn new() -> Self {
        Self::with_guard(TestWriteGuard::from_env())
    }
    pub fn with_guard(guard: TestWriteGuard) -> Self {
        Self::from_json(SAMPLE, guard).expect("内置贴吧样本格式无效")
    }
    pub fn from_json(json: &str, guard: TestWriteGuard) -> Result<Self> {
        let recording: Recording =
            serde_json::from_str(json).map_err(|_| TiebaError::Protocol("回放样本"))?;
        let mut users = recording
            .user_list
            .iter()
            .map(|raw| {
                let mut u = parse::card(raw)?;
                // 仅离线合成回放样本沿用历史夹具标记模拟隐藏主页；线上真实协议由 `/c/u/feed/userpost` JSON 的 `hide_post` 精确判定。
                if raw.priv_sets.as_ref().is_some_and(|p| p.post == 3) {
                    u.is_hide_posts = true;
                }
                Ok(u)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut followed_portraits = HashSet::new();
        for (idx, u) in users.iter_mut().enumerate() {
            u.avatar_url = fixture_user_avatar(&u.portrait, &u.nick_name);
            if u.total_agree_num == 0 {
                u.total_agree_num = ((u.user_id.abs() % 500) + 128) * 3;
            }
            if u.sex == 0 {
                u.sex = match (idx + 1) % 3 {
                    1 => 1,
                    2 => 2,
                    _ => 0,
                };
            }
            if u.user_id != recording.self_id && followed_portraits.len() < 2 {
                followed_portraits.insert(u.portrait.clone());
                u.is_followed = true;
            }
        }
        let u = users
            .iter()
            .find(|u| u.user_id == recording.self_id)
            .ok_or(TiebaError::NotFound("回放账号"))?;
        let me = SelfInfo {
            user_id: u.user_id,
            tieba_uid: u.tieba_uid,
            user_name: u.user_name.clone(),
            nick_name: u.nick_name.clone(),
            portrait: u.portrait.clone(),
            avatar_url: u.avatar_url.clone(),
            is_svip: recording.is_svip,
            max_block_days: if recording.is_svip { 90 } else { 10 },
        };
        let mut boards = Vec::new();
        for f in recording.forums {
            let mut info = parse::forum(&f.forum)?;
            if info.avatar_url.is_empty() || info.avatar_url.contains("images.example.org") {
                info.avatar_url = fixture_forum_badge(info.fid, &info.fname);
            }
            let members = parse::team(&f.bawu_team_list);
            info.bawu_role = role_for(&members, me.user_id, &me.portrait);
            let mut threads = vec![];
            for t in f.threads {
                if let Some(mut thread) =
                    parse::thread(&t.thread, info.fid, &info.fname, &recording.user_list)
                {
                    patch_author_avatar(&mut thread.author);
                    inset_media(&mut thread.images);
                    let mut posts: Vec<PostItem> = t
                        .post_list
                        .iter()
                        .map(|p| {
                            let mut post = parse::post(p, &thread, &recording.user_list);
                            patch_author_avatar(&mut post.author);
                            inset_media(&mut post.images);
                            for c in &mut post.comments {
                                patch_author_avatar(&mut c.author);
                            }
                            post
                        })
                        .collect();
                    // 为 3021 帖子补充跨页楼层（共 65 楼 / 3 页），便于验证 locate_pid 跨页定位
                    if thread.tid == 3021
                        && let Some(template) = posts.last().cloned()
                        && let Some(alt_user) = users.iter().find(|u| u.portrait == "tb.1.dusk").or_else(|| users.first())
                    {
                        let base_floor = posts.len() as i64 + 1;
                        let base_time = template.create_time;
                        for floor in base_floor..=65 {
                            let pid = 302100 + floor;
                            let mut p = template.clone();
                            p.pid = pid;
                            p.floor = floor;
                            p.is_thread_author = false;
                            p.content = format!("第 {floor} 楼：环湖晚霞真舒服，周末约骑算我一个。");
                            p.images.clear();
                            p.comments.clear();
                            p.sub_comment_num = 0;
                            p.create_time = base_time + floor * 60;
                            p.author = AuthorBrief {
                                portrait: alt_user.portrait.clone(),
                                user_id: alt_user.user_id,
                                tieba_uid: alt_user.tieba_uid,
                                user_name: alt_user.user_name.clone(),
                                nick_name: alt_user.nick_name.clone(),
                                avatar_url: alt_user.avatar_url.clone(),
                                level: template.author.level.max(3),
                                ip_location: "浙江".to_string(),
                                is_bawu: false,
                                local_note: None,
                            };
                            if floor == 65 {
                                p.sub_comment_num = 1;
                                p.comments.push(CommentItem {
                                    cid: 3021651,
                                    pid,
                                    tid: thread.tid,
                                    author: p.author.clone(),
                                    content: "已收到，周六早八点东门集合。".to_string(),
                                    create_time: p.create_time + 120,
                                    reply_to_portrait: None,
                                    reply_to_name: None,
                                    badges: Vec::new(),
                                });
                            }
                            posts.push(p);
                        }
                        thread.reply_num = posts.len().saturating_sub(1) as i64;
                    }
                    let total_pages = posts.len().div_ceil(30).max(1) as u32;
                    let demo_video = if threads.is_empty() {
                        let cover = posts
                            .first()
                            .and_then(|p| p.images.first())
                            .map(|m| m.origin_url.clone())
                            .unwrap_or_default();
                        let v = VideoMedia {
                            url: "https://tb-video.bdstatic.com/tieba-smallvideo-transcode-crf/demo-fixture.mp4".to_string(),
                            cover_url: cover,
                            duration: Some(18),
                            width: Some(1280),
                            height: Some(720),
                        };
                        if let Some(first) = posts.first_mut() {
                            first.videos.push(v.clone());
                        }
                        Some(v)
                    } else {
                        None
                    };
                    threads.push(ThreadDetail {
                        thread,
                        posts,
                        video: demo_video,
                        page: 1,
                        total_pages,
                        has_more: total_pages > 1,
                    });
                }
            }
            let mut levels = HashMap::new();
            for (id, record) in f.user_levels {
                if let Some(mut fp) = dossier::forum_level(&record, info.fid, &info.fname) {
                    fp.avatar_url.clone_from(&info.avatar_url);
                    fp.bawu_role = role_for(&members, id, "");
                    levels.insert(id, fp);
                }
            }
            boards.push(Board {
                info,
                levels,
                members,
                threads,
                blocks: f.blocks,
                blacklist: Vec::new(),
                appeals: f
                    .appeal_list
                    .iter()
                    .map(parse::appeal)
                    .collect::<Result<_>>()?,
                logs: f.logs,
                deleted: HashSet::new(),
                signed: HashSet::new(),
                unfollowed: false,
            });
        }
        Ok(Self {
            guard,
            state: Arc::new(RwLock::new(State {
                me,
                users,
                followed_portraits,
                hidden_follow_user_ids: recording.hidden_follow_user_ids,
                boards,
                feed_threads: fixture_feed_threads(),
                qr: HashMap::new(),
                reply_error: None,
                reply_calls: Vec::new(),
                next_tid: 8_000_001,
                next_pid: 9_000_001,
                keyword_items: HashMap::new(),
            })),
        })
    }
}
