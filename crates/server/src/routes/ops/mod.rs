//! Round 7 REST API 路由集合：
//! 1. 全账号签到引擎（严格北京时间 UTC+8 幂等、遇风控/失效即停机）
//! 2. 大吧主与吧务闭环（加精/置顶、回收站批量恢复、两阶段清空违规者、贴吧黑名单及跨吧同步、统计与防公式注入 CSV 导出）
//! 3. 整帖本地防吞存档（Markdown / 安全 CSP HTML / JSON）、原生搜帖、本地收藏夹与浏览足迹、1 键屏蔽
//! 4. 账号自主清理（批量取关、清理本人历史发帖）

mod bookmarks_history;
mod browse_social;
mod cleanup_purge;
mod sign;
mod stats;

pub use bookmarks_history::{
    HistoryQuery, SearchThreadsQuery, clear_history, delete_bookmark, export_thread,
    list_bookmarks, list_history, quick_mute_browse, search_threads, update_bookmark,
    upsert_bookmark,
};
pub use browse_social::{delete_self_posts, execute_unfollow, preview_unfollow, scan_self_posts};
pub use cleanup_purge::{
    SimplePageQuery, add_forum_blacklist, execute_blacklist_sync, execute_purge_user,
    get_forum_blacklist, get_recycle_bin, preview_blacklist_sync, preview_purge_user,
    recover_recycle_bin, remove_forum_blacklist, set_thread_good, set_thread_top,
};
pub use sign::{
    SignLogsQuery, SignStatusQuery, get_sign_config, get_sign_status, list_sign_logs,
    run_account_sign_all, sign_all, sign_catch_up, sign_single_forum, update_sign_config,
};
pub use stats::{BawuStatsQuery, export_bawu_stats, get_bawu_stats};
#[cfg(test)]
pub(crate) use stats::classify_bawu_log_action;
pub(crate) use stats::invalidate_bawu_stats_account;

const MAX_BATCH_CONSECUTIVE_ERRORS: usize = 3;
const SIGN_FALLBACK_CONCURRENCY: usize = 6;
const MAX_INLINE_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_INLINE_TOTAL_BASE64_BYTES: usize = 32 * 1024 * 1024;
const MAX_EXPORT_PAGES: u32 = 30;
const MAX_PURGE_SCAN_PAGES: u32 = 5;
const MAX_PURGE_ITEMS_PER_BATCH: usize = 100;
const MAX_RECYCLE_RECOVER_BATCH: usize = 50;
const MAX_BLACKLIST_SCAN_PAGES: u32 = 5;

pub(super) fn resolve_delete_target_pid(item: &tieba_prime_domain::BatchPlanTarget) -> Option<i64> {
    // 楼中楼记录必须优先删除 cid，避免误删父楼层 pid
    item.cid.or(item.pid)
}

pub(super) fn delete_order_rank(item: &tieba_prime_domain::BatchPlanTarget) -> u8 {
    // 安全删除顺序：COMMENT (0) -> POST (1) -> THREAD (2)
    if item.is_thread {
        2
    } else if item.cid.is_some() {
        0
    } else {
        1
    }
}

pub(super) fn sort_delete_targets(items: &mut [tieba_prime_domain::BatchPlanTarget]) {
    items.sort_by_key(delete_order_rank);
}

#[cfg(test)]
mod tests;
