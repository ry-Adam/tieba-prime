//! 服务端短时热读缓存：返回上一页、重复点楼、切回贴吧时直接复用刚处理好的结果。
//!
//! 缓存的是已套用逛吧规则的最终结果。每条记录都带有写入时的版本戳，只要期间发生过
//! 发帖 / 回帖 / 删帖 / 点赞、切换账号，或修改了逛吧规则、文本清洗与用户备注，就会自动作废。

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const HOT_READ_TTL: Duration = Duration::from_secs(30);
pub const HOT_READ_STALE_TTL: Duration = Duration::from_secs(180);
pub const HOT_READ_MAX_ENTRIES: usize = 256;

/// 版本戳：`(贴吧内容版本, 本地浏览设置版本)`。须在读取上游之前取得。
pub type HotStamp = (u64, u64);

pub enum SwrHit<T> {
    /// 处于新鲜期内，直接返回且无需后台刷新
    Fresh(Arc<T>),
    /// 已过新鲜期但仍在陈旧可用期内，可 0ms 立即返回并在后台静默刷新
    Stale(Arc<T>),
}

struct Entry {
    value: Arc<dyn Any + Send + Sync>,
    stamp: HotStamp,
    fresh_until: Instant,
    stale_until: Instant,
    last_access: Instant,
}

#[derive(Clone)]
pub struct HotReadCache {
    entries: Arc<Mutex<HashMap<String, Entry>>>,
    refreshing: Arc<Mutex<HashSet<String>>>,
    ttl: Duration,
    stale_ttl: Duration,
    max_entries: usize,
}

/// 后台静默刷新 singleflight 守卫：释放时自动移除进行中标记。
pub struct RefreshGuard {
    refreshing: Arc<Mutex<HashSet<String>>>,
    key: String,
}

impl Drop for RefreshGuard {
    fn drop(&mut self) {
        let mut set = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        set.remove(&self.key);
    }
}

impl Default for HotReadCache {
    fn default() -> Self {
        Self::with_stale(HOT_READ_TTL, HOT_READ_STALE_TTL, HOT_READ_MAX_ENTRIES)
    }
}

impl HotReadCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self::with_stale(ttl, ttl, max_entries)
    }

    pub fn with_stale(ttl: Duration, stale_ttl: Duration, max_entries: usize) -> Self {
        Self {
            entries: Arc::default(),
            refreshing: Arc::default(),
            ttl,
            stale_ttl: stale_ttl.max(ttl),
            max_entries,
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get<T: Any + Send + Sync>(&self, key: &str, stamp: HotStamp) -> Option<Arc<T>> {
        let now = Instant::now();
        let mut entries = self.lock();
        let entry = entries.get_mut(key)?;
        if entry.fresh_until <= now || entry.stamp != stamp {
            if entry.stale_until <= now || entry.stamp != stamp {
                entries.remove(key);
            }
            return None;
        }
        entry.last_access = now;
        entry.value.clone().downcast().ok()
    }

    pub fn get_swr<T: Any + Send + Sync>(&self, key: &str, stamp: HotStamp) -> Option<SwrHit<T>> {
        let now = Instant::now();
        let mut entries = self.lock();
        let entry = entries.get_mut(key)?;
        if entry.stale_until <= now || entry.stamp != stamp {
            entries.remove(key);
            return None;
        }
        entry.last_access = now;
        let value = entry.value.clone().downcast().ok()?;
        if entry.fresh_until > now {
            Some(SwrHit::Fresh(value))
        } else {
            Some(SwrHit::Stale(value))
        }
    }

    pub fn try_begin_refresh(&self, key: &str) -> Option<RefreshGuard> {
        let mut set = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        if set.insert(key.to_string()) {
            Some(RefreshGuard {
                refreshing: self.refreshing.clone(),
                key: key.to_string(),
            })
        } else {
            None
        }
    }

    pub fn put<T: Any + Send + Sync>(&self, key: String, stamp: HotStamp, value: Arc<T>) {
        if self.max_entries == 0 {
            return;
        }
        let now = Instant::now();
        let mut entries = self.lock();
        if !entries.contains_key(&key) && entries.len() >= self.max_entries {
            entries.retain(|_, e| e.stale_until > now);
            if entries.len() >= self.max_entries
                && let Some(oldest) = entries
                    .iter()
                    .min_by_key(|(_, e)| e.last_access)
                    .map(|(k, _)| k.clone())
            {
                entries.remove(&oldest);
            }
        }
        entries.insert(
            key,
            Entry {
                value,
                stamp,
                fresh_until: now + self.ttl,
                stale_until: now + self.stale_ttl,
                last_access: now,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_until_expired_or_stamp_changes() {
        let cache = HotReadCache::new(Duration::from_millis(30), 8);
        cache.put("a".into(), (1, 1), Arc::new(7u32));
        assert_eq!(cache.get::<u32>("a", (1, 1)).as_deref(), Some(&7));
        assert!(cache.get::<u32>("a", (2, 1)).is_none(), "写操作后必须失效");

        cache.put("a".into(), (2, 1), Arc::new(8u32));
        std::thread::sleep(Duration::from_millis(45));
        assert!(cache.get::<u32>("a", (2, 1)).is_none(), "到期后必须失效");
    }

    #[test]
    fn evicts_least_recently_used_entry() {
        let cache = HotReadCache::new(Duration::from_secs(5), 2);
        for key in ["a", "b"] {
            cache.put(key.into(), (0, 0), Arc::new(key.to_string()));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(cache.get::<String>("a", (0, 0)).is_some());
        cache.put("c".into(), (0, 0), Arc::new("c".to_string()));
        assert!(cache.get::<String>("b", (0, 0)).is_none());
        assert!(cache.get::<String>("a", (0, 0)).is_some());
        assert!(cache.get::<String>("c", (0, 0)).is_some());
    }

    #[test]
    fn swr_distinguishes_fresh_stale_and_singleflight_refresh() {
        let cache =
            HotReadCache::with_stale(Duration::from_millis(20), Duration::from_secs(5), 8);
        cache.put("k".into(), (1, 1), Arc::new("v1".to_string()));
        assert!(matches!(
            cache.get_swr::<String>("k", (1, 1)),
            Some(SwrHit::Fresh(v)) if *v == "v1"
        ));
        std::thread::sleep(Duration::from_millis(30));
        assert!(matches!(
            cache.get_swr::<String>("k", (1, 1)),
            Some(SwrHit::Stale(v)) if *v == "v1"
        ));
        // singleflight 后台刷新去重：同一 key 同时只允许一个刷新任务
        let g1 = cache.try_begin_refresh("k");
        assert!(g1.is_some());
        assert!(cache.try_begin_refresh("k").is_none());
        drop(g1);
        assert!(cache.try_begin_refresh("k").is_some());
    }
}
