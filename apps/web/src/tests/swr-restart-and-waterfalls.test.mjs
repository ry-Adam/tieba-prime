// 在 apps/web 下执行：node --test src/tests/swr-restart-and-waterfalls.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webRoot = path.resolve(__dirname, '../..');

function read(rel) {
  return fs.readFileSync(path.join(webRoot, rel), 'utf8');
}

function createMemoryStorage() {
  const map = new Map();
  let failNextSet = false;
  return {
    map,
    setFailNextSet(flag) {
      failNextSet = flag;
    },
    getItem(key) {
      return map.has(key) ? map.get(key) : null;
    },
    setItem(key, value) {
      if (failNextSet) {
        failNextSet = false;
        throw new Error('QuotaExceededError');
      }
      map.set(key, String(value));
    },
    removeItem(key) {
      map.delete(key);
    },
    clear() {
      map.clear();
    },
  };
}

async function bundleSwrCache() {
  const { output } = await build({
    root: webRoot,
    configFile: false,
    base: './',
    logLevel: 'error',
    resolve: { alias: { $lib: path.join(webRoot, 'src/lib') } },
    plugins: [
      {
        name: 'mock-api',
        enforce: 'pre',
        resolveId(id) {
          if (id === '../api' || id === '$lib/api' || id.endsWith('/lib/api/index.ts')) return '\0mock-api';
          return null;
        },
        load(id) {
          if (id !== '\0mock-api') return null;
          return `
            export const api = new Proxy({}, {
              get(_target, prop) {
                return (...args) => {
                  const fn = globalThis.__mockApi?.[prop];
                  if (typeof fn === 'function') return fn(...args);
                  return Promise.resolve({});
                };
              },
            });
          `;
        },
      },
    ],
    build: {
      write: false,
      target: 'esnext',
      rollupOptions: {
        input: path.join(webRoot, 'src/lib/stores/swr-cache.ts'),
        preserveEntrySignatures: 'strict',
      },
    },
  });
  const code = output[0].code;
  const dataUrl = `data:text/javascript;base64,${Buffer.from(code, 'utf8').toString('base64')}`;
  return { code, dataUrl };
}

async function importFreshCache(code, nonce) {
  const mod = await import(`data:text/javascript;base64,${Buffer.from(`${code}\n// reload:${nonce}`, 'utf8').toString('base64')}`);
  return mod.swrCache;
}

test('swrCache persists hotTopics/bookmarks/history/reviews/presets/patrolRaw/auditLogs across restarts with account isolation, caps, and freshness cooldowns', async () => {
  const storage = createMemoryStorage();
  const prevLocalStorage = globalThis.localStorage;
  const prevWindow = globalThis.window;
  globalThis.window = { localStorage: storage };
  globalThis.localStorage = storage;

  try {
    const { code } = await bundleSwrCache();
    const cache1 = await importFreshCache(code, 'restart-1');

    cache1.setScope('acc-a');
    cache1.setHotTopics(
      Array.from({ length: 40 }, (_, i) => ({
        topic_id: i + 1,
        topic_name: `热点${i + 1}`,
        topic_desc: '',
        discuss_num: 100 - i,
        idx_num: i + 1,
      })),
      'acc-a',
    );
    cache1.setBookmarks(
      {
        local: Array.from({ length: 40 }, (_, i) => ({ tid: i + 1, title: `本地书签${i + 1}` })),
        official: Array.from({ length: 40 }, (_, i) => ({ tid: 100 + i, title: `云端书签${i + 1}` })),
        offset: 40,
        more: false,
      },
      'acc-a',
    );
    cache1.setHistory(
      Array.from({ length: 40 }, (_, i) => ({ tid: i + 1, title: `历史${i + 1}` })),
      'acc-a',
    );
    cache1.setReviews(
      Array.from({ length: 40 }, (_, i) => ({ id: `rv-${i + 1}`, tid: i + 1 })),
      'acc-a',
    );
    cache1.setPresets(
      Array.from({ length: 60 }, (_, i) => ({ id: `pr-${i + 1}`, name: `规则${i + 1}` })),
      'acc-a',
    );
    cache1.setPatrolRaw(
      {
        paused: false,
        circuit_breakers: { '1': { tripped: false } },
        recent_runs: Array.from({ length: 30 }, (_, i) => ({ fid: 1, started_at: `2026-01-${i + 1}`, scanned_threads: i, queued_reviews: 0 })),
      },
      'acc-a',
    );
    cache1.setAuditLogs(
      Array.from({ length: 60 }, (_, i) => ({ id: i + 1, action: 'ban', target: `u${i + 1}` })),
      'acc-a',
    );

    // 写入 acc-b 并验证不会污染 acc-a
    cache1.setScope('acc-b');
    cache1.setHotTopics([{ topic_id: 999, topic_name: 'B账号热点', topic_desc: '', discuss_num: 1, idx_num: 1 }], 'acc-b');
    cache1.setHistory([{ tid: 999, title: 'B账号历史' }], 'acc-b');
    // 过期 scope 写入应被忽略
    cache1.setHotTopics([{ topic_id: 888, topic_name: 'stale', topic_desc: '', discuss_num: 1, idx_num: 1 }], 'acc-a');

    // 等防抖落盘完成（同时测试一次 QuotaExceededError 降量重试）
    storage.setFailNextSet(true);
    await new Promise((resolve) => setTimeout(resolve, 260));
    cache1.setScope('acc-a');
    cache1.setHotTopics(
      Array.from({ length: 35 }, (_, i) => ({
        topic_id: i + 1,
        topic_name: `热点${i + 1}`,
        topic_desc: '',
        discuss_num: 100 - i,
        idx_num: i + 1,
      })),
      'acc-a',
    );
    await new Promise((resolve) => setTimeout(resolve, 260));

    // 模拟冷重启：创建全新 SwrCache 实例
    const cache2 = await importFreshCache(code, 'restart-2');
    assert.equal(cache2.scope, 'acc-a');

    const hot = cache2.getHotTopics();
    assert.equal(hot?.length, 30);
    assert.equal(hot?.[0]?.topic_id, 1);
    assert.equal(cache2.isFreshHotTopics(60_000), true);
    assert.equal(cache2.isFreshHotTopics(-1), false);

    const bm = cache2.getBookmarks();
    assert.equal(bm?.local.length, 30);
    assert.equal(bm?.official.length, 30);
    assert.equal(bm?.offset, 30);
    assert.equal(bm?.more, true);
    assert.equal(cache2.isFreshBookmarks(60_000), true);
    assert.equal(cache2.isFreshBookmarks(-1), false);

    const hist = cache2.getHistory();
    assert.equal(hist?.length, 30);
    assert.equal(cache2.isFreshHistory(60_000), true);

    const reviews = cache2.getReviews();
    assert.equal(reviews?.length, 30);
    assert.equal(cache2.isFreshReviews(60_000), true);

    const presets = cache2.getPresets();
    assert.equal(presets?.length, 50);
    assert.equal(cache2.isFreshPresets(60_000), true);

    const patrol = cache2.getPatrolRaw();
    assert.equal(patrol?.recent_runs.length, 20);
    assert.equal(cache2.isFreshPatrolRaw(60_000), true);

    const logs = cache2.getAuditLogs();
    assert.equal(logs?.length, 50);
    assert.equal(cache2.isFreshAuditLogs(60_000), true);

    // 切换 acc-b 验证严格隔离且未受 acc-a 影响
    cache2.setScope('acc-b');
    assert.deepEqual(cache2.getHotTopics()?.map((x) => x.topic_id), [999]);
    assert.deepEqual(cache2.getHistory()?.map((x) => x.tid), [999]);
    assert.equal(cache2.getReviews(), null);
    assert.equal(cache2.getPresets(), null);
    assert.equal(cache2.getPatrolRaw(), null);
    assert.equal(cache2.getAuditLogs(), null);
    assert.equal(cache2.getBookmarks(), null);

    // 验证向后兼容：旧版 V2 快照缺少新字段也能正常水合
    storage.setItem(
      'tieba_prime_swr_v2:legacy-user',
      JSON.stringify({ version: 2, savedAt: Date.now(), forums: { at: Date.now(), value: [{ fid: 7, fname: '老吧' }] } }),
    );
    cache2.setScope('legacy-user');
    assert.deepEqual(cache2.getForums()?.map((f) => f.fid), [7]);
    assert.equal(cache2.getHotTopics(), null);
    assert.equal(cache2.getBookmarks(), null);
    assert.equal(cache2.getHistory(), null);
  } finally {
    globalThis.localStorage = prevLocalStorage;
    globalThis.window = prevWindow;
  }
});

test('static guards for activeId, ensure, parallel refreshes, error cache preservation, cooldowns, and boot prewarm', () => {
  // P0: ForumView activeId mismatch
  const forumView = read('src/lib/views/ForumView.svelte');
  assert.match(forumView, /workspace\.activeId !== 'page:search'/);
  assert.doesNotMatch(forumView, /workspace\.activeId !== 'search'/);

  // P1: AuditSection hydrates from swrCache and uses data.loops.ensure() on mount
  const audit = read('src/lib/components/settings/AuditSection.svelte');
  assert.match(audit, /swrCache\.getAuditLogs\(\)/);
  assert.match(audit, /swrCache\.setAuditLogs\(/);
  assert.match(audit, /\$effect\(\(\) => \{\s*void logs\.load\(\);\s*data\.loops\.ensure\(\);/);

  // P1: HomeView, ForumsHubContent, BookmarksView wire freshness gates and persist hotTopics/bookmarks
  const home = read('src/lib/views/HomeView.svelte');
  assert.match(home, /swrCache\.getHotTopics\(\)/);
  assert.match(home, /swrCache\.setHotTopics\(/);
  assert.match(home, /swrCache\.isFreshHotTopics\(HOT_STALE_MS\)/);
  assert.match(home, /swrCache\.isFreshPersonalizedFeed\(FEED_FRESH_MS\)/);

  const forumsHub = read('src/lib/components/home/ForumsHubContent.svelte');
  assert.match(forumsHub, /swrCache\.isFreshSignForums\(/);

  const bookmarks = read('src/lib/views/BookmarksView.svelte');
  assert.match(bookmarks, /swrCache\.getBookmarks\(\)/);
  assert.match(bookmarks, /swrCache\.setBookmarks\(/);
  assert.match(bookmarks, /swrCache\.isFreshBookmarks\(/);
  assert.match(bookmarks, /onRefresh=\{\(\) => loadAll\(false, true\)\}/);

  const history = read('src/lib/views/HistoryView.svelte');
  assert.match(history, /swrCache\.getHistory\(\)/);
  assert.match(history, /swrCache\.setHistory\(/);
  assert.match(history, /swrCache\.clearHistory\(\)/);

  // P1: DataStore cold-boot prime, secondary prewarm, patrolStatus cooldown
  const dataStore = read('src/lib/stores/data.svelte.ts');
  assert.match(dataStore, /swrCache\.setReviews\(/);
  assert.match(dataStore, /swrCache\.setPresets\(/);
  assert.match(dataStore, /swrCache\.setPatrolRaw\(/);
  assert.match(dataStore, /if \(initialScope && initialScope !== 'guest'\)/);
  assert.match(dataStore, /swrCache\.isFreshSignForums\(\)/);
  assert.match(dataStore, /swrCache\.isFreshHotTopics\(\)/);
  assert.match(dataStore, /20_000/);

  // P1: DailyPatrolPanel memoizes knowledgePacks per fid with invalidation
  const patrol = read('src/lib/components/patrol/DailyPatrolPanel.svelte');
  assert.match(patrol, /knowledgePacks:\$\{fid > 0 \? fid : 'global'\}/);
  assert.match(patrol, /swrCache\.isFreshMemo\(key\)/);
  assert.match(patrol, /swrCache\.forget\(packMemoKey\(effectiveFid\)\)/);

  // P2: ProfileDrawer & HotTopicView parallelize refreshes
  const profile = read('src/lib/components/profile/ProfileDrawer.svelte');
  assert.match(profile, /await Promise\.all\(\[loadUser\(targetId, true\), loadModStatus\(\)\]\)/);

  const hotTopic = read('src/lib/views/HotTopicView.svelte');
  assert.match(hotTopic, /Promise\.all\(\[\s*refresh \? api\.hotTopics\(\{ forceRefresh: true \}\)\.catch\(\(\) => \{\}\) : Promise\.resolve\(\),\s*fetchPage\(1, refresh\)/);

  // P2: ForumMoreAdmin & ForumKeywords preserve cached rows on transient network errors
  const moreAdmin = read('src/lib/components/forum/ForumMoreAdmin.svelte');
  assert.doesNotMatch(moreAdmin, /if \(err\.forbidden \|\| page === 1\)/);

  const keywords = read('src/lib/components/forum/ForumKeywords.svelte');
  assert.match(keywords, /if \(forbidden \|\| items\.length === 0\)/);

  // P2: ThreadView separates loading from background refreshing
  const threadView = read('src/lib/views/ThreadView.svelte');
  assert.match(threadView, /loading = !painted;/);
  assert.match(threadView, /refreshing = painted;/);
});
