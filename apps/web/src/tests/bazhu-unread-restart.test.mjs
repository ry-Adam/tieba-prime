import assert from 'node:assert/strict';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { build } from 'vite';

const root = fileURLToPath(new URL('../..', import.meta.url));
const { output } = await build({
  root, configFile: false, base: './', logLevel: 'error',
  resolve: { alias: { $lib: root + '/src/lib' } },
  plugins: [svelte(), {
    name: 'store-test',
    resolveId: (id) => id === 'test-entry' ? id : null,
    load: (id) => id !== 'test-entry' ? null : `
      export { data } from '$lib/stores/data.svelte';
      export { swrCache } from '$lib/stores/swr-cache';
      export { api } from '$lib/api';
    `,
  }],
  build: {
    write: false, target: 'esnext',
    rollupOptions: { input: 'test-entry', preserveEntrySignatures: 'strict' },
  },
});

function buildStore(tag) {
  const code = Buffer.from(output[0].code + `\n// reload: ${tag}`).toString('base64');
  return import(`data:text/javascript;base64,${code}`);
}

test('吧主通知消气泡后重启仍为零，新增通知和申诉会重新点亮', async () => {
  const values = new Map();
  globalThis.window = Object.assign(new EventTarget(), { innerWidth: 390, innerHeight: 844 });
  globalThis.document = Object.assign(new EventTarget(), { visibilityState: 'visible' });
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: {
      getItem: (key) => values.get(key) ?? null,
      setItem: (key, value) => values.set(key, value),
      removeItem: (key) => values.delete(key),
    },
  });

  const account = { id: 'acc-a', is_default: true };
  const notice = { id: 'notice-1', category: 'bazhu', unread: true, fid: 1, title: '吧务通知', content: '' };
  let items = [notice];
  let pending = 3;
  function connect({ data, api }) {
    data.accounts.value = [account];
    data.forums.value = [{ fid: 1, bawu_role: 'small' }];
    api.officialNotices = async () => ({ items, unread_bazhu: items.length });
    api.moderation.reminders = async () => ({ forums: [{ fid: 1, pending_appeals: pending }] });
  }

  const first = await buildStore('first');
  first.data.resetForAccountSwitch(account.id);
  connect(first);
  await first.data.loadNotices();
  await first.data.refreshModerationReminders(true);
  assert.equal(first.data.unreadMessages, 4);
  first.data.markNoticesSeen('bazhu', first.data.notices);
  assert.equal(first.data.unreadMessages, 0);
  // 切换回账号，确保写入磁盘的快照仍包含后端标为未读的原始通知。
  first.swrCache.setScope('guest');
  first.swrCache.setScope(account.id);

  const restarted = await buildStore('restarted');
  assert.equal(restarted.data.notices.length, 1);
  assert.equal(restarted.data.unreadMessages, 0);
  connect(restarted);
  await restarted.data.loadNotices();
  await restarted.data.refreshModerationReminders(true);
  assert.equal(restarted.data.unreadMessages, 0);

  items = [notice, { ...notice, id: 'notice-2' }];
  await restarted.data.loadNotices();
  assert.equal(restarted.data.unreadMessages, 1);

  pending = 2;
  await restarted.data.refreshModerationReminders(true);
  assert.equal(restarted.data.unreadMessages, 1);
  pending = 3;
  await restarted.data.refreshModerationReminders(true);
  assert.equal(restarted.data.unreadMessages, 2);
  first.swrCache.clear();
  restarted.swrCache.clear();
});
