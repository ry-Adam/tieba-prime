//! 封禁名单头像补查：百度网页端 `bawublock` 条目不带 `portrait`，这里按用户补查并做内存缓存。
//!
//! 补查是锦上添花：任何失败或超时都只让对应条目的头像留空，不影响名单本身。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use tieba_prime_domain::BanListEntry;
use tieba_prime_tieba::TiebaGateway;

const TTL: Duration = Duration::from_secs(30 * 60);
/// 查询出错或超时后的冷却时间，避免每次翻页都重新等一轮超时。
const FAILURE_TTL: Duration = Duration::from_secs(60);
const MAX_ENTRIES: usize = 2000;
const CONCURRENCY: usize = 6;
const LOOKUP_TIMEOUT: Duration = Duration::from_millis(2500);
/// 整页补查的总时限；超时后已查到的照常返回。
const PAGE_BUDGET: Duration = Duration::from_secs(4);

type Key = (i64, String);
/// `(头像标识（空串表示查不到）, 过期时间)`
type Entries = HashMap<Key, (String, Instant)>;

#[derive(Clone, Default)]
pub struct BanPortraitCache {
    entries: Arc<Mutex<Entries>>,
}

fn key(item: &BanListEntry) -> Option<Key> {
    let name = item.user_name.trim();
    if item.user_id > 0 {
        Some((item.user_id, String::new()))
    } else if !name.is_empty() {
        Some((0, name.to_string()))
    } else {
        None
    }
}

impl BanPortraitCache {
    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn put(&self, key: Key, portrait: String, ttl: Duration) {
        let now = Instant::now();
        let mut entries = self.lock();
        if entries.len() >= MAX_ENTRIES && !entries.contains_key(&key) {
            entries.retain(|_, (_, expires)| *expires > now);
            if entries.len() >= MAX_ENTRIES
                && let Some(oldest) = entries
                    .iter()
                    .min_by_key(|(_, (_, expires))| *expires)
                    .map(|(k, _)| k.clone())
            {
                entries.remove(&oldest);
            }
        }
        entries.insert(key, (portrait, now + ttl));
    }

    /// 把缺失的 `portrait` 就地补上；已有头像的条目不查。
    pub async fn fill(&self, tieba: &dyn TiebaGateway, bduss: &str, items: &mut [BanListEntry]) {
        let mut pending: HashMap<Key, Vec<usize>> = HashMap::new();
        {
            let now = Instant::now();
            let entries = self.lock();
            for (index, item) in items.iter_mut().enumerate() {
                if !item.portrait.is_empty() {
                    continue;
                }
                let Some(key) = key(item) else { continue };
                match entries.get(&key) {
                    Some((portrait, expires)) if *expires > now => item.portrait.clone_from(portrait),
                    _ => pending.entry(key).or_default().push(index),
                }
            }
        }
        if pending.is_empty() {
            return;
        }
        // 先收集 future 再交给 buffer_unordered，避免闭包生命周期让外层 future 失去 Send。
        let lookups: Vec<_> = pending
            .into_iter()
            .map(|(key, indexes)| {
                let user_name = items[indexes[0]].user_name.clone();
                Box::pin(async move {
                    let result = tokio::time::timeout(
                        LOOKUP_TIMEOUT,
                        tieba.lookup_user_portrait(key.0, &user_name, bduss),
                    )
                    .await;
                    (key, indexes, result)
                })
            })
            .collect();
        let mut stream = futures_util::stream::iter(lookups).buffer_unordered(CONCURRENCY);
        let drain = async {
            while let Some((key, indexes, result)) = stream.next().await {
                let (portrait, ttl) = match result {
                    Ok(Ok(found)) => (found.unwrap_or_default(), TTL),
                    Ok(Err(_)) | Err(_) => (String::new(), FAILURE_TTL),
                };
                for index in indexes {
                    items[index].portrait.clone_from(&portrait);
                }
                self.put(key, portrait, ttl);
            }
        };
        let _ = tokio::time::timeout(PAGE_BUDGET, drain).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::W1cMockGateway;

    fn entry(user_id: i64, portrait: &str) -> BanListEntry {
        BanListEntry {
            user_id,
            user_name: format!("user{user_id}"),
            nick_name: String::new(),
            portrait: portrait.into(),
            day: 1,
            block_time: 0,
        }
    }

    fn lookups(gateway: &W1cMockGateway) -> Vec<i64> {
        let mut ids = gateway.portrait_lookups.lock().unwrap().clone();
        ids.sort_unstable();
        ids
    }

    #[tokio::test]
    async fn cache_hit_does_not_look_up_again() {
        let gateway = W1cMockGateway::default();
        let cache = BanPortraitCache::default();
        let mut first = vec![entry(1, ""), entry(1, ""), entry(2, "")];
        cache.fill(&gateway, "b", &mut first).await;
        let mut second = vec![entry(1, ""), entry(2, "")];
        cache.fill(&gateway, "b", &mut second).await;

        assert_eq!(lookups(&gateway), [1, 2]);
        assert_eq!(first[1].portrait, "tb.1.p1");
        assert_eq!(second[0].portrait, "tb.1.p1");
        assert_eq!(second[1].portrait, "tb.1.p2");
    }

    #[tokio::test]
    async fn existing_portrait_is_kept_without_lookup() {
        let gateway = W1cMockGateway::default();
        let mut items = vec![entry(1, "tb.1.original")];
        BanPortraitCache::default()
            .fill(&gateway, "b", &mut items)
            .await;

        assert!(lookups(&gateway).is_empty());
        assert_eq!(items[0].portrait, "tb.1.original");
    }

    #[tokio::test]
    async fn one_failed_lookup_keeps_the_rest_of_the_page() {
        let gateway = W1cMockGateway::default();
        let cache = BanPortraitCache::default();
        let mut items = vec![entry(1, ""), entry(666, ""), entry(2, "")];
        cache.fill(&gateway, "b", &mut items).await;

        let portraits: Vec<_> = items.iter().map(|i| i.portrait.as_str()).collect();
        assert_eq!(portraits, ["tb.1.p1", "", "tb.1.p2"]);
        // 失败结果在冷却期内同样不重复查询
        cache.fill(&gateway, "b", &mut [entry(666, "")]).await;
        assert_eq!(lookups(&gateway), [1, 2, 666]);
    }

    #[test]
    fn cache_stays_within_capacity() {
        let cache = BanPortraitCache::default();
        for id in 0..(MAX_ENTRIES as i64 + 10) {
            cache.put((id, String::new()), "p".into(), TTL);
        }
        assert_eq!(cache.lock().len(), MAX_ENTRIES);
    }
}
