// 在 apps/web 下执行：node --test src/tests/messages-swr-prewarm.test.mjs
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
  return output[0].code;
}

const bundledCode = await bundleSwrCache();

async function importFreshSwrCache(tag) {
  const mod = await import(
    `data:text/javascript;base64,${Buffer.from(bundledCode + `\n// reload:${tag}`).toString('base64')}`
  );
  return mod.swrCache;
}

function makeSummary(overrides = {}) {
  return {
    reply_me: 1,
    at_me: 2,
    agree: 3,
    fans: 4,
    bookmark: 0,
    private_msg: 5,
    total: 15,
    unread_bazhu: 1,
    ...overrides,
  };
}

function makeNotice(id, category = 'system') {
  return {
    id,
    category,
    title: `通知 ${id}`,
    content: `内容 ${id}`,
    forum_name: '测试吧',
    fid: 10,
    tid: 20,
    cover_url: '',
    link_url: '',
    created_at: '1700000000',
    unread: true,
  };
}

function makeFan(i) {
  return {
    portrait: `tb.1.fan${i}`,
    user_id: i,
    tieba_uid: 1000 + i,
    user_name: `fan_${i}`,
    nick_name: `粉丝${i}`,
    avatar_url: '',
    intro: '',
    fans_num: i,
    tb_age: '1年',
    ip_location: '北京',
    match_kind: 'exact',
    match_source: null,
    aliases: [],
    is_followed: false,
  };
}

function makeMsgItem(id) {
  return {
    id,
    title: `帖子 ${id}`,
    content: `回复 ${id}`,
    author_name: `用户${id}`,
    author_avatar: '',
    author_portrait: `tb.1.${id}`,
    forum_name: '测试吧',
    thread_id: 1,
    post_id: 2,
    cid: 3,
    created_at: 1700000000,
    is_floor: false,
    quote_content: '',
  };
}

function makeAgreeItem(id) {
  return {
    id,
    user_name: `u${id}`,
    nick_name: `赞者${id}`,
    portrait: `tb.1.a${id}`,
    avatar_url: '',
    forum_name: '测试吧',
    thread_id: 1,
    post_id: 2,
    title: `标题${id}`,
    content: `内容${id}`,
    agree_time: 1700000000,
  };
}

function makePmContact(uid) {
  return {
    uid,
    portrait: `tb.1.pm${uid}`,
    user_name: `pm_${uid}`,
    nick_name: `联系人${uid}`,
    avatar_url: '',
    last_msg: `hi ${uid}`,
    last_msg_id: 99,
    last_time: 1700000000,
    unread: 1,
  };
}

test('swrCache persists and restores all message caches across simulated restarts with account isolation', async () => {
  const storage = createMemoryStorage();
  globalThis.localStorage = storage;
  globalThis.__mockApi = {};

  const cache1 = await importFreshSwrCache('restart-1');

  // Account A
  cache1.setScope('acc-a');
  cache1.setMessageSummary(makeSummary({ reply_me: 7, unread_bazhu: 2 }), 'acc-a');
  cache1.setNotices(
    {
      items: [makeNotice('a-1', 'system'), makeNotice('a-2', 'bazhu')],
      unread_bazhu: 1,
      unread_broadcast: 0,
      unread_station: 0,
      unread_system: 1,
    },
    'acc-a',
  );
  cache1.setFans('acc-a', { items: [makeFan(1), makeFan(2)], has_more: true, page: 1 }, 'acc-a');
  cache1.setMessages('acc-a', 'replies', { items: [makeMsgItem('r-a')], page: 1, has_more: false }, 'acc-a');
  cache1.setMessages('acc-a', 'mentions', { items: [makeMsgItem('m-a')], page: 1, has_more: false }, 'acc-a');
  cache1.setAgreeMessages('acc-a', { items: [makeAgreeItem('ag-a')], page: 1, has_more: false }, 'acc-a');
  cache1.setPmContacts(
    'acc-a',
    { items: [makePmContact(101)], hasMore: false, nextOffset: 1, totalUnread: 1 },
    'acc-a',
  );

  // Stale write for Account A after switching to Account B must be ignored
  cache1.setScope('acc-b'); // flushes acc-a to localStorage
  cache1.setNotices(
    { items: [makeNotice('leak', 'system')], unread_bazhu: 0, unread_broadcast: 0, unread_station: 0, unread_system: 1 },
    'acc-a',
  );
  cache1.setMessageSummary(makeSummary({ reply_me: 999 }), 'acc-a');
  cache1.setFans('acc-a', { items: [makeFan(999)], has_more: false, page: 1 }, 'acc-a');
  cache1.setPmContacts('acc-a', { items: [makePmContact(999)], hasMore: false, nextOffset: 1, totalUnread: 9 }, 'acc-a');

  // Account B stays isolated
  assert.equal(cache1.getNotices(), null);
  assert.equal(cache1.getMessageSummary(), null);
  assert.equal(cache1.getFans('acc-a'), null);
  assert.equal(cache1.getPmContacts('acc-a'), null);

  cache1.setMessageSummary(makeSummary({ reply_me: 2, at_me: 0, agree: 0, fans: 0, private_msg: 0, total: 2, unread_bazhu: 0 }), 'acc-b');
  cache1.setNotices(
    { items: [makeNotice('b-1', 'broadcast')], unread_bazhu: 0, unread_broadcast: 1, unread_station: 0, unread_system: 0 },
    'acc-b',
  );
  cache1.setFans('acc-b', { items: [makeFan(20)], has_more: false, page: 1 }, 'acc-b');

  // Switch back to Account A (also flushes Account B) and simulate cold restart by re-importing
  cache1.setScope('acc-a');

  const cache2 = await importFreshSwrCache('restart-2');
  assert.equal(cache2.scope, 'acc-a');
  assert.equal(cache2.getMessageSummary()?.reply_me, 7);
  assert.equal(cache2.getMessageSummary()?.unread_bazhu, 2);
  assert.deepEqual(cache2.getNotices()?.items.map((x) => x.id), ['a-1', 'a-2']);
  assert.deepEqual(cache2.getFans('acc-a')?.items.map((x) => x.portrait), ['tb.1.fan1', 'tb.1.fan2']);
  assert.deepEqual(cache2.getMessages('acc-a', 'replies')?.items.map((x) => x.id), ['r-a']);
  assert.deepEqual(cache2.getMessages('acc-a', 'mentions')?.items.map((x) => x.id), ['m-a']);
  assert.deepEqual(cache2.getAgreeMessages('acc-a')?.items.map((x) => x.id), ['ag-a']);
  assert.deepEqual(cache2.getPmContacts('acc-a')?.items.map((x) => x.uid), [101]);

  // Verify Account B restored separately and never leaked into A
  cache2.setScope('acc-b');
  assert.equal(cache2.getMessageSummary()?.reply_me, 2);
  assert.deepEqual(cache2.getNotices()?.items.map((x) => x.id), ['b-1']);
  assert.deepEqual(cache2.getFans('acc-b')?.items.map((x) => x.portrait), ['tb.1.fan20']);
  assert.equal(cache2.getPmContacts('acc-b'), null);
});

test('swrCache caps persisted fans (30) and notices (40) and handles quota retry + legacy V2 snapshots', async () => {
  const storage = createMemoryStorage();
  globalThis.localStorage = storage;
  globalThis.__mockApi = {};

  // Backward compatibility: legacy PersistedSnapshotV2 without fans/notices/messageSummary
  storage.setItem('tieba_prime_swr_last_scope', 'acc-legacy');
  storage.setItem(
    'tieba_prime_swr_v2:acc-legacy',
    JSON.stringify({
      version: 2,
      savedAt: Date.now(),
      pmContacts: [['acc-legacy:acc-legacy', { at: Date.now(), value: { items: [makePmContact(55)], hasMore: false, nextOffset: 1, totalUnread: 1 } }]],
    }),
  );

  const cacheLegacy = await importFreshSwrCache('legacy');
  assert.equal(cacheLegacy.scope, 'acc-legacy');
  assert.deepEqual(cacheLegacy.getPmContacts('acc-legacy')?.items.map((x) => x.uid), [55]);
  assert.equal(cacheLegacy.getNotices(), null);
  assert.equal(cacheLegacy.getFans('acc-legacy'), null);
  assert.equal(cacheLegacy.getMessageSummary(), null);

  // Caps test
  cacheLegacy.setScope('acc-cap');
  cacheLegacy.setFans(
    'acc-cap',
    { items: Array.from({ length: 50 }, (_, i) => makeFan(i)), has_more: true, page: 1 },
    'acc-cap',
  );
  cacheLegacy.setNotices(
    {
      items: Array.from({ length: 65 }, (_, i) => makeNotice(`n-${i}`, 'system')),
      unread_bazhu: 0,
      unread_broadcast: 0,
      unread_station: 0,
      unread_system: 1,
    },
    'acc-cap',
  );
  cacheLegacy.setScope('acc-other'); // flush acc-cap

  const rawCap = JSON.parse(storage.getItem('tieba_prime_swr_v2:acc-cap'));
  assert.equal(rawCap.fans[0][1].value.items.length, 30);
  assert.equal(rawCap.notices.value.items.length, 40);

  // Quota retry falls back to compact snapshot (fans 15, notices 20)
  cacheLegacy.setScope('acc-cap');
  cacheLegacy.setNotices(
    {
      items: Array.from({ length: 65 }, (_, i) => makeNotice(`c-${i}`, 'system')),
      unread_bazhu: 0,
      unread_broadcast: 0,
      unread_station: 0,
      unread_system: 1,
    },
    'acc-cap',
  );
  storage.setFailNextSet(true);
  cacheLegacy.setScope('acc-other');
  const rawCompact = JSON.parse(storage.getItem('tieba_prime_swr_v2:acc-cap'));
  assert.equal(rawCompact.fans[0][1].value.items.length, 15);
  assert.equal(rawCompact.notices.value.items.length, 20);
});

test('prewarmMessages fills all caches, deduplicates within TTL, swallows errors, and cancels on scope switch', async () => {
  const storage = createMemoryStorage();
  globalThis.localStorage = storage;

  const calls = [];
  globalThis.__mockApi = {
    messageSummary: async () => {
      calls.push('summary');
      return makeSummary({ reply_me: 3 });
    },
    officialNotices: async () => {
      calls.push('notices');
      return { items: [makeNotice('pw-1')], unread_bazhu: 0, unread_broadcast: 0, unread_station: 0, unread_system: 1 };
    },
    privateContacts: async () => {
      calls.push('pmContacts');
      return { contacts: [makePmContact(77)], has_more: false, next_offset: 1, total_unread: 1 };
    },
    messageReplies: async () => {
      calls.push('replies');
      return { items: [makeMsgItem('pw-r')], page: 1, has_more: false };
    },
    messageMentions: async () => {
      calls.push('mentions');
      throw new Error('network hiccup');
    },
    getAgreeMessages: async () => {
      calls.push('agrees');
      return { items: [makeAgreeItem('pw-ag')], page: 1, has_more: false };
    },
    fanMessages: async () => {
      calls.push('fans');
      return { items: [makeFan(7)], has_more: false };
    },
  };

  const cache = await importFreshSwrCache('prewarm');
  cache.setScope('acc-pw');
  await cache.prewarmMessages('acc-pw');

  assert.deepEqual(calls.sort(), ['agrees', 'fans', 'mentions', 'notices', 'pmContacts', 'replies', 'summary']);
  assert.equal(cache.getMessageSummary()?.reply_me, 3);
  assert.deepEqual(cache.getNotices()?.items.map((x) => x.id), ['pw-1']);
  assert.deepEqual(cache.getPmContacts('acc-pw')?.items.map((x) => x.uid), [77]);
  assert.deepEqual(cache.getMessages('acc-pw', 'replies')?.items.map((x) => x.id), ['pw-r']);
  assert.equal(cache.getMessages('acc-pw', 'mentions'), null);
  assert.deepEqual(cache.getAgreeMessages('acc-pw')?.items.map((x) => x.id), ['pw-ag']);
  assert.deepEqual(cache.getFans('acc-pw')?.items.map((x) => x.portrait), ['tb.1.fan7']);

  // Deduplicated within TTL
  const prevCount = calls.length;
  await cache.prewarmMessages('acc-pw');
  assert.equal(calls.length, prevCount);

  // Scope switch mid-flight must prevent wave2 writes into the new account
  let releaseNotices;
  globalThis.__mockApi = {
    messageSummary: async () => makeSummary({ reply_me: 88 }),
    officialNotices: () => new Promise((resolve) => { releaseNotices = resolve; }),
    privateContacts: async () => ({ contacts: [], has_more: false, next_offset: 0, total_unread: 0 }),
    messageReplies: async () => { throw new Error('should not run after switch'); },
    messageMentions: async () => { throw new Error('should not run after switch'); },
    getAgreeMessages: async () => { throw new Error('should not run after switch'); },
    fanMessages: async () => { throw new Error('should not run after switch'); },
  };

  cache.setScope('acc-mid');
  const pending = cache.prewarmMessages('acc-mid');
  cache.setScope('acc-next');
  releaseNotices({ items: [makeNotice('stale-mid')], unread_bazhu: 0, unread_broadcast: 0, unread_station: 0, unread_system: 1 });
  await pending;

  assert.equal(cache.scope, 'acc-next');
  assert.equal(cache.getNotices(), null);
  assert.equal(cache.getMessageSummary(), null);
});

test('static guards for MessagesView, PrivateMessagesPane, data.svelte.ts, and App.svelte', () => {
  const messagesView = read('src/lib/views/MessagesView.svelte');
  assert.match(messagesView, /workspace\.activeId !== 'page:messages'/);
  assert.doesNotMatch(messagesView, /workspace\.activeId !== 'messages'/);
  assert.match(messagesView, /swrCache\.setFans\(/);
  assert.match(messagesView, /swrCache\.getFans\(/);
  assert.match(messagesView, /data\.loadNotices\(/);
  assert.match(messagesView, /hydrateAccountState\(/);

  const pmPane = read('src/lib/components/messages/PrivateMessagesPane.svelte');
  assert.match(pmPane, /initialPmContacts/);
  assert.match(pmPane, /swrCache\.setPmContacts\([\s\S]*?targetAccountId,/);

  const dataStore = read('src/lib/stores/data.svelte.ts');
  assert.match(dataStore, /swrCache\.setNotices\(/);
  assert.match(dataStore, /swrCache\.getNotices\(/);
  assert.match(dataStore, /swrCache\.getMessageSummary\(\)/);
  assert.match(dataStore, /swrCache\.setMessageSummary\(/);

  const app = read('src/App.svelte');
  assert.match(app, /swrCache\.prewarmMessages\(/);
  assert.match(app, /clearTimeout\(timer\)/);
  assert.match(app, /cancelIdleCallback\(idleId\)/);
});
