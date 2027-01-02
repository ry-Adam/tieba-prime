import { api, errorText } from '../api';
import type { Forum, ThreadSummary } from '../types';
import { loadScopedPref, saveScopedPref } from '../utils/storage';

export interface RecentThread {
  tid: number;
  fid: number;
  fname: string;
  title: string;
  at: number;
}

const KEEP = 12;
/** 首页只看最靠前的几个吧，避免一打开就把所有吧都请求一遍 */
const DIGEST_FORUMS = 3;
const DIGEST_TTL = 5 * 60_000;
const DIGEST_TIMEOUT_MS = 8_000;

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error('请求超时')), ms);
  });
  return Promise.race([promise, timeout]).finally(() => {
    if (timer !== undefined) clearTimeout(timer);
  });
}

function mergeDigest(buckets: Map<number, ThreadSummary[]>): ThreadSummary[] {
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside pure helper
  const seen = new Set<number>();
  const merged: ThreadSummary[] = [];
  for (const items of buckets.values()) {
    for (const item of items) {
      if (seen.has(item.tid)) continue;
      seen.add(item.tid);
      merged.push(item);
    }
  }
  return merged.sort((a, b) => (b.last_time || b.create_time) - (a.last_time || a.create_time));
}

const RECENT_THREADS_PREF = 'recent.threads';
const RECENT_THREADS_LEGACY = ['tp.recent.threads'] as const;

function readRecentThreads(scope: string): RecentThread[] {
  return loadScopedPref<RecentThread[]>(scope, RECENT_THREADS_PREF, [], RECENT_THREADS_LEGACY, Array.isArray);
}

/** 首页用的轻量内容：最近看过的帖子，和常逛的吧里最新的几条。 */
class BrowseStore {
  #scope = 'guest';
  recent = $state<RecentThread[]>(readRecentThreads('guest'));
  digest = $state<ThreadSummary[]>([]);
  digestLoading = $state(false);
  digestRefreshing = $state(false);
  digestError = $state<string | null>(null);
  #digestAt = 0;
  #digestKey = '';
  #seq = 0;

  syncScope(scope: string): void {
    const next = (scope || 'guest').trim() || 'guest';
    if (next === this.#scope) return;
    this.#scope = next;
    this.recent = readRecentThreads(next);
  }

  visit(thread: Pick<ThreadSummary, 'tid' | 'fid' | 'fname' | 'title'>): void {
    const { tid, fid, fname, title } = thread;
    if (!title) return;
    this.recent = [{ tid, fid, fname, title, at: Date.now() }, ...this.recent.filter((r) => r.tid !== tid)].slice(0, KEEP);
    saveScopedPref(this.#scope, RECENT_THREADS_PREF, this.recent);
  }

  clearRecent(): void {
    this.recent = [];
    saveScopedPref(this.#scope, RECENT_THREADS_PREF, []);
  }

  async loadDigest(forums: Forum[], force = false): Promise<void> {
    const picked = forums.slice(0, DIGEST_FORUMS);
    const key = picked.map((f) => f.fid).join();
    if (!key) {
      this.digestLoading = false;
      this.digestRefreshing = false;
      return;
    }
    if (!force && key === this.#digestKey && Date.now() - this.#digestAt < DIGEST_TTL && (this.digest.length > 0 || this.digestLoading)) {
      return;
    }
    // 已有内容时后台静默刷新，不回退成骨架屏闪烁
    const hasExisting = this.digest.length > 0;
    const mine = ++this.#seq;
    this.#digestKey = key;
    this.#digestAt = Date.now();
    this.digestError = null;
    this.digestLoading = !hasExisting;
    this.digestRefreshing = hasExisting || force;

    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local accumulator Map inside async method
    const buckets = new Map<number, ThreadSummary[]>();
    let succeeded = 0;
    let failed = 0;
    let lastErr = '';

    const tasks = picked.map(async (f) => {
      try {
        const res = await withTimeout(
          api.threads(f.fid, 1, 0, undefined, { fname: f.fname, timeoutMs: DIGEST_TIMEOUT_MS }),
          DIGEST_TIMEOUT_MS + 500,
        );
        if (mine !== this.#seq) return;
        succeeded += 1;
        const visible = res.items
          .filter((t) => !t.is_top && !t.is_ad && t.display_mode !== 'hidden')
          .slice(0, 4);
        if (visible.length) {
          buckets.set(f.fid, visible);
          this.digest = mergeDigest(buckets);
          this.digestLoading = false;
        }
      } catch (err) {
        if (mine !== this.#seq) return;
        failed += 1;
        const text = errorText(err);
        if (text) lastErr = text;
      }
    });

    try {
      await Promise.allSettled(tasks);
      if (mine !== this.#seq) return;
      if (buckets.size > 0) {
        this.digest = mergeDigest(buckets);
        this.digestError = null;
      } else if (succeeded > 0) {
        this.digest = [];
        this.digestError = null;
      } else if (!hasExisting && failed > 0) {
        this.digestError = lastErr || '动态加载失败，请稍后重试';
        this.#digestKey = '';
      } else if (failed > 0) {
        // 后台刷新全部失败时保留原有动态，仅让下次访问可以重试
        this.#digestKey = '';
      }
    } finally {
      if (mine === this.#seq) {
        this.digestLoading = false;
        this.digestRefreshing = false;
      }
    }
  }

  reset(clearHistory: boolean): void {
    this.#seq += 1;
    this.#digestKey = '';
    this.#digestAt = 0;
    this.digest = [];
    this.digestLoading = false;
    this.digestRefreshing = false;
    this.digestError = null;
    if (clearHistory) this.clearRecent();
  }
}

export const browse = new BrowseStore();
