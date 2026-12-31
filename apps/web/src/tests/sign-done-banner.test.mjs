// 在 apps/web 下执行：node --test src/tests/sign-done-banner.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webRoot = path.resolve(__dirname, '../..');

function createMemoryStorage() {
  const map = new Map();
  let failGet = false;
  let failSet = false;
  return {
    map,
    setFailGet(flag) {
      failGet = flag;
    },
    setFailSet(flag) {
      failSet = flag;
    },
    getItem(key) {
      if (failGet) throw new Error('SecurityError');
      return map.has(key) ? map.get(key) : null;
    },
    setItem(key, value) {
      if (failSet) throw new Error('QuotaExceededError');
      map.set(key, String(value));
    },
  };
}

function createFakeTimers() {
  let nextId = 1;
  const tasks = new Map();
  return {
    tasks,
    setTimer(fn, ms) {
      const id = nextId++;
      tasks.set(id, { fn, ms });
      return id;
    },
    clearTimer(id) {
      tasks.delete(id);
    },
    flushAll() {
      const entries = [...tasks.entries()];
      tasks.clear();
      for (const [, task] of entries) {
        task.fn();
      }
    },
    peekDelay() {
      const first = tasks.values().next().value;
      return first?.ms ?? null;
    },
  };
}

async function loadHelper() {
  const { output } = await build({
    root: webRoot,
    configFile: false,
    base: './',
    logLevel: 'error',
    build: {
      write: false,
      target: 'esnext',
      rollupOptions: {
        input: path.join(webRoot, 'src/lib/components/home/sign-done-banner.ts'),
        preserveEntrySignatures: 'strict',
      },
    },
  });
  const code = output[0].code;
  return import(`data:text/javascript;base64,${Buffer.from(code, 'utf8').toString('base64')}`);
}

const helperPromise = loadHelper();

test('getBeijingDateKey uses Asia/Shanghai UTC+8 boundary and storage key matches tp.signDoneSeen.<accountKey>', async () => {
  const { getBeijingDateKey, signDoneStorageKey, SIGN_DONE_HIDE_MS } = await helperPromise;
  // 2026-12-30T15:59:59Z -> 2026-12-30 23:59:59 CST
  assert.equal(getBeijingDateKey(Date.parse('2026-12-30T15:59:59Z')), '2026-12-30');
  // 2026-12-30T16:00:00Z -> 2026-12-31 00:00:00 CST
  assert.equal(getBeijingDateKey(Date.parse('2026-12-30T16:00:00Z')), '2026-12-31');
  assert.equal(signDoneStorageKey('acc-1'), 'tp.signDoneSeen.acc-1');
  assert.equal(SIGN_DONE_HIDE_MS, 8000);
  assert.ok(SIGN_DONE_HIDE_MS <= 10_000);
});

test('unfinished, signing, or failed states always remain visible and never persist seen', async () => {
  const { createSignDoneBannerController, readSignDoneSeenDate } = await helperPromise;
  const storage = createMemoryStorage();
  const timers = createFakeTimers();
  const nowMs = Date.parse('2026-12-31T02:00:00Z');
  const ctrl = createSignDoneBannerController({
    storage,
    now: () => nowMs,
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });

  const cases = [
    { total: 10, signed: 5, failed: 0, signing: false },
    { total: 10, signed: 10, failed: 0, signing: true },
    { total: 10, signed: 9, failed: 1, signing: false },
    { total: 10, signed: 10, failed: 1, signing: false },
  ];

  for (const state of cases) {
    const res = ctrl.sync({ accountKey: 'acc-1', state, paneVisible: true });
    assert.equal(ctrl.shouldShow('acc-1', res.dateKey, state, true), true);
    assert.equal(timers.tasks.size, 0);
    assert.equal(readSignDoneSeenDate('acc-1', storage), null);
  }
});

test('all-signed first visit today shows once, auto-hides at 8s, and persists seen', async () => {
  const { createSignDoneBannerController, readSignDoneSeenDate, SIGN_DONE_HIDE_MS } =
    await helperPromise;
  const storage = createMemoryStorage();
  const timers = createFakeTimers();
  let visibilityChanges = 0;
  const nowMs = Date.parse('2026-12-31T02:00:00Z');
  const doneState = { total: 12, signed: 12, failed: 0, signing: false };

  const ctrl = createSignDoneBannerController({
    storage,
    now: () => nowMs,
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
    onVisibilityChange: () => {
      visibilityChanges += 1;
    },
  });

  const res = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(res.dateKey, '2026-12-31');
  assert.equal(res.active, true);
  assert.equal(ctrl.shouldShow('acc-1', res.dateKey, doneState, true), true);
  assert.equal(timers.peekDelay(), SIGN_DONE_HIDE_MS);
  assert.equal(readSignDoneSeenDate('acc-1', storage), '2026-12-31');
  assert.equal(storage.map.get('tp.signDoneSeen.acc-1'), JSON.stringify({ date: '2026-12-31' }));

  timers.flushAll();
  assert.equal(visibilityChanges, 1);
  assert.equal(ctrl.shouldShow('acc-1', res.dateKey, doneState, true), false);
});

test('leaving and re-entering page same Beijing day (even before 8s) hides immediately', async () => {
  const { createSignDoneBannerController } = await helperPromise;
  const storage = createMemoryStorage();
  const timers = createFakeTimers();
  const nowMs = Date.parse('2026-12-31T02:00:00Z');
  const doneState = { total: 5, signed: 5, failed: 0, signing: false };

  // In-place hide/show (e.g. ForumsHubView kept mounted in App.svelte)
  const ctrl = createSignDoneBannerController({
    storage,
    now: () => nowMs,
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });

  const first = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(ctrl.shouldShow('acc-1', first.dateKey, doneState, true), true);
  assert.equal(timers.tasks.size, 1);

  ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: false });
  assert.equal(timers.tasks.size, 0);

  const returned = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(returned.active, false);
  assert.equal(ctrl.shouldShow('acc-1', returned.dateKey, doneState, true), false);

  // Remount (e.g. HomeView switching sub-tab back to forums)
  const remounted = createSignDoneBannerController({
    storage,
    now: () => nowMs,
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });
  const afterRemount = remounted.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(afterRemount.active, false);
  assert.equal(remounted.shouldShow('acc-1', afterRemount.dateKey, doneState, true), false);
});

test('switching account or advancing to next Beijing date shows banner again once', async () => {
  const { createSignDoneBannerController } = await helperPromise;
  const storage = createMemoryStorage();
  const timers = createFakeTimers();
  let nowMs = Date.parse('2026-12-31T15:50:00Z'); // 2026-12-31 23:50 CST
  const doneState = { total: 8, signed: 8, failed: 0, signing: false };

  const ctrl = createSignDoneBannerController({
    storage,
    now: () => nowMs,
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });

  const acc1Day1 = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(ctrl.shouldShow('acc-1', acc1Day1.dateKey, doneState, true), true);
  timers.flushAll();
  assert.equal(ctrl.shouldShow('acc-1', acc1Day1.dateKey, doneState, true), false);

  // Switch to acc-2 on same Beijing day
  const acc2Day1 = ctrl.sync({ accountKey: 'acc-2', state: doneState, paneVisible: true });
  assert.equal(acc2Day1.dateKey, '2026-12-31');
  assert.equal(acc2Day1.active, true);
  assert.equal(ctrl.shouldShow('acc-2', acc2Day1.dateKey, doneState, true), true);
  timers.flushAll();
  assert.equal(ctrl.shouldShow('acc-2', acc2Day1.dateKey, doneState, true), false);

  // Switch back to acc-1 on same Beijing day -> still hidden
  const acc1Again = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(acc1Again.active, false);
  assert.equal(ctrl.shouldShow('acc-1', acc1Again.dateKey, doneState, true), false);

  // Advance past Beijing midnight (2026-12-31T16:05:00Z -> 2027-01-01 00:05 CST)
  nowMs = Date.parse('2026-12-31T16:05:00Z');
  const acc1Day2 = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(acc1Day2.dateKey, '2027-01-01');
  assert.equal(acc1Day2.active, true);
  assert.equal(ctrl.shouldShow('acc-1', acc1Day2.dateKey, doneState, true), true);
});

test('transitioning from signing -> all done shows banner once even if seen earlier today', async () => {
  const { createSignDoneBannerController, markSignDoneSeen } = await helperPromise;
  const storage = createMemoryStorage();
  const timers = createFakeTimers();
  const nowMs = Date.parse('2026-12-31T04:00:00Z');
  markSignDoneSeen('acc-1', '2026-12-31', storage);

  const ctrl = createSignDoneBannerController({
    storage,
    now: () => nowMs,
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });

  // User follows a new unsigned forum and clicks 一键签到
  const signingState = { total: 6, signed: 5, failed: 0, signing: true };
  ctrl.sync({ accountKey: 'acc-1', state: signingState, paneVisible: true });
  assert.equal(ctrl.shouldShow('acc-1', '2026-12-31', signingState, true), true);

  // Sign finishes -> all done
  const doneState = { total: 6, signed: 6, failed: 0, signing: false };
  const finished = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(finished.active, true);
  assert.equal(ctrl.shouldShow('acc-1', '2026-12-31', doneState, true), true);
  assert.equal(timers.peekDelay(), 8000);

  // Auto-hide after 8s
  timers.flushAll();
  assert.equal(ctrl.shouldShow('acc-1', '2026-12-31', doneState, true), false);
});

test('storage errors fail safely without throwing', async () => {
  const { createSignDoneBannerController, hasSeenSignDoneToday, markSignDoneSeen } =
    await helperPromise;
  const storage = createMemoryStorage();
  storage.setFailGet(true);
  storage.setFailSet(true);
  const timers = createFakeTimers();
  const doneState = { total: 3, signed: 3, failed: 0, signing: false };

  assert.equal(hasSeenSignDoneToday('acc-1', '2026-12-31', storage), false);
  assert.equal(markSignDoneSeen('acc-1', '2026-12-31', storage), false);

  const ctrl = createSignDoneBannerController({
    storage,
    now: () => Date.parse('2026-12-31T02:00:00Z'),
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });
  const res = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(res.active, true);
  timers.flushAll();
  assert.equal(ctrl.shouldShow('acc-1', res.dateKey, doneState, true), false);
});

test('background completion does not mark seen until pane becomes visible', async () => {
  const { createSignDoneBannerController, readSignDoneSeenDate } = await helperPromise;
  const storage = createMemoryStorage();
  const timers = createFakeTimers();
  const nowMs = Date.parse('2026-12-31T02:00:00Z');
  const doneState = { total: 4, signed: 4, failed: 0, signing: false };

  const ctrl = createSignDoneBannerController({
    storage,
    now: () => nowMs,
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });

  ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: false });
  assert.equal(readSignDoneSeenDate('acc-1', storage), null);
  assert.equal(timers.tasks.size, 0);

  const visible = ctrl.sync({ accountKey: 'acc-1', state: doneState, paneVisible: true });
  assert.equal(visible.active, true);
  assert.equal(readSignDoneSeenDate('acc-1', storage), '2026-12-31');
  assert.equal(timers.tasks.size, 1);
});

test('ForumsHubContent integrates sign-done-banner controller and guards pane visibility', () => {
  const src = fs.readFileSync(
    path.join(webRoot, 'src/lib/components/home/ForumsHubContent.svelte'),
    'utf8',
  );
  assert.match(src, /createSignDoneBannerController/);
  assert.match(src, /signDoneController\.sync\(/);
  assert.match(src, /signDoneController\.dispose\(/);
  assert.match(src, /\{#if showSignProgressBar\}/);
  assert.match(src, /failedSignCount === 0/);
});
