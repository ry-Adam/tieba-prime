//! AI 巡检判定指纹缓存（LRU + TTL + 版本哈希隔离）

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tieba_prime_domain::{AiVerdict, LoreEntry, PromptStep, RulePreset};

use super::evaluator::pinned_rank;

const DEFAULT_DECISION_CACHE_MAX_ENTRIES: usize = 4096;
const DEFAULT_DECISION_CACHE_TTL_HOURS: i64 = 24;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

fn sha256_update_field(hasher: &mut Sha256, field: &str) {
    hasher.update((field.len() as u64).to_be_bytes());
    hasher.update(field.as_bytes());
}

/// 巡检内容指纹缓存统计快照
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DecisionCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub entries: usize,
    pub hit_rate: f64,
}

impl DecisionCacheStats {
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits.saturating_add(self.misses);
        if total == 0 {
            0.0
        } else {
            self.hits as f64 / total as f64
        }
    }
}

#[derive(Debug, Clone)]
struct DecisionCacheEntry {
    preset_id: String,
    verdict: AiVerdict,
    expires_at: DateTime<Utc>,
    last_access_seq: u64,
}

#[derive(Debug)]
struct DecisionCacheInner {
    entries: HashMap<String, DecisionCacheEntry>,
    hits: u64,
    misses: u64,
    seq: u64,
}

/// 线程安全、带上限与过期时间的规范化内容判定指纹缓存
#[derive(Debug)]
pub struct DecisionFingerprintCache {
    max_entries: usize,
    ttl: Duration,
    inner: Mutex<DecisionCacheInner>,
}

impl Default for DecisionFingerprintCache {
    fn default() -> Self {
        Self::new(
            DEFAULT_DECISION_CACHE_MAX_ENTRIES,
            Duration::hours(DEFAULT_DECISION_CACHE_TTL_HOURS),
        )
    }
}

impl DecisionFingerprintCache {
    pub fn new(max_entries: usize, ttl: Duration) -> Self {
        Self {
            max_entries: max_entries.max(1),
            ttl,
            inner: Mutex::new(DecisionCacheInner {
                entries: HashMap::new(),
                hits: 0,
                misses: 0,
                seq: 0,
            }),
        }
    }

    /// 计算策略版本指纹：步骤、阈值、演练开关、限流上限或任一启用词库变更都会自动使旧缓存失效
    pub fn compute_preset_version_hash(preset: &RulePreset, lore: &[LoreEntry]) -> String {
        let mut hasher = Sha256::new();
        sha256_update_field(&mut hasher, &preset.id);
        sha256_update_field(&mut hasher, if preset.dry_run { "1" } else { "0" });
        sha256_update_field(&mut hasher, if preset.use_ai_review { "1" } else { "0" });
        sha256_update_field(&mut hasher, &preset.model_role);
        sha256_update_field(
            &mut hasher,
            &format!("{:.6}", preset.auto_execute_confidence),
        );
        sha256_update_field(&mut hasher, &format!("{:.6}", preset.review_confidence));
        sha256_update_field(&mut hasher, &preset.max_actions_per_10min.to_string());
        sha256_update_field(
            &mut hasher,
            &serde_json::to_string(&preset.action).unwrap_or_default(),
        );
        sha256_update_field(
            &mut hasher,
            &serde_json::to_string(&preset.quick_condition).unwrap_or_default(),
        );

        let mut steps: Vec<&PromptStep> = preset.steps.iter().collect();
        steps.sort_by(|a, b| {
            pinned_rank(&a.pinned_position)
                .cmp(&pinned_rank(&b.pinned_position))
                .then_with(|| a.order.cmp(&b.order))
                .then_with(|| a.id.cmp(&b.id))
        });
        for s in steps {
            sha256_update_field(&mut hasher, &s.id);
            sha256_update_field(&mut hasher, if s.enabled { "1" } else { "0" });
            sha256_update_field(&mut hasher, &s.role);
            sha256_update_field(&mut hasher, &s.pinned_position);
            sha256_update_field(&mut hasher, &s.order.to_string());
            sha256_update_field(&mut hasher, &s.content);
        }

        let mut enabled_lore: Vec<&LoreEntry> = lore.iter().filter(|e| e.enabled).collect();
        enabled_lore.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        for entry in enabled_lore {
            sha256_update_field(&mut hasher, &entry.id);
            sha256_update_field(&mut hasher, &entry.title);
            sha256_update_field(&mut hasher, &entry.priority.to_string());
            sha256_update_field(&mut hasher, if entry.always_active { "1" } else { "0" });
            sha256_update_field(&mut hasher, if entry.is_regex { "1" } else { "0" });
            sha256_update_field(
                &mut hasher,
                &serde_json::to_string(&entry.secondary_logic).unwrap_or_default(),
            );
            sha256_update_field(
                &mut hasher,
                &serde_json::to_string(&entry.primary_keywords).unwrap_or_default(),
            );
            sha256_update_field(
                &mut hasher,
                &serde_json::to_string(&entry.secondary_keywords).unwrap_or_default(),
            );
            sha256_update_field(&mut hasher, &entry.content);
        }

        hex::encode(hasher.finalize())
    }

    /// 构造内容指纹键：纳入策略版本、模型标识、贴吧名、发帖等级与规范化内容
    #[allow(clippy::too_many_arguments)]
    pub fn build_key(
        preset_id: &str,
        preset_version_hash: &str,
        model_id: &str,
        forum_name: &str,
        author_level: u32,
        cleaned_title: &str,
        cleaned_content: &str,
        cleaned_parent: Option<&str>,
        has_images: bool,
    ) -> String {
        let mut hasher = Sha256::new();
        sha256_update_field(&mut hasher, preset_id);
        sha256_update_field(&mut hasher, preset_version_hash);
        sha256_update_field(&mut hasher, model_id);
        sha256_update_field(&mut hasher, forum_name);
        sha256_update_field(&mut hasher, &author_level.to_string());
        sha256_update_field(&mut hasher, cleaned_title);
        sha256_update_field(&mut hasher, cleaned_content);
        sha256_update_field(&mut hasher, cleaned_parent.unwrap_or_default());
        sha256_update_field(&mut hasher, if has_images { "1" } else { "0" });
        hex::encode(hasher.finalize())
    }

    pub fn get(&self, key: &str, now: DateTime<Utc>) -> Option<AiVerdict> {
        let mut inner = lock_unpoisoned(&self.inner);
        let expired = inner
            .entries
            .get(key)
            .is_some_and(|entry| entry.expires_at <= now);
        if expired {
            inner.entries.remove(key);
            inner.misses = inner.misses.saturating_add(1);
            return None;
        }
        inner.seq = inner.seq.saturating_add(1);
        let seq = inner.seq;
        if let Some(entry) = inner.entries.get_mut(key) {
            entry.last_access_seq = seq;
            let verdict = entry.verdict.clone();
            inner.hits = inner.hits.saturating_add(1);
            Some(verdict)
        } else {
            inner.misses = inner.misses.saturating_add(1);
            None
        }
    }

    pub fn insert(&self, key: String, preset_id: String, verdict: AiVerdict, now: DateTime<Utc>) {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.entries.len() >= self.max_entries && !inner.entries.contains_key(&key) {
            inner.entries.retain(|_, entry| entry.expires_at > now);
            while inner.entries.len() >= self.max_entries {
                let Some(oldest_key) = inner
                    .entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.last_access_seq)
                    .map(|(k, _)| k.clone())
                else {
                    break;
                };
                inner.entries.remove(&oldest_key);
            }
        }
        inner.seq = inner.seq.saturating_add(1);
        let seq = inner.seq;
        inner.entries.insert(
            key,
            DecisionCacheEntry {
                preset_id,
                verdict,
                expires_at: now + self.ttl,
                last_access_seq: seq,
            },
        );
    }

    pub fn invalidate_preset(&self, preset_id: &str) {
        let mut inner = lock_unpoisoned(&self.inner);
        inner.entries.retain(|_, entry| entry.preset_id != preset_id);
    }

    pub fn clear(&self) {
        let mut inner = lock_unpoisoned(&self.inner);
        inner.entries.clear();
    }

    pub fn stats(&self) -> DecisionCacheStats {
        let inner = lock_unpoisoned(&self.inner);
        let stats = DecisionCacheStats {
            hits: inner.hits,
            misses: inner.misses,
            entries: inner.entries.len(),
            hit_rate: 0.0,
        };
        DecisionCacheStats {
            hit_rate: stats.hit_rate(),
            ..stats
        }
    }
}
