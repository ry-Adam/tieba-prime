use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use thiserror::Error;
use tieba_prime_domain::*;

pub type Result<T> = std::result::Result<T, TiebaError>;

/// 读请求调度车道：交互浏览优先，后台同步/巡检/导出/扫描限速隔离。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadLane {
    #[default]
    Interactive,
    Background,
}

tokio::task_local! {
    static CURRENT_READ_LANE: ReadLane;
}

pub fn current_read_lane() -> ReadLane {
    CURRENT_READ_LANE
        .try_with(|lane| *lane)
        .unwrap_or(ReadLane::Interactive)
}

pub async fn with_read_lane<F: std::future::Future>(lane: ReadLane, fut: F) -> F::Output {
    CURRENT_READ_LANE.scope(lane, fut).await
}

pub async fn with_background_read_lane<F: std::future::Future>(fut: F) -> F::Output {
    with_read_lane(ReadLane::Background, fut).await
}

/// 单吧签到结果（不含任何敏感凭据）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SignForumOutcome {
    pub status: SignForumStatus,
    pub exp_gain: i64,
    pub continuous_days: i64,
    pub rank: i64,
    pub message: String,
}

#[derive(Debug, Clone, Error)]
pub enum TiebaError {
    #[error(transparent)]
    Guard(#[from] crate::TestGuardError),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("{0}")]
    Permission(&'static str),
    #[error("{0}")]
    Auth(&'static str),
    #[error("未找到{0}")]
    NotFound(&'static str),
    #[error("无法解析贴吧返回的{0}")]
    Protocol(&'static str),
    #[error("贴吧请求失败（{0}）")]
    Network(&'static str),
    #[error("{message}（错误码 {code}）")]
    Remote {
        code: i64,
        message: Cow<'static, str>,
    },
    /// 触发安全限制后的主动暂停；期间不会再向贴吧发送请求
    #[error("贴吧提示操作过于频繁，已暂停刷新，请约 {} 分钟后再试", .retry_after_secs.div_ceil(60).max(1))]
    CoolingDown { retry_after_secs: u64 },
}

fn sanitize_remote_error_msg(code: i64, raw: &str) -> Option<String> {
    let mut plain = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            c if c.is_control() => plain.push(' '),
            c => plain.push(c),
        }
    }
    let cleaned = plain
        .split_whitespace()
        .filter(|tok| {
            let lower = tok.to_ascii_lowercase();
            !lower.starts_with("http://") && !lower.starts_with("https://")
        })
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = cleaned
        .trim()
        .trim_matches(|c: char| matches!(c, '。' | '.' | '!' | '！' | ':' | '：' | ';' | '；'));
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == code.to_string() || trimmed.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "error"
            | "failed"
            | "fail"
            | "unknown"
            | "unknown error"
            | "system error"
            | "server error"
            | "internal error"
            | "invalid"
            | "ok"
            | "success"
            | "null"
            | "none"
    ) {
        return None;
    }
    const MAX_CHARS: usize = 80;
    if trimmed.chars().count() > MAX_CHARS {
        let mut s: String = trimmed.chars().take(MAX_CHARS).collect();
        s.push('…');
        Some(s)
    } else {
        Some(trimmed.to_string())
    }
}

impl TiebaError {
    pub fn remote_msg(code: i64, message: impl Into<Cow<'static, str>>) -> Self {
        Self::Remote {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn remote(code: i64) -> Self {
        Self::remote_with_msg(code, "")
    }

    pub(crate) fn remote_with_msg(code: i64, raw_msg: &str) -> Self {
        let curated: Option<&'static str> = match code {
            1 | 401 | 110001 | 110002 => Some("登录状态失效，请重新登录"),
            403 | 230007 => Some("没有执行此操作的权限"),
            429 | 220001 => Some("操作过于频繁，请稍后再试"),
            404 | 4 | 310002 | 310004 => Some("内容不存在或已被删除"),
            310003 => Some("帖子已锁定，无法回复"),
            300003 | 230008 | 310010 | 340003 => Some("当前账号在该吧被禁言或封禁，无法回复"),
            40 | 340006 | 2150040 | 220034 | 1990055 => Some("需要在贴吧完成安全验证"),
            _ => None,
        };
        let message = match curated {
            Some(msg) => Cow::Borrowed(msg),
            None => match sanitize_remote_error_msg(code, raw_msg) {
                Some(sanitized) => Cow::Owned(sanitized),
                None => Cow::Borrowed("贴吧未能完成此操作"),
            },
        };
        Self::Remote { code, message }
    }

    /// 判断是否为限流、验证码或风控类错误，用于触发账号级冷却退避。
    pub fn is_rate_limited_or_risk(&self) -> bool {
        match self {
            Self::Remote { code, message } => {
                matches!(*code, 40 | 429 | 220001 | 340006 | 2150040 | 220034 | 1990055)
                    || message.contains("验证码")
                    || message.contains("频繁")
                    || message.contains("安全验证")
                    || message.contains("风控")
            }
            Self::Network(message) | Self::Invalid(message) | Self::Protocol(message) => {
                message.contains("验证码") || message.contains("频繁") || message.contains("风控")
            }
            _ => false,
        }
    }

    /// 判断是否为禁言、封禁或权限丧失错误。
    pub fn is_muted_or_forbidden(&self) -> bool {
        match self {
            Self::Permission(_) => true,
            Self::Remote { code, message } => {
                matches!(*code, 403 | 230007 | 300003 | 230008 | 310010 | 340003)
                    || message.contains("禁言")
                    || message.contains("封禁")
                    || message.contains("没有执行此操作的权限")
                    || message.contains("暂无权限")
                    || message.contains("暂无操作权限")
                    || message.contains("暂无发帖权限")
                    || message.contains("暂无回复权限")
                    || message.contains("暂无管理权限")
            }
            Self::Invalid(message) | Self::Protocol(message) => {
                message.contains("禁言") || message.contains("封禁")
            }
            _ => false,
        }
    }

    /// 是否证明了「目标确实不存在或已锁定」（区别于网络异常等暂时失败）
    pub fn is_not_found(&self) -> bool {
        is_definitive_not_found(self)
    }

    /// 判断是否为帖子已删除、不存在或已锁定错误。
    pub fn is_thread_deleted_or_locked(&self) -> bool {
        match self {
            Self::Remote { code, message } => {
                matches!(*code, 4 | 404 | 310002 | 310003 | 310004)
                    || message.contains("已删除")
                    || message.contains("已被删除")
                    || message.contains("不存在")
                    || message.contains("帖子已锁定")
                    || message.contains("主题已锁定")
                    || message.contains("此贴已锁定")
                    || message.contains("此帖已锁定")
                    || message.contains("该帖已锁定")
                    || message.contains("该贴已锁定")
                    || message.contains("已锁贴")
                    || message.contains("已锁帖")
            }
            Self::NotFound(_) => true,
            _ => false,
        }
    }

    /// 判断是否为未登录或登录凭据失效错误。
    pub fn is_auth_expired(&self) -> bool {
        match self {
            Self::Auth(_) => true,
            Self::Remote { code, message } => {
                matches!(*code, 1 | 401 | 110001 | 110002)
                    || message.contains("未登录")
                    || message.contains("登录失效")
                    || message.contains("登录状态失效")
                    || message.contains("登录已过期")
                    || message.contains("登录状态已过期")
                    || message.contains("会话已过期")
                    || message.contains("凭据已过期")
                    || message.contains("身份已过期")
                    || message.contains("授权已过期")
            }
            Self::Invalid(message) | Self::Protocol(message) => {
                message.contains("未登录")
                    || message.contains("登录失效")
                    || message.contains("登录状态失效")
                    || message.contains("登录已过期")
                    || message.contains("登录状态已过期")
                    || message.contains("会话已过期")
                    || message.contains("凭据已过期")
                    || message.contains("身份已过期")
                    || message.contains("授权已过期")
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeywordIdentifyItem {
    pub thread_id: i64,
    pub post_id: i64,
    pub sub_post_id: i64,
    /// 1 = 主题帖, 2 = 回复楼层, 3 = 楼中楼
    pub item_type: i32,
    pub title: String,
    pub content: String,
    pub author_name: String,
    pub author_portrait: String,
    pub create_time: String,
    pub keywords: Vec<String>,
    pub deal_status: i32,
    pub deal_type: i32,
    pub operator_name: String,
    pub raw_deal_info: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeywordIdentifyPage {
    pub items: Vec<KeywordIdentifyItem>,
    pub has_more: bool,
    pub total: i64,
    pub page: u32,
    pub tbs: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeywordAutoConfig {
    pub keywords_list: Vec<String>,
    pub low_keywords_list: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeywordCommitItem {
    /// 1 = 主题帖, 2 = 回复楼层, 3 = 楼中楼
    pub item_type: i32,
    pub thread_id: i64,
    pub post_id: i64,
    pub sub_post_id: i64,
    pub keywords: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SelfInfo {
    pub user_id: i64,
    pub tieba_uid: i64,
    pub user_name: String,
    pub nick_name: String,
    pub portrait: String,
    pub avatar_url: String,
    pub is_svip: bool,
    pub max_block_days: u32,
}
#[derive(Clone, Debug)]
pub struct BawuMember {
    pub user_id: i64,
    pub portrait: String,
    pub user_name: String,
    pub nick_name: String,
    pub role: BawuRole,
}
/// 吧务身份核对结果。核对失败与「确认不是吧务」必须严格区分。
#[derive(Clone, Debug)]
pub enum ModeratorCheck {
    Confirmed(BawuRole),
    /// 网络或接口异常，结论未知；调用方应保留已有身份
    Failed(TiebaError),
}

impl ModeratorCheck {
    pub fn confirmed_role(&self) -> Option<BawuRole> {
        match self {
            Self::Confirmed(role) => Some(*role),
            Self::Failed(_) => None,
        }
    }
}

/// 吧内帖子流查询参数（支撑真精华 `is_good`/`cid` 与原生分区 `generalTabList`）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForumThreadsQuery {
    pub is_good: bool,
    pub cid: Option<i32>,
    pub tab_id: Option<i64>,
    pub tab_type: Option<i32>,
    pub tab_name: Option<String>,
    pub is_general_tab: Option<bool>,
}

/// 主题帖楼层排序方式（对应贴吧 `PbPageReqIdl.DataReq.r`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PostSort {
    /// 正序（`r = 0`）
    #[default]
    Asc = 0,
    /// 倒序（`r = 1`）
    Desc = 1,
    /// 热门（`r = 2`）
    Hot = 2,
}

impl PostSort {
    pub const fn as_wire_r(self) -> i32 {
        self as i32
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
            Self::Hot => "hot",
        }
    }

    pub fn from_query(sort: Option<&str>, reverse: Option<bool>) -> Self {
        match sort.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("hot") | Some("2") => Self::Hot,
            Some("desc") | Some("reverse") | Some("1") => Self::Desc,
            Some("asc") | Some("0") => Self::Asc,
            None if reverse == Some(true) => Self::Desc,
            _ => Self::Asc,
        }
    }
}

/// 吧内帖子流响应（附带同次响应解析出的 `ForumFeedMeta`）
#[derive(Debug, Clone)]
pub struct ForumFeedResult {
    pub page: Page<ThreadSummary>,
    pub meta: Option<tieba_prime_domain::ForumFeedMeta>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub has_more: bool,
}

/// 凭据仅交给账号服务存储，不能序列化或打印到日志。
pub struct LoginCredentials {
    pub bduss: String,
    pub stoken: Option<String>,
}
pub struct QrLoginPoll {
    pub session: QrLoginSession,
    pub credentials: Option<LoginCredentials>,
}

/// 公开用户面板信息（来自 `https://tieba.baidu.com/home/get/panel?id={portrait}`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserPanelInfo {
    pub portrait: String,
    pub user_name: String,
    pub nick_name: String,
}

#[async_trait]
#[allow(clippy::too_many_arguments)]
pub trait TiebaGateway: Send + Sync {
    async fn get_self_info(&self, bduss: &str, stoken: Option<&str>) -> Result<SelfInfo>;
    async fn qr_login_start(&self) -> Result<QrLoginSession>;
    async fn qr_login_poll(&self, sign: &str) -> Result<QrLoginPoll>;
    async fn resolve_forum(&self, fname: &str, bduss: &str, stoken: Option<&str>) -> Result<Forum>;
    /// 按编号解析贴吧详情（`/c/f/forum/getforumdetail`），可解析任意未关注吧的真实吧名与元信息。
    async fn get_forum_detail(&self, _fid: i64, _bduss: &str) -> Result<Forum> {
        Err(TiebaError::Invalid("当前连接方式不支持按编号查询贴吧"))
    }
    async fn get_follow_forums(&self, bduss: &str) -> Result<Vec<Forum>>;
    async fn get_bawu_info(&self, fid: i64) -> Result<Vec<BawuMember>>;
    async fn get_threads(
        &self,
        fid: i64,
        fname: &str,
        page: u32,
        sort: i32,
        bduss: &str,
    ) -> Result<Page<ThreadSummary>>;

    /// 带真实精华 (`is_good`/`cid`) 与原生分区 (`generalTabList`) 参数拉取吧内帖子流。
    /// 默认回退到 `get_threads`，以便测试 stub 无需逐一实现。
    async fn get_threads_with_query(
        &self,
        fid: i64,
        fname: &str,
        page: u32,
        sort: i32,
        _query: &ForumThreadsQuery,
        bduss: &str,
    ) -> Result<ForumFeedResult> {
        let p = self.get_threads(fid, fname, page, sort, bduss).await?;
        Ok(ForumFeedResult {
            page: p,
            meta: None,
        })
    }
    async fn get_posts(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
        bduss: &str,
    ) -> Result<ThreadDetail>;
    /// 按指定排序（正序 / 倒序 / 热门）拉取主题帖楼层。
    /// 默认回退到 `get_posts`，以便测试 stub 无需逐一实现。
    async fn get_posts_sorted(
        &self,
        tid: i64,
        page: u32,
        lz_only: bool,
        _sort: PostSort,
        bduss: &str,
    ) -> Result<ThreadDetail> {
        self.get_posts(tid, page, lz_only, bduss).await
    }
    async fn get_comments(
        &self,
        tid: i64,
        pid: i64,
        page: u32,
        bduss: &str,
    ) -> Result<Page<CommentItem>>;
    async fn resolve_user(&self, query: &str, bduss: &str) -> Result<UserCard>;
    async fn get_user_posts(
        &self,
        portrait_or_uid: &str,
        page: u32,
        bduss: &str,
    ) -> Result<Vec<ContentSnapshot>>;
    async fn block(
        &self,
        bduss: &str,
        fid: i64,
        fname: &str,
        portrait: &str,
        day: u32,
        reason: &str,
        flag_mode: LoopBanFlagMode,
    ) -> Result<()>;
    async fn unblock(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        user_id: i64,
        portrait: &str,
    ) -> Result<()>;
    async fn get_blocks(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BanListEntry>>;
    /// 按用户名/昵称关键词搜索贴吧封禁名单（默认回退到 `get_blocks`，便于回放与测试桩复用）。
    async fn search_blocks(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        word: &str,
        page: u32,
    ) -> Result<Vec<BanListEntry>> {
        let _ = word;
        self.get_blocks(bduss, stoken, fid, page).await
    }
    async fn del_thread(&self, bduss: &str, stoken: Option<&str>, fid: i64, tid: i64)
    -> Result<()>;
    async fn del_post(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()>;
    async fn recover_thread(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
    ) -> Result<()>;
    async fn recover_post(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        tid: i64,
        pid: i64,
    ) -> Result<()>;
    async fn get_unblock_appeals(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<UnblockAppeal>>;
    async fn handle_unblock_appeals(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        appeal_ids: &[i64],
        refuse: bool,
    ) -> Result<()>;
    async fn get_bawu_postlogs(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>>;
    async fn get_bawu_userlogs(
        &self,
        bduss: &str,
        stoken: Option<&str>,
        fid: i64,
        page: u32,
    ) -> Result<Vec<BawuLogItem>>;
    /// 多源用户搜索（精确 + 模糊昵称 / tieba_uid / portrait）
    async fn search_users(&self, _query: &str, _bduss: &str) -> Result<Vec<UserSearchItem>> {
        Ok(vec![])
    }
    /// 通过全站帖子正文中的 `@/回复` 锚点（`<a portrait="..." class="at">昵称</a>`）与作者字段反查目标昵称对应的候选 portrait。
    /// 返回 `(portrait, matched_nickname, is_exact)` 列表。
    async fn discover_portraits_by_nickname(
        &self,
        _nickname: &str,
        _bduss: Option<&str>,
    ) -> Result<Vec<(String, String, bool)>> {
        Ok(Vec::new())
    }
    /// 与 `discover_portraits_by_nickname` 相同，但允许并发通道通过 `external_exact_hit`
    /// 通知已经命中精确昵称/用户名，从而跳过第二条 `回复 {nickname}` 兜底检索。
    async fn discover_portraits_by_nickname_with_exact_hint(
        &self,
        nickname: &str,
        bduss: Option<&str>,
        external_exact_hit: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<Vec<(String, String, bool)>> {
        let _ = external_exact_hit;
        self.discover_portraits_by_nickname(nickname, bduss).await
    }
    /// 获取目标用户的公开关注贴吧（若对方隐藏关注则返回空 Vec）
    async fn get_user_follow_forums(
        &self,
        _portrait: &str,
        _user_id: i64,
        _bduss: &str,
    ) -> Result<Vec<UserForumFootprint>> {
        Ok(vec![])
    }
    /// 定向检测目标用户在指定贴吧的等级、关注与吧务信息（突破隐藏关注列表）
    async fn probe_user_forum_level(
        &self,
        _fid: i64,
        _fname: &str,
        _portrait: &str,
        _bduss: &str,
    ) -> Result<Option<UserForumFootprint>> {
        Ok(None)
    }
    /// 在指定贴吧内按用户名补充检索公开历史发言（突破隐藏主页动态）
    async fn search_user_posts_in_forum(
        &self,
        _fid: i64,
        _fname: &str,
        _user_name: &str,
        _bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        Ok(vec![])
    }
    /// 核对指定用户在某贴吧的吧务身份；查询失败返回 `Failed`，绝不当作「不是吧务」
    async fn check_moderator(&self, fid: i64, user_id: i64, portrait: &str) -> ModeratorCheck {
        match self.get_bawu_info(fid).await {
            Ok(members) => ModeratorCheck::Confirmed(role_for(&members, user_id, portrait)),
            Err(err) => ModeratorCheck::Failed(err),
        }
    }
    /// 解析贴吧并附带吧务核对结果。未登录时可正常解析公开贴吧，身份确认为普通吧友。
    async fn resolve_forum_checked(
        &self,
        fname: &str,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<(Forum, ModeratorCheck)> {
        let forum = self.resolve_forum(fname, bduss, stoken).await?;
        let role = forum.bawu_role;
        Ok((forum, ModeratorCheck::Confirmed(role)))
    }
    /// 当前账号的未读消息汇总。`force_refresh` 仅由缓存层使用。
    async fn get_message_unread(
        &self,
        _bduss: &str,
        _force_refresh: bool,
    ) -> Result<MessageUnreadSummary> {
        Err(TiebaError::Invalid("当前连接方式不支持读取消息"))
    }
    /// 「回复我的」列表。`force_refresh` 仅由缓存层使用。
    async fn get_reply_me(
        &self,
        _bduss: &str,
        _page: u32,
        _force_refresh: bool,
    ) -> Result<TiebaMessagePage> {
        Err(TiebaError::Invalid("当前连接方式不支持读取消息"))
    }
    /// 「@我的」列表。`force_refresh` 仅由缓存层使用。
    async fn get_at_me(
        &self,
        _bduss: &str,
        _page: u32,
        _force_refresh: bool,
    ) -> Result<TiebaMessagePage> {
        Err(TiebaError::Invalid("当前连接方式不支持读取消息"))
    }
    /// 私信联系人列表（纯 HTTPS JSON 接口，跨桌面与安卓通用）。
    async fn get_private_contacts(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _offset: u32,
    ) -> Result<PrivateMessageContactsResponse> {
        Err(TiebaError::Invalid("当前连接方式不支持读取私信"))
    }
    /// 指定会话的历史私信。`cursor <= 0` 时直接返回空列表。
    async fn get_private_messages(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _self_uid: i64,
        _chat_uid: i64,
        _cursor: i64,
    ) -> Result<PrivateMessageHistoryResponse> {
        Err(TiebaError::Invalid("当前连接方式不支持读取私信"))
    }
    /// 将指定私信会话标记为已读。
    async fn mark_private_read(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _self_uid: i64,
        _chat_uid: i64,
    ) -> Result<()> {
        Err(TiebaError::Invalid("当前连接方式不支持标记私信已读"))
    }
    /// 单个贴吧签到（优先 App 接口，Web 兜底；风控/失效原样返回绝不绕过）。
    async fn sign_forum(
        &self,
        _fid: i64,
        _fname: &str,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<SignForumOutcome> {
        Err(TiebaError::Invalid("当前连接方式不支持签到"))
    }
    /// 批量签到前一次性拉取全量关注吧与已签状态快照（`/c/f/forum/getforumlist`）。
    async fn get_forum_list_for_sign(&self, _bduss: &str) -> Result<SignForumListSnapshot> {
        Err(TiebaError::Invalid("当前连接方式不支持读取签到关注列表"))
    }
    /// 批量极速一键签到（`/c/c/forum/msign`）。
    /// 注意：返回类型为 `tieba_prime_domain::sign::SignForumOutcome`，避免与旧单吧 `gateway::SignForumOutcome` 冲突。
    async fn msign_forums(
        &self,
        _fids: &[i64],
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<Vec<tieba_prime_domain::sign::SignForumOutcome>> {
        Err(TiebaError::Invalid("当前连接方式不支持批量签到"))
    }
    /// 贴吧真实关注数 / 贴子数 / 主题数 / 分类页签兜底读取（`getFrsData`）。
    async fn get_forum_meta_fallback(
        &self,
        _fname: &str,
        _bduss: Option<&str>,
    ) -> Result<Option<(i64, i64, i64, Vec<ForumNavTab>)>> {
        Ok(None)
    }
    /// 吧内或全站帖子/回复检索（`/c/s/searchpost`）。
    async fn search_posts(
        &self,
        _word: &str,
        _fname: Option<&str>,
        _only_thread: bool,
        _page: u32,
        _rn: u32,
        _bduss: Option<&str>,
    ) -> Result<ForumSearchPage> {
        Err(TiebaError::Invalid("当前连接方式不支持搜索帖子"))
    }
    /// 官方手机端风格纯净「首页个性化推荐流」（`/c/f/excellent/personalized`，零广告/零直播）。
    async fn get_personalized_feed(
        &self,
        _bduss: Option<&str>,
        _load_type: u8,
        _page: u32,
        _rn: u32,
    ) -> Result<PersonalizedFeedPage> {
        Err(TiebaError::Invalid("当前连接方式不支持读取首页推荐"))
    }
    /// 官方「点赞我的」提醒列表（`/c/u/feed/agreeme`）。
    async fn get_agree_messages(&self, _bduss: &str, _page: u32) -> Result<TiebaAgreePage> {
        Err(TiebaError::Invalid("当前连接方式不支持读取点赞提醒"))
    }
    /// 官方收藏帖子列表（`/c/f/post/threadstore`）。
    async fn get_official_bookmarks(
        &self,
        _bduss: &str,
        _offset: u32,
        _rn: u32,
    ) -> Result<OfficialBookmarkPage> {
        Err(TiebaError::Invalid("当前连接方式不支持读取官方收藏"))
    }
    /// 发送私信（上游受限时诚实降级并附带网页直达地址）。
    async fn send_private_message(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _chat_uid: i64,
        _content: &str,
    ) -> Result<SendPrivateMessageResponse> {
        Err(TiebaError::Invalid("当前连接方式不支持发送私信"))
    }
    /// 精华帖设置或取消（需大吧主权限）。
    async fn set_thread_good(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _fname: &str,
        _tid: i64,
        _cancel: bool,
    ) -> Result<()> {
        Err(TiebaError::Invalid("当前连接方式不支持加精操作"))
    }
    /// 置顶帖设置或取消（需大吧主权限）。
    async fn set_thread_top(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _fname: &str,
        _tid: i64,
        _cancel: bool,
    ) -> Result<()> {
        Err(TiebaError::Invalid("当前连接方式不支持置顶操作"))
    }
    /// 吧务回收站列表（仅本吧吧务可查）。
    async fn get_recycle_bin(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _page: u32,
    ) -> Result<Page<RecycleBinItem>> {
        Ok(Page {
            items: Vec::new(),
            has_more: false,
        })
    }
    /// 贴吧级吧务黑名单列表。
    async fn get_blacklist(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _page: u32,
    ) -> Result<Page<ForumBlacklistEntry>> {
        Ok(Page {
            items: Vec::new(),
            has_more: false,
        })
    }
    /// 加入贴吧级吧务黑名单。
    async fn add_blacklist(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _user_id: i64,
        _portrait: &str,
    ) -> Result<()> {
        Err(TiebaError::Invalid("当前连接方式不支持贴吧黑名单"))
    }
    /// 移出贴吧级吧务黑名单。
    async fn remove_blacklist(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _user_id: i64,
        _portrait: &str,
    ) -> Result<()> {
        Err(TiebaError::Invalid("当前连接方式不支持贴吧黑名单"))
    }
    /// 原生吧内 / 全站搜帖。
    async fn search_threads(
        &self,
        _query: &str,
        _fid: Option<i64>,
        _fname: Option<&str>,
        _sort: ThreadSearchSort,
        _page: u32,
        _only_thread: bool,
        _bduss: &str,
    ) -> Result<Page<ThreadSearchResultItem>> {
        Ok(Page {
            items: Vec::new(),
            has_more: false,
        })
    }
    /// 取消关注指定贴吧。
    async fn unfollow_forum(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
        _fid: i64,
        _fname: &str,
    ) -> Result<()> {
        Err(TiebaError::Invalid("当前连接方式不支持取关贴吧"))
    }
    /// 在指定帖子下发表回复（返回新生成的 pid）。
    async fn reply_thread(
        &self,
        _fid: i64,
        _fname: &str,
        _tid: i64,
        _content: &str,
        _bduss: &str,
        _stoken: &str,
    ) -> Result<i64> {
        Err(TiebaError::Invalid("当前连接方式不支持回复帖子"))
    }
    /// 在指定贴吧发布新主题帖。
    async fn create_thread(
        &self,
        _fid: i64,
        _fname: &str,
        _title: &str,
        _content: &str,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<CreateThreadResult> {
        Err(TiebaError::Invalid("当前连接方式不支持发布新帖"))
    }
    /// 帖内原生点赞 / 取消点赞（主楼 pid 为 None 或 0，楼层 is_comment=false，楼中楼 is_comment=true）。
    async fn agree(
        &self,
        _fid: i64,
        _tid: i64,
        _pid: Option<i64>,
        _is_comment: bool,
        _cancel: bool,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<AgreeResult> {
        Err(TiebaError::Invalid("当前连接方式不支持点赞操作"))
    }
    /// 帖内原生回帖或回复指定楼层 / 楼中楼（保留原有 `reply_thread` 兼容调用方）。
    async fn reply_post(
        &self,
        _fid: i64,
        _fname: &str,
        _tid: i64,
        _content: &str,
        _quote_id: Option<i64>,
        _floor_num: Option<u32>,
        _reply_uid: Option<i64>,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<ReplyThreadResult> {
        Err(TiebaError::Invalid("当前连接方式不支持回复帖子"))
    }
    /// 吧内原生关注或取关贴吧。
    async fn set_forum_follow(
        &self,
        _fid: i64,
        _fname: &str,
        _follow: bool,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<ForumFollowResult> {
        Err(TiebaError::Invalid("当前连接方式不支持关注或取关贴吧"))
    }
    /// 全站原生搜吧。
    async fn search_forums(
        &self,
        _query: &str,
        _bduss: Option<&str>,
    ) -> Result<Vec<ForumSearchItem>> {
        Err(TiebaError::Invalid("当前连接方式不支持搜吧"))
    }
    /// 贴吧热点榜（按排名升序，最多 30 条）。
    async fn get_hot_topics(&self, _bduss: Option<&str>) -> Result<Vec<HotTopicItem>> {
        Err(TiebaError::Invalid("当前连接方式不支持查看贴吧热点"))
    }
    /// 热点话题详情：话题简介、热议贴与相关讨论吧。
    async fn get_hot_topic_detail(
        &self,
        _topic_name: &str,
        _topic_id: Option<i64>,
        _page: u32,
        _bduss: Option<&str>,
    ) -> Result<HotTopicDetail> {
        Err(TiebaError::Invalid("当前连接方式不支持查看贴吧热点"))
    }
    /// 真·全站公开历史发言补全（严格核验作者身份防串人）。
    async fn search_user_posts_global(
        &self,
        _user_name: &str,
        _nick_name: &str,
        _portrait: &str,
        _bduss: &str,
    ) -> Result<Vec<ContentSnapshot>> {
        Ok(Vec::new())
    }
    /// 查询公开用户面板 `https://tieba.baidu.com/home/get/panel?id={portrait}`，
    /// 还原资料页返回 `name == "-"` 的真实用户名（带短时缓存，严禁调用已废/403 旧接口）。
    async fn get_user_panel(
        &self,
        _portrait: &str,
        _bduss: &str,
    ) -> Result<Option<UserPanelInfo>> {
        Ok(None)
    }
    /// 轻量查询用户头像标识：优先按用户编号查主资料，查不到再按用户名查公开面板。
    /// 供封禁名单等不下发 `portrait` 的列表补查；`Ok(None)` 表示上游确实没有。
    async fn lookup_user_portrait(
        &self,
        _user_id: i64,
        _user_name: &str,
        _bduss: &str,
    ) -> Result<Option<String>> {
        Ok(None)
    }
    /// 通过 `tieba_uid` 回查真实用户名（`/c/u/user/getUserByTiebaUid` 兜底）。
    async fn lookup_user_name_by_tieba_uid(
        &self,
        _tieba_uid: i64,
        _bduss: &str,
    ) -> Result<Option<String>> {
        Ok(None)
    }
    /// 判断目标用户主页动态是否被服务端明确隐藏（`/c/u/feed/userpost` 返回 `hide_post == 1 && post_list.is_empty()`）。
    async fn check_user_posts_hidden(&self, _portrait_or_uid: &str, _bduss: &str) -> Result<bool> {
        Ok(false)
    }
    /// 获取用户关注列表（`/c/u/follow/page`，支持匿名或带登录态）。
    async fn get_user_follows(
        &self,
        _user_id: i64,
        _page: u32,
        _bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        Ok(Page {
            items: Vec::new(),
            has_more: false,
        })
    }
    /// 获取用户粉丝列表（`/c/u/fans/page`，支持匿名或带登录态）。
    async fn get_user_fans(
        &self,
        _user_id: i64,
        _page: u32,
        _bduss: Option<&str>,
    ) -> Result<Page<UserSearchItem>> {
        Ok(Page {
            items: Vec::new(),
            has_more: false,
        })
    }
    /// 关注或取消关注指定用户（受测试白名单保护）。
    async fn follow_user(
        &self,
        _bduss: &str,
        _target_portrait: &str,
        _follow: bool,
    ) -> Result<()> {
        Err(TiebaError::Invalid("当前环境不支持关注或取消关注用户"))
    }
    /// 获取官方通知（吧主通知 / 吧广播 / 站务消息 / 系统消息）。
    async fn get_official_notices(
        &self,
        _bduss: &str,
        _stoken: Option<&str>,
    ) -> Result<OfficialNoticesPage> {
        Ok(OfficialNoticesPage::default())
    }
    /// 获取吧内关键词识别结果列表（`history == false` 为待处理，`true` 为历史记录）。
    #[allow(clippy::too_many_arguments)]
    async fn list_keyword_results(
        &self,
        _fid: i64,
        _page: u32,
        _rn: u32,
        _item_type: i32,
        _keywords: &[String],
        _history: bool,
        _time_days: Option<u32>,
        _auth_bduss: &str,
        _auth_stoken: Option<&str>,
    ) -> Result<KeywordIdentifyPage> {
        Err(TiebaError::Invalid("当前连接方式不支持读取关键词识别结果"))
    }
    /// 获取吧内自动管理关键词配置（含普通关键词与低危关键词）。
    async fn get_keyword_auto_config(
        &self,
        _fid: i64,
        _auth_bduss: &str,
        _auth_stoken: Option<&str>,
    ) -> Result<KeywordAutoConfig> {
        Err(TiebaError::Invalid("当前连接方式不支持读取关键词配置"))
    }
    /// 批量处理吧内关键词识别结果（`deal_type`: 1=通过, 2=提醒/警告, 3=删除；`call_from`: 1=待处理, 2=历史）。
    #[allow(clippy::too_many_arguments)]
    async fn commit_keyword_results(
        &self,
        _fid: i64,
        _deal_type: i32,
        _call_from: i32,
        _items: &[KeywordCommitItem],
        _del_reason: Option<&str>,
        _auth_bduss: &str,
        _auth_stoken: Option<&str>,
    ) -> Result<()> {
        Err(TiebaError::Invalid("当前连接方式不支持处理关键词识别结果"))
    }
    /// 主动失效某个帖子的读取缓存（回帖后刷新可见）。
    fn invalidate_thread_cache(&self, _tid: i64) {}
    /// 回填本地已知的 fid -> fname 映射，避免重复查询贴吧详情。
    fn seed_forum_name_cache(&self, _fid: i64, _fname: &str) {}
    /// 清空只读缓存（登出 / 删除账号时调用）。
    fn clear_read_cache(&self) {}
    /// 失效指定贴吧关联缓存。
    fn invalidate_forum_cache(&self, _fid: i64) {}
    /// 失效指定用户关联缓存。
    fn invalidate_user_cache(&self, _portrait: &str, _user_id: Option<i64>) {}
}

pub fn loop_ban_flag(day: u32, mode: LoopBanFlagMode) -> Result<u8> {
    if !(1..=90).contains(&day) {
        return Err(TiebaError::Invalid("封禁天数应在 1 至 90 天之间"));
    }
    Ok(match mode {
        LoopBanFlagMode::Auto => u8::from(!matches!(day, 1 | 3 | 10)),
        LoopBanFlagMode::ForceStandard => 0,
        LoopBanFlagMode::ForceSvip => 1,
    })
}

/// 按封禁天数、通道模式与账号超级会员能力统一预检，返回实际 `is_loop_ban` 标记。
pub fn validate_block_request(day: u32, mode: LoopBanFlagMode, is_svip: bool) -> Result<u8> {
    let flag = loop_ban_flag(day, mode)?;
    if flag == 1 && !is_svip {
        return Err(match mode {
            LoopBanFlagMode::Auto if day <= 10 => TiebaError::Invalid(
                "普通账号仅支持 1、3、10 天标准封禁；自定义天数需要超级会员",
            ),
            LoopBanFlagMode::ForceSvip => {
                TiebaError::Invalid("当前账号未开通超级会员，不能使用会员封禁通道")
            }
            _ => TiebaError::Invalid("当前账号未开通超级会员，封禁天数上限为 10 天"),
        });
    }
    Ok(flag)
}

/// 封禁剩余时间详情：原封禁天数、预计解封时间戳、剩余秒数、向上取整剩余天数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemainingBlockInfo {
    pub total_days: Option<u32>,
    pub end_time: Option<i64>,
    pub remaining_secs: Option<i64>,
    pub days_left: Option<u32>,
}

/// 按封禁开始时间戳与原始封禁天数计算剩余时间详情（已过期或缺少时间戳时优雅降级）。
pub fn remaining_block_info(entry: &BanListEntry, now_ts: i64) -> RemainingBlockInfo {
    let total_days = (entry.day > 0).then_some(entry.day);
    if entry.day == 0 || entry.block_time <= 0 {
        return RemainingBlockInfo {
            total_days,
            end_time: None,
            remaining_secs: None,
            days_left: None,
        };
    }
    let expires_at = entry
        .block_time
        .saturating_add(i64::from(entry.day).saturating_mul(86_400));
    let remaining_secs = expires_at.saturating_sub(now_ts);
    if remaining_secs <= 0 {
        return RemainingBlockInfo {
            total_days,
            end_time: Some(expires_at),
            remaining_secs: None,
            days_left: None,
        };
    }
    let days_left =
        ((remaining_secs.saturating_add(86_399)) / 86_400).min(i64::from(entry.day)) as u32;
    RemainingBlockInfo {
        total_days,
        end_time: Some(expires_at),
        remaining_secs: Some(remaining_secs),
        days_left: Some(days_left),
    }
}

/// 按封禁开始时间戳与原始封禁天数计算剩余天数（向上取整，已过期返回 `None`）。
pub fn remaining_block_days(entry: &BanListEntry, now_ts: i64) -> Option<u32> {
    remaining_block_info(entry, now_ts).days_left
}

pub(crate) fn is_definitive_not_found(err: &TiebaError) -> bool {
    matches!(
        err,
        TiebaError::NotFound(_) | TiebaError::Remote { code: 4 | 404, .. }
    )
}

/// 在同名贴吧候选（去“吧”/加“吧”）间选择结果。
/// 若其中一侧为暂时性失败（如超时、网络错误、限流），不悄悄退回到另一侧（可能是空吧）。
pub(crate) fn select_forum_candidate(a: Result<Forum>, b: Result<Forum>) -> Result<Forum> {
    match (a, b) {
        (Ok(a), Ok(b)) => Ok(if prefer_forum(&b) > prefer_forum(&a) {
            b
        } else {
            a
        }),
        (Ok(f), Err(e)) | (Err(e), Ok(f)) => {
            if is_definitive_not_found(&e) {
                Ok(f)
            } else {
                Err(e)
            }
        }
        (Err(e1), Err(e2)) => {
            if is_definitive_not_found(&e1) && !is_definitive_not_found(&e2) {
                Err(e2)
            } else {
                Err(e1)
            }
        }
    }
}

pub(crate) fn forum_names(name: &str) -> Result<[String; 2]> {
    let name = name.trim();
    if name.is_empty() {
        return Err(TiebaError::Invalid("请输入吧名"));
    }
    let base = name
        .strip_suffix('吧')
        .filter(|s| !s.is_empty())
        .unwrap_or(name);
    Ok([base.into(), format!("{base}吧")])
}

pub(crate) fn prefer_forum(f: &Forum) -> (bool, bool, i64, i64) {
    (
        f.post_num > 0 || f.member_num > 0,
        f.bawu_role != BawuRole::None,
        f.member_num,
        f.post_num,
    )
}

pub(crate) fn role_for(members: &[BawuMember], id: i64, portrait: &str) -> BawuRole {
    members
        .iter()
        .filter(|m| (id > 0 && m.user_id == id) || (!portrait.is_empty() && m.portrait == portrait))
        .map(|m| m.role)
        .max_by_key(|r| match r {
            BawuRole::Admin => 3,
            BawuRole::Manager => 2,
            BawuRole::Assistant => 1,
            BawuRole::None => 0,
        })
        .unwrap_or(BawuRole::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn sample_forum(fid: i64, member_num: i64, post_num: i64, bawu_role: BawuRole) -> Forum {
        Forum {
            fid,
            fname: format!("f{fid}"),
            avatar_url: String::new(),
            slogan: String::new(),
            member_num,
            post_num,
            thread_num: 0,
            nav_tabs: Vec::new(),
            bawu_role,
            mod_check_status: ModCheckStatus::Confirmed,
            managed_by_account_id: None,
            is_pinned: false,
            patrol_enabled: false,
            active_preset_id: None,
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn validate_block_request_rejects_non_svip_custom_day() {
        assert_eq!(validate_block_request(1, LoopBanFlagMode::Auto, false).unwrap(), 0);
        assert_eq!(validate_block_request(3, LoopBanFlagMode::Auto, false).unwrap(), 0);
        assert_eq!(validate_block_request(10, LoopBanFlagMode::Auto, false).unwrap(), 0);
        assert!(validate_block_request(2, LoopBanFlagMode::Auto, false).is_err());
        assert!(validate_block_request(30, LoopBanFlagMode::Auto, false).is_err());
        assert!(validate_block_request(1, LoopBanFlagMode::ForceSvip, false).is_err());
        assert_eq!(validate_block_request(2, LoopBanFlagMode::Auto, true).unwrap(), 1);
        assert_eq!(validate_block_request(90, LoopBanFlagMode::Auto, true).unwrap(), 1);
        assert_eq!(
            validate_block_request(90, LoopBanFlagMode::ForceStandard, false).unwrap(),
            0
        );
    }

    #[test]
    fn remaining_block_days_computes_from_timestamp() {
        let entry = BanListEntry {
            user_id: 1,
            user_name: "u".into(),
            nick_name: "n".into(),
            portrait: "tb.1.u".into(),
            day: 10,
            block_time: 1_000_000,
        };
        assert_eq!(remaining_block_days(&entry, 1_000_000), Some(10));
        assert_eq!(remaining_block_days(&entry, 1_000_000 + 86_400), Some(9));
        assert_eq!(remaining_block_days(&entry, 1_000_000 + 9 * 86_400 + 1), Some(1));
        assert_eq!(remaining_block_days(&entry, 1_000_000 + 10 * 86_400), None);
        assert_eq!(remaining_block_days(&entry, 1_000_000 + 12 * 86_400), None);

        let info = remaining_block_info(&entry, 1_000_000 + 3_600);
        assert_eq!(info.total_days, Some(10));
        assert_eq!(info.end_time, Some(1_000_000 + 10 * 86_400));
        assert_eq!(info.remaining_secs, Some(10 * 86_400 - 3_600));
        assert_eq!(info.days_left, Some(10));

        let expired = remaining_block_info(&entry, 1_000_000 + 10 * 86_400 + 5);
        assert_eq!(expired.total_days, Some(10));
        assert_eq!(expired.end_time, Some(1_000_000 + 10 * 86_400));
        assert_eq!(expired.remaining_secs, None);
        assert_eq!(expired.days_left, None);
    }

    #[test]
    fn select_forum_candidate_does_not_pick_empty_on_transient_error() {
        let empty = sample_forum(2, 0, 0, BawuRole::None);
        let active = sample_forum(1, 1000, 5000, BawuRole::Admin);

        // 暂时失败（网络超时）时绝不退回到空吧
        let res = select_forum_candidate(
            Err(TiebaError::Network("连接超时")),
            Ok(empty.clone()),
        );
        assert!(matches!(res, Err(TiebaError::Network(_))));

        // 明确不存在时可以选用另一有效候选
        let res = select_forum_candidate(Err(TiebaError::NotFound("贴吧")), Ok(active.clone()));
        assert_eq!(res.unwrap().fid, 1);

        let res = select_forum_candidate(Ok(active.clone()), Err(TiebaError::remote(404)));
        assert_eq!(res.unwrap().fid, 1);

        // 两个都成功时优先活跃吧
        let res = select_forum_candidate(Ok(empty), Ok(active));
        assert_eq!(res.unwrap().fid, 1);

        // 两个都失败时优先返回暂时性错误
        let res = select_forum_candidate(
            Err(TiebaError::NotFound("贴吧")),
            Err(TiebaError::remote(429)),
        );
        assert!(matches!(res, Err(TiebaError::Remote { code: 429, .. })));
    }

    #[test]
    fn error_classifiers_identify_risk_and_auth_failures() {
        for code in [40, 429, 220001, 340006] {
            let err = TiebaError::remote(code);
            assert!(err.is_rate_limited_or_risk(), "code {code} should be risk");
            assert!(!err.is_auth_expired(), "code {code} should not be auth");
        }
        assert!(TiebaError::remote_msg(999999, "请输入验证码").is_rate_limited_or_risk());
        assert!(TiebaError::remote_msg(999999, "请求过于频繁").is_rate_limited_or_risk());

        for code in [1, 401, 110001, 110002] {
            let err = TiebaError::remote(code);
            assert!(err.is_auth_expired(), "code {code} should be auth expired");
            assert!(!err.is_rate_limited_or_risk(), "code {code} should not be risk");
        }
        assert!(TiebaError::remote_msg(999999, "当前未登录").is_auth_expired());
        assert!(TiebaError::Invalid("登录失效，请重新扫码").is_auth_expired());

        // 权限不足 / 不存在 / 普通网络超时不应误判
        assert!(!TiebaError::remote(403).is_auth_expired());
        assert!(!TiebaError::remote(403).is_rate_limited_or_risk());
        assert!(!TiebaError::remote(404).is_auth_expired());
        assert!(!TiebaError::Network("连接超时").is_rate_limited_or_risk());
    }

    #[test]
    fn is_muted_or_forbidden_does_not_misclassify_empty_state_hints() {
        for msg in ["暂无", "暂无数据", "暂无内容", "暂无记录", "暂无搜索结果"] {
            let err = TiebaError::remote_msg(1001, msg);
            assert!(
                !err.is_muted_or_forbidden(),
                "empty-state message `{msg}` must not be treated as muted/forbidden"
            );
        }
        for msg in [
            "暂无权限",
            "暂无操作权限",
            "暂无发帖权限",
            "暂无回复权限",
            "暂无管理权限",
            "没有执行此操作的权限",
            "账号已被禁言",
            "账号已被封禁",
        ] {
            let err = TiebaError::remote_msg(1001, msg);
            assert!(
                err.is_muted_or_forbidden(),
                "permission message `{msg}` should be treated as muted/forbidden"
            );
        }
    }

    #[test]
    fn remote_with_msg_preserves_sanitized_baidu_reason() {
        let preserved = TiebaError::remote_with_msg(
            1211068,
            "<b>无权对该吧务执行操作</b> https://tieba.baidu.com/help ",
        );
        assert_eq!(
            preserved.to_string(),
            "无权对该吧务执行操作（错误码 1211068）"
        );
        assert_eq!(
            TiebaError::remote_with_msg(1211068, "failed").to_string(),
            "贴吧未能完成此操作（错误码 1211068）"
        );
        assert_eq!(
            TiebaError::remote_with_msg(1211068, "1211068").to_string(),
            "贴吧未能完成此操作（错误码 1211068）"
        );
    }

    #[test]
    fn keyword_identify_types_roundtrip_serde() {
        let page = KeywordIdentifyPage {
            items: vec![KeywordIdentifyItem {
                thread_id: 100,
                post_id: 200,
                sub_post_id: 300,
                item_type: 3,
                title: "标题".into(),
                content: "正文".into(),
                author_name: "作者".into(),
                author_portrait: "tb.1.abc".into(),
                create_time: "2026-12-31".into(),
                keywords: vec!["广告".into()],
                deal_status: 0,
                deal_type: 0,
                operator_name: String::new(),
                raw_deal_info: String::new(),
            }],
            has_more: true,
            total: 1,
            page: 1,
            tbs: Some("tbs123".into()),
        };
        let encoded = serde_json::to_string(&page).unwrap();
        let decoded: KeywordIdentifyPage = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, page);
    }

    #[test]
    fn error_classifiers_avoid_false_positives_on_unrelated_messages() {
        let qr_expired = TiebaError::remote_msg(400001, "二维码已过期");
        assert!(!qr_expired.is_auth_expired());

        let login_expired = TiebaError::remote_msg(400001, "登录已过期，请重新登录");
        assert!(login_expired.is_auth_expired());

        let acct_locked = TiebaError::remote_msg(400001, "账号已锁定");
        assert!(!acct_locked.is_thread_deleted_or_locked());

        let thread_locked = TiebaError::remote_msg(400001, "帖子已锁定");
        assert!(thread_locked.is_thread_deleted_or_locked());
    }
}
