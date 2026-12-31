import assert from 'node:assert/strict';
import fs from 'node:fs';
import Module from 'node:module';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {
  TIEBA_PCMSG_URL,
  isAllowedEmbeddedBaiduHost,
  isBaiduCookieDomain,
  normalizeAccountKey,
  unwrapExternalUrl,
} from '../src/shared/tieba-url';
import type * as BrowserTabsModule from '../src/main/browser-tabs';
import type { CoreProcessManager } from '../src/main/core-process';
import type { DesktopEvent } from '../src/shared/types';
import type { ViewportCoordinator } from '../src/main/viewport-coordinator';

type Listener = (...args: unknown[]) => void;

interface FakeTabHarnessOptions {
  fetchAccountCookies?: BrowserTabsModule.FetchDesktopAccountCookiesFn;
  existingCookies?: Array<{ name: string; value: string; domain?: string }>;
  userDataDir?: string;
  maxTabs?: number;
  isPackaged?: boolean;
}

function createFakeTabHarness(options: FakeTabHarnessOptions = {}) {
  const createdPartitions: string[] = [];
  const externalUrls: string[] = [];
  const emittedEvents: DesktopEvent[] = [];
  const loadedUrls: string[] = [];
  const permissionRequests: boolean[] = [];
  const permissionChecks: boolean[] = [];
  const downloadListeners = new Map<string, Listener[]>();
  const clearedPartitions: string[] = [];
  const setCookiesCalls: Array<Record<string, unknown>> = [];
  const cookieChangedListeners = new Map<string, Listener[]>();
  let lastWindowOpenHandler: ((details: { url: string }) => { action: string }) | null = null;
  let lastListeners = new Map<string, Listener[]>();
  let lastContextMenuTemplate: Array<{ label?: string; submenu?: Array<{ label?: string; click?: () => void }> }> = [];

  class FakeWebContents {
    private listeners = new Map<string, Listener[]>();
    constructor() {
      lastListeners = this.listeners;
    }
    on(event: string, fn: Listener) {
      const list = this.listeners.get(event) ?? [];
      list.push(fn);
      this.listeners.set(event, list);
    }
    removeListener(event: string, fn: Listener) {
      const list = this.listeners.get(event) ?? [];
      this.listeners.set(
        event,
        list.filter((item) => item !== fn),
      );
    }
    setWindowOpenHandler(fn: (details: { url: string }) => { action: string }) {
      lastWindowOpenHandler = fn;
    }
    getUserAgent() {
      return 'Mozilla/5.0 Electron/35.7.5 Chrome/134.0';
    }
    setUserAgent() {}
    isDestroyed() {
      return false;
    }
    getURL() {
      return loadedUrls[loadedUrls.length - 1] ?? '';
    }
    getTitle() {
      return '贴吧私信';
    }
    isLoading() {
      return false;
    }
    navigationHistory = { canGoBack: () => false, canGoForward: () => false };
    canGoBack() {
      return false;
    }
    canGoForward() {
      return false;
    }
    async loadURL(url: string) {
      loadedUrls.push(url);
    }
    emit(event: string, ...args: unknown[]) {
      for (const fn of this.listeners.get(event) ?? []) {
        fn(...args);
      }
    }
  }

  class FakeWebContentsView {
    webContents = new FakeWebContents();
    constructor(_opts: unknown) {}
  }

  const internalModule = Module as unknown as {
    _load: (request: string, parent: NodeModule | null, isMain: boolean) => unknown;
  };
  const originalLoad = internalModule._load;
  internalModule._load = function patchedLoad(request, parent, isMain) {
    if (request === 'electron') {
      return {
        Menu: {
          buildFromTemplate: (
            template: Array<{ label?: string; submenu?: Array<{ label?: string; click?: () => void }> }>,
          ) => {
            lastContextMenuTemplate = template;
            return { popup: () => {} };
          },
        },
        WebContentsView: FakeWebContentsView,
        clipboard: { writeText: () => {} },
        shell: {
          openExternal: async (url: string) => {
            externalUrls.push(url);
          },
        },
        session: {
          fromPartition: (part: string) => {
            createdPartitions.push(part);
            return {
              getUserAgent: () => 'Mozilla/5.0 Electron/35.7.5 Chrome/134.0',
              setUserAgent: () => {},
              setPermissionRequestHandler: (
                handler: (_wc: unknown, _perm: string, cb: (allow: boolean) => void) => void,
              ) => {
                handler({}, 'media', (allow) => permissionRequests.push(allow));
              },
              setPermissionCheckHandler: (handler: () => boolean) => {
                permissionChecks.push(handler());
              },
              on: (event: string, fn: Listener) => {
                if (event === 'will-download') {
                  const list = downloadListeners.get(part) ?? [];
                  list.push(fn);
                  downloadListeners.set(part, list);
                }
              },
              clearStorageData: async () => {
                clearedPartitions.push(`storage:${part}`);
              },
              clearCache: async () => {
                clearedPartitions.push(`cache:${part}`);
              },
              cookies: {
                get: async () => options.existingCookies ?? [],
                set: async (details: Record<string, unknown>) => {
                  setCookiesCalls.push(details);
                  for (const fn of cookieChangedListeners.get(part) ?? []) {
                    fn({}, { name: details.name, value: details.value, domain: details.domain }, 'explicit', false);
                  }
                },
                on: (event: string, fn: Listener) => {
                  if (event === 'changed') {
                    const list = cookieChangedListeners.get(part) ?? [];
                    list.push(fn);
                    cookieChangedListeners.set(part, list);
                  }
                },
                removeListener: (event: string, fn: Listener) => {
                  if (event === 'changed') {
                    const list = cookieChangedListeners.get(part) ?? [];
                    cookieChangedListeners.set(
                      part,
                      list.filter((item) => item !== fn),
                    );
                  }
                },
              },
            };
          },
        },
      };
    }
    return originalLoad.call(this, request, parent, isMain);
  };

  let BrowserTabManagerCtor: typeof BrowserTabsModule.BrowserTabManager;
  let partitionForAccountFn: typeof BrowserTabsModule.partitionForAccount;
  let appendLoginTraceFn: typeof BrowserTabsModule.appendLoginTrace;
  let maxConcurrentTabsVal: number;
  try {
    const resolved = require.resolve('../src/main/browser-tabs');
    delete require.cache[resolved];
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    const mod = require(resolved) as typeof BrowserTabsModule;
    BrowserTabManagerCtor = mod.BrowserTabManager;
    partitionForAccountFn = mod.partitionForAccount;
    appendLoginTraceFn = mod.appendLoginTrace;
    maxConcurrentTabsVal = mod.MAX_CONCURRENT_TABS;
  } finally {
    internalModule._load = originalLoad;
  }

  let activeWebTabId: string | null = null;
  const manager = new BrowserTabManagerCtor({
    mainWindow: {} as Electron.BrowserWindow,
    coordinator: {
      registerView: () => {},
      unregisterView: () => {},
      setActiveTab: (tabId: string | null) => {
        activeWebTabId = tabId;
        return { activeWebTabId };
      },
      getState: () => ({ activeWebTabId }),
    } as unknown as ViewportCoordinator,
    viewBinder: {
      bind: () => {},
      unbind: () => {},
    },
    coreProcess: {} as unknown as CoreProcessManager,
    fetchAccountCookies: options.fetchAccountCookies,
    userDataDir: options.userDataDir,
    maxTabs: options.maxTabs,
    isPackaged: options.isPackaged,
    emitEvent: (ev) => emittedEvents.push(ev),
    openExternalUrl: (url) => {
      externalUrls.push(url);
    },
  });

  return {
    manager,
    partitionForAccount: partitionForAccountFn,
    appendLoginTrace: appendLoginTraceFn,
    MAX_CONCURRENT_TABS: maxConcurrentTabsVal,
    createdPartitions,
    externalUrls,
    emittedEvents,
    loadedUrls,
    permissionRequests,
    permissionChecks,
    downloadListeners,
    clearedPartitions,
    setCookiesCalls,
    getWindowOpenHandler: () => lastWindowOpenHandler,
    getListeners: () => lastListeners,
    getContextMenuTemplate: () => lastContextMenuTemplate,
    getCookieChangedCount: (part: string) => cookieChangedListeners.get(part)?.length ?? 0,
  };
}

test('isAllowedEmbeddedBaiduHost enforces exact HTTPS Baidu/Tieba allowlist', () => {
  // Allowed exact hosts over https:
  assert.equal(isAllowedEmbeddedBaiduHost('https://tieba.baidu.com/'), true);
  assert.equal(isAllowedEmbeddedBaiduHost(TIEBA_PCMSG_URL), true);
  assert.equal(isAllowedEmbeddedBaiduHost('https://passport.baidu.com/v2/?login'), true);
  assert.equal(isAllowedEmbeddedBaiduHost('https://wappass.baidu.com/passport/'), true);
  assert.equal(isAllowedEmbeddedBaiduHost('https://im.baidu.com/'), true);
  assert.equal(isAllowedEmbeddedBaiduHost('https://jump2.bdimg.com/safecheck/index'), true);

  // Rejected phishing, non-HTTPS, credential-confusion, and unsafe schemes:
  assert.equal(isAllowedEmbeddedBaiduHost('http://tieba.baidu.com/'), false);
  assert.equal(isAllowedEmbeddedBaiduHost('https://tieba.baidu.com.evil.com/'), false);
  assert.equal(isAllowedEmbeddedBaiduHost('https://evil.com/?next=tieba.baidu.com'), false);
  assert.equal(isAllowedEmbeddedBaiduHost('https://tieba.baidu.com@evil.com/'), false);
  assert.equal(isAllowedEmbeddedBaiduHost('https://sub.tieba.baidu.com/'), false);
  assert.equal(isAllowedEmbeddedBaiduHost('javascript:alert(1)'), false);
  assert.equal(isAllowedEmbeddedBaiduHost('file:///etc/passwd'), false);
  assert.equal(isAllowedEmbeddedBaiduHost('data:text/html,<script>alert(1)</script>'), false);
  assert.equal(isAllowedEmbeddedBaiduHost('not a url'), false);
});

test('embedded DM tab stays in explicit account partition and never falls back to default', () => {
  const harness = createFakeTabHarness();
  const info = harness.manager.openTab({
    url: TIEBA_PCMSG_URL,
    accountKey: 'mod_account_42',
    label: '主力吧务',
    role: 'moderator',
    activate: true,
  });

  assert.equal(info.accountKey, 'mod_account_42');
  assert.equal(info.url, TIEBA_PCMSG_URL);
  assert.deepEqual(harness.createdPartitions, ['persist:tb-acc-mod_account_42']);
  assert.deepEqual(harness.loadedUrls, [TIEBA_PCMSG_URL]);

  // Blank, missing, or 'default' accountKey must throw instead of falling back.
  assert.throws(() =>
    harness.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: '   ',
    }),
  );
  assert.throws(() =>
    harness.manager.openTab({
      url: TIEBA_PCMSG_URL,
    }),
  );
  assert.throws(() =>
    harness.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: 'default',
    }),
  );

  // Explicit login tab continues using its dedicated isolated partition.
  const loginTab = harness.manager.openTab({
    url: 'https://passport.baidu.com/v2/?login',
    isLoginTab: true,
    activate: false,
  });
  assert.match(loginTab.accountKey, /^login_/);

  // Non-allowlisted host must be refused on openTab.
  assert.throws(() =>
    harness.manager.openTab({
      url: 'https://tieba.baidu.com.evil.com/phish',
      accountKey: 'mod_account_42',
    }),
  );
});

test('will-navigate, will-redirect, and setWindowOpenHandler block phishing links and emit external-url-request events', async () => {
  const harness = createFakeTabHarness();
  harness.manager.openTab({
    url: TIEBA_PCMSG_URL,
    accountKey: 'acc_7',
    activate: true,
  });

  const listeners = harness.getListeners();
  const willNavigate = listeners.get('will-navigate')?.[0];
  const willRedirect = listeners.get('will-redirect')?.[0];
  const willFrameNavigate = listeners.get('will-frame-navigate')?.[0];
  const certError = listeners.get('certificate-error')?.[0];
  assert.ok(willNavigate);
  assert.ok(willRedirect);
  assert.ok(willFrameNavigate);
  assert.ok(certError);

  const requestedUrls = () =>
    harness.emittedEvents
      .filter((e): e is Extract<DesktopEvent, { type: 'external-url-request' }> => e.type === 'external-url-request')
      .map((e) => e.url);

  // Allowed Baidu host must not be prevented.
  let prevented = false;
  willNavigate({ preventDefault: () => { prevented = true; } }, 'https://im.baidu.com/chat');
  assert.equal(prevented, false);

  // External phishing link must be prevented and emitted for confirmation (not blindly opened).
  prevented = false;
  willNavigate(
    { preventDefault: () => { prevented = true; } },
    'https://tieba.baidu.com.evil.com/login',
  );
  assert.equal(prevented, true);
  assert.deepEqual(harness.externalUrls, []);
  assert.deepEqual(requestedUrls(), ['https://tieba.baidu.com.evil.com/login']);

  // Redirect to unsafe scheme must be prevented and NOT emitted.
  prevented = false;
  willRedirect({ preventDefault: () => { prevented = true; } }, 'javascript:alert(1)');
  assert.equal(prevented, true);
  assert.equal(requestedUrls().length, 1);

  // window.open to external HTTPS link must deny popup and emit confirmation request.
  const handler = harness.getWindowOpenHandler();
  assert.ok(handler);
  const res = handler({ url: 'https://example.org/ad' });
  assert.equal(res.action, 'deny');
  assert.deepEqual(requestedUrls(), [
    'https://tieba.baidu.com.evil.com/login',
    'https://example.org/ad',
  ]);

  // navigateTab to external HTTPS link must return ok: false and emit confirmation request.
  const activeId = harness.manager.listTabs()[0]?.id;
  assert.ok(activeId);
  const navRes = harness.manager.navigateTab(activeId, {
    type: 'url',
    url: 'https://phish.example/steal',
  });
  assert.equal(navRes.ok, false);
  assert.deepEqual(requestedUrls(), [
    'https://tieba.baidu.com.evil.com/login',
    'https://example.org/ad',
    'https://phish.example/steal',
  ]);

  // R4P-03: confirmExternalUrl accepts ONLY one-time tokens emitted by ejectExternalUrl.
  const externalEvents = harness.emittedEvents.filter(
    (e): e is Extract<DesktopEvent, { type: 'external-url-request' }> =>
      e.type === 'external-url-request',
  );
  assert.equal(externalEvents.length, 3);
  for (const ev of externalEvents) {
    assert.match(ev.token, /^[0-9a-f]{64}$/);
  }

  const validToken = externalEvents[1]!.token;
  const confirmRes = await harness.manager.confirmExternalUrl(validToken);
  assert.deepEqual(confirmRes, { ok: true });
  assert.deepEqual(harness.externalUrls, ['https://example.org/ad']);

  // Replay of the same token must fail.
  const replayRes = await harness.manager.confirmExternalUrl(validToken);
  assert.equal(replayRes.ok, false);
  assert.ok(replayRes.error);
  assert.deepEqual(harness.externalUrls, ['https://example.org/ad']);

  // Raw URL or forged token must fail without opening anything.
  const rawUrlRes = await harness.manager.confirmExternalUrl('https://example.org/confirmed');
  assert.equal(rawUrlRes.ok, false);
  const unsafeRes = await harness.manager.confirmExternalUrl('javascript:alert(1)');
  assert.equal(unsafeRes.ok, false);
  assert.deepEqual(harness.externalUrls, ['https://example.org/ad']);

  // certificate-error always prevents default and invokes callback(false).
  let certPrevented = false;
  let certTrusted: boolean | null = null;
  certError(
    { preventDefault: () => { certPrevented = true; } },
    'https://tieba.baidu.com/',
    'ERR_CERT_AUTHORITY_INVALID',
    {},
    (trusted: boolean) => { certTrusted = trusted; },
  );
  assert.equal(certPrevented, true);
  assert.equal(certTrusted, false);

  // will-frame-navigate allows about:blank and Baidu hosts, blocks third-party frames.
  let framePrevented = false;
  willFrameNavigate({ url: 'about:blank', isMainFrame: false, preventDefault: () => { framePrevented = true; } });
  assert.equal(framePrevented, false);
  willFrameNavigate({ url: 'https://evil-tracker.example/frame', isMainFrame: false, preventDefault: () => { framePrevented = true; } });
  assert.equal(framePrevented, true);
});

test('unwrapExternalUrl unwraps Tieba jump wrappers and rejects unsafe schemes', () => {
  assert.deepEqual(unwrapExternalUrl('https://example.com/path?a=1'), {
    targetUrl: 'https://example.com/path?a=1',
    host: 'example.com',
    unwrapped: false,
  });

  const safecheck = `https://jump2.bdimg.com/safecheck/index?url=${encodeURIComponent('https://github.com/rust-lang')}`;
  assert.deepEqual(unwrapExternalUrl(safecheck), {
    targetUrl: 'https://github.com/rust-lang',
    host: 'github.com',
    unwrapped: true,
  });

  const checkurl = `https://tieba.baidu.com/mo/q/checkurl?url=${encodeURIComponent('https://docs.rs/tokio')}`;
  assert.deepEqual(unwrapExternalUrl(checkurl), {
    targetUrl: 'https://docs.rs/tokio',
    host: 'docs.rs',
    unwrapped: true,
  });

  const nested = `https://jump2.bdimg.com/safecheck/index?url=${encodeURIComponent(checkurl)}`;
  assert.deepEqual(unwrapExternalUrl(nested), {
    targetUrl: 'https://docs.rs/tokio',
    host: 'docs.rs',
    unwrapped: true,
  });

  assert.equal(unwrapExternalUrl('javascript:alert(1)'), null);
  assert.equal(unwrapExternalUrl('file:///etc/passwd'), null);
  assert.equal(
    unwrapExternalUrl(`https://jump2.bdimg.com/safecheck/index?url=${encodeURIComponent('javascript:alert(1)')}`),
    null,
  );
});

test('hardenSession attaches will-download once per partition and clearAccountSession clears storage and cache', async () => {
  const harness = createFakeTabHarness();
  harness.manager.openTab({
    url: TIEBA_PCMSG_URL,
    accountKey: 'acc_shared',
    activate: true,
  });
  harness.manager.openTab({
    url: 'https://tieba.baidu.com/',
    accountKey: 'acc_shared',
    activate: false,
  });

  assert.equal(harness.permissionRequests.every((allow) => allow === false), true);
  assert.equal(harness.permissionChecks.every((allow) => allow === false), true);
  assert.equal(harness.downloadListeners.get('persist:tb-acc-acc_shared')?.length, 1);

  await assert.rejects(() => harness.manager.clearAccountSession('   '));
  const res = await harness.manager.clearAccountSession('acc_shared');
  assert.deepEqual(res, { ok: true });
  assert.equal(harness.manager.listTabs().length, 0);
  assert.deepEqual(harness.clearedPartitions, [
    'storage:persist:tb-acc-acc_shared',
    'cache:persist:tb-acc-acc_shared',
  ]);
  assert.equal(harness.partitionForAccount('acc_shared'), 'persist:tb-acc-acc_shared');
});

test('R6F-02: isBaiduCookieDomain enforces exact domain boundary', () => {
  assert.equal(isBaiduCookieDomain('baidu.com'), true);
  assert.equal(isBaiduCookieDomain('.baidu.com'), true);
  assert.equal(isBaiduCookieDomain('tieba.baidu.com'), true);
  assert.equal(isBaiduCookieDomain('.tieba.baidu.com'), true);
  assert.equal(isBaiduCookieDomain('BAIDU.COM'), true);

  assert.equal(isBaiduCookieDomain('evil-baidu.com'), false);
  assert.equal(isBaiduCookieDomain('baidu.com.attacker.test'), false);
  assert.equal(isBaiduCookieDomain('evil.com'), false);
  assert.equal(isBaiduCookieDomain('...'), false);
  assert.equal(isBaiduCookieDomain(''), false);
});

test('one-way cookie pre-injection injects BDUSS+STOKEN securely, skips duplicates/login/fixture, and guards echo', async () => {
  const logs: string[] = [];
  const origWarn = console.warn;
  const origLog = console.log;
  console.warn = (...args: unknown[]) => logs.push(args.join(' '));
  console.log = (...args: unknown[]) => logs.push(args.join(' '));

  try {
    // 1. Normal non-login tab injects BDUSS + STOKEN with hardened attributes before loadURL.
    const bdussSecret = 'SUPER_SECRET_BDUSS_VALUE_12345';
    const stokenSecret = 'SUPER_SECRET_STOKEN_VALUE_67890';
    const h1 = createFakeTabHarness({
      fetchAccountCookies: async () => ({
        skipped: false,
        bduss: bdussSecret,
        stoken: stokenSecret,
      }),
    });
    h1.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: 'acc_inject',
      activate: true,
    });
    await new Promise((r) => setTimeout(r, 30));

    assert.equal(h1.setCookiesCalls.length, 2);
    assert.deepEqual(h1.setCookiesCalls[0], {
      url: 'https://tieba.baidu.com',
      name: 'BDUSS',
      value: bdussSecret,
      domain: '.baidu.com',
      path: '/',
      secure: true,
      httpOnly: true,
      sameSite: 'lax',
    });
    assert.deepEqual(h1.setCookiesCalls[1], {
      url: 'https://tieba.baidu.com',
      name: 'STOKEN',
      value: stokenSecret,
      domain: '.baidu.com',
      path: '/',
      secure: true,
      httpOnly: true,
      sameSite: 'lax',
    });
    assert.deepEqual(h1.loadedUrls, [TIEBA_PCMSG_URL]);
    assert.equal(logs.join('\n').includes(bdussSecret), false);
    assert.equal(logs.join('\n').includes(stokenSecret), false);

    // 2. Same SHA-256 fingerprint skips cookies.set.
    const h2 = createFakeTabHarness({
      existingCookies: [
        { name: 'BDUSS', value: bdussSecret, domain: '.baidu.com' },
        { name: 'STOKEN', value: stokenSecret, domain: '.baidu.com' },
      ],
      fetchAccountCookies: async () => ({
        skipped: false,
        bduss: bdussSecret,
        stoken: stokenSecret,
      }),
    });
    h2.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: 'acc_same',
      activate: true,
    });
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(h2.setCookiesCalls.length, 0);
    assert.deepEqual(h2.loadedUrls, [TIEBA_PCMSG_URL]);

    // 3. Login tab never invokes pre-injection.
    let loginFetchCalled = false;
    const h3 = createFakeTabHarness({
      fetchAccountCookies: async () => {
        loginFetchCalled = true;
        return { skipped: false, bduss: bdussSecret };
      },
    });
    h3.manager.openTab({
      url: 'https://passport.baidu.com/v2/?login',
      isLoginTab: true,
      activate: false,
    });
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(loginFetchCalled, false);
    assert.equal(h3.setCookiesCalls.length, 0);

    // 4. skipped: true (fixture mode) or null fallback skips cookies.set and still loads URL.
    const h4 = createFakeTabHarness({
      fetchAccountCookies: async () => ({ skipped: true }),
    });
    h4.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: 'acc_fixture',
      activate: true,
    });
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(h4.setCookiesCalls.length, 0);
    assert.deepEqual(h4.loadedUrls, [TIEBA_PCMSG_URL]);

    // 5. Echo guard suppresses login cookie watcher while pre-injection runs.
    const h5 = createFakeTabHarness({
      fetchAccountCookies: async () => ({
        skipped: false,
        bduss: bdussSecret,
        stoken: stokenSecret,
      }),
    });
    h5.manager.openTab({
      url: 'https://passport.baidu.com/v2/?login',
      accountKey: 'acc_echo_test',
      isLoginTab: true,
      activate: false,
    });
    h5.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: 'acc_echo_test',
      activate: true,
    });
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(h5.setCookiesCalls.length, 2);
    // No account-sync-error or account-synced triggered by echo during pre-injection.
    assert.equal(
      h5.emittedEvents.some((e) => e.type === 'account-synced' || e.type === 'account-sync-error'),
      false,
    );
  } finally {
    console.warn = origWarn;
    console.log = origLog;
  }
});

test('R4P-03: expired and evicted external URL tokens are rejected', async () => {
  const realNow = Date.now;
  let fakeNow = 1_700_000_000_000;
  Date.now = () => fakeNow;
  try {
    const harness = createFakeTabHarness();
    harness.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: 'acc_tok',
      activate: true,
    });
    const willNavigate = harness.getListeners().get('will-navigate')?.[0];
    assert.ok(willNavigate);

    // Emit 35 requests; max buffer is 32 so the first 3 must be evicted.
    for (let i = 0; i < 35; i += 1) {
      willNavigate({ preventDefault: () => {} }, `https://example.org/item/${i}`);
    }
    const events = harness.emittedEvents.filter(
      (e): e is Extract<DesktopEvent, { type: 'external-url-request' }> =>
        e.type === 'external-url-request',
    );
    assert.equal(events.length, 35);

    const evicted = await harness.manager.confirmExternalUrl(events[0]!.token);
    assert.equal(evicted.ok, false);

    // Advance clock past 60s TTL; latest token must expire.
    fakeNow += 61_000;
    const expired = await harness.manager.confirmExternalUrl(events[34]!.token);
    assert.equal(expired.ok, false);
    assert.deepEqual(harness.externalUrls, []);
  } finally {
    Date.now = realNow;
  }
});

test('R4P-04: clearAccountSession prunes knownAccounts and persisted accountSpaces aliases', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tp-acc-prune-'));
  try {
    const spacesFile = path.join(tmpDir, 'account-spaces.json');
    fs.writeFileSync(
      spacesFile,
      JSON.stringify({
        byAccountId: { acc_uuid_1: 'space_a', acc_uuid_2: 'space_b' },
        byUserId: { '1001': 'space_a', '1002': 'space_b' },
        byPortrait: { tb_p_1: 'space_a', tb_p_2: 'space_b' },
        labels: { space_a: '账号A', space_b: '账号B' },
      }),
      'utf8',
    );

    const harness = createFakeTabHarness({ userDataDir: tmpDir });
    harness.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: 'space_a',
      label: '账号A',
      activate: true,
    });
    harness.manager.openTab({
      url: TIEBA_PCMSG_URL,
      accountKey: 'space_b',
      label: '账号B',
      activate: false,
    });

    await harness.manager.clearAccountSession('acc_uuid_1');

    const persisted = JSON.parse(fs.readFileSync(spacesFile, 'utf8')) as {
      byAccountId: Record<string, string>;
      byUserId: Record<string, string>;
      byPortrait: Record<string, string>;
      labels: Record<string, string>;
    };
    assert.deepEqual(persisted.byAccountId, { acc_uuid_2: 'space_b' });
    assert.deepEqual(persisted.byUserId, { '1002': 'space_b' });
    assert.deepEqual(persisted.byPortrait, { tb_p_2: 'space_b' });
    assert.deepEqual(persisted.labels, { space_b: '账号B' });

    // Confirm context menu no longer lists cleared space_a.
    const onContextMenu = harness.getListeners().get('context-menu')?.[0];
    assert.ok(onContextMenu);
    onContextMenu({}, { linkURL: 'https://tieba.baidu.com/p/123', pageURL: TIEBA_PCMSG_URL });
    const switchItem = harness.getContextMenuTemplate().find((item) => item.label === '换账号打开');
    assert.ok(switchItem);
    const labels = (switchItem.submenu ?? []).map((item) => item.label ?? '');
    assert.equal(labels.some((l) => l.includes('账号A')), false);
    assert.equal(labels.some((l) => l.includes('账号B')), true);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('R6F-02: reopen_with_account opens once without duplicate context-action and ejects non-Baidu links', () => {
  const harness = createFakeTabHarness();
  harness.manager.openTab({
    url: TIEBA_PCMSG_URL,
    accountKey: 'acc_1',
    label: '一号',
    activate: true,
  });
  harness.manager.openTab({
    url: 'https://tieba.baidu.com/',
    accountKey: 'acc_2',
    label: '二号',
    activate: false,
  });

  const onContextMenu = harness.getListeners().get('context-menu')?.[0];
  assert.ok(onContextMenu);

  // 1. Valid Baidu link opens directly in target account with zero duplicate context-action event.
  onContextMenu({}, { linkURL: 'https://tieba.baidu.com/p/999', pageURL: 'https://tieba.baidu.com/' });
  let switchItem = harness.getContextMenuTemplate().find((item) => item.label === '换账号打开');
  assert.ok(switchItem);
  const firstAccountItem = switchItem.submenu?.find((item) => item.label?.includes('一号'));
  assert.ok(firstAccountItem?.click);
  firstAccountItem.click();
  assert.equal(
    harness.emittedEvents.some(
      (e) => e.type === 'context-action' && e.action === 'reopen_with_account',
    ),
    false,
  );
  assert.equal(harness.loadedUrls.includes('https://tieba.baidu.com/p/999'), true);

  // 2. Non-Baidu link must NOT open embedded tab; it routes to ejectExternalUrl instead.
  const loadedBefore = harness.loadedUrls.length;
  onContextMenu({}, { linkURL: 'https://evil.example/phish', pageURL: 'https://tieba.baidu.com/' });
  switchItem = harness.getContextMenuTemplate().find((item) => item.label === '换账号打开');
  assert.ok(switchItem);
  const targetAccountItem = switchItem.submenu?.find((item) => item.label?.includes('二号'));
  assert.ok(targetAccountItem?.click);
  targetAccountItem.click();
  assert.equal(harness.loadedUrls.length, loadedBefore);
  const extEvent = harness.emittedEvents.find(
    (e): e is Extract<DesktopEvent, { type: 'external-url-request' }> =>
      e.type === 'external-url-request' && e.url === 'https://evil.example/phish',
  );
  assert.ok(extEvent);
  assert.match(extEvent.token, /^[0-9a-f]{64}$/);
});

test('R5-P2-9: normalizeAccountKey prevents collisions for CJK, symbol, overlong, and mixed-case keys', () => {
  const cjkA = normalizeAccountKey('张三');
  const cjkB = normalizeAccountKey('李四');
  assert.notEqual(cjkA, cjkB);
  assert.match(cjkA, /_[0-9a-f]{12}$/);
  assert.match(cjkB, /_[0-9a-f]{12}$/);
  assert.equal(normalizeAccountKey(cjkA), cjkA);
  assert.equal(normalizeAccountKey(cjkB), cjkB);

  assert.notEqual(normalizeAccountKey('user/1'), normalizeAccountKey('user:1'));
  assert.notEqual(normalizeAccountKey('user/1'), normalizeAccountKey('user_1'));
  assert.notEqual(normalizeAccountKey('a'.repeat(80)), normalizeAccountKey('a'.repeat(81)));
  assert.notEqual(normalizeAccountKey('UserA'), normalizeAccountKey('usera'));
  assert.equal(normalizeAccountKey('default'), 'default');
  assert.equal(normalizeAccountKey(''), 'default');
});

test('R5-P1-6: openTab never reuses another account partition when tabId collides', async () => {
  const harness = createFakeTabHarness({
    fetchAccountCookies: async (accountId) => ({
      skipped: false,
      bduss: `BDUSS_FOR_${accountId}`,
      stoken: `STOKEN_FOR_${accountId}`,
    }),
  });

  const first = harness.manager.openTab({
    tabId: 'shared-dm-tab',
    url: 'https://tieba.baidu.com/',
    accountKey: 'acc_alpha',
  });
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(first.accountKey, 'acc_alpha');

  const second = harness.manager.openTab({
    tabId: 'shared-dm-tab',
    url: 'https://tieba.baidu.com/im/pcmsg',
    accountKey: 'acc_beta',
  });
  await new Promise((r) => setTimeout(r, 20));

  assert.equal(second.accountKey, 'acc_beta');
  assert.deepEqual(harness.createdPartitions, [
    'persist:tb-acc-acc_alpha',
    'persist:tb-acc-acc_beta',
  ]);
  for (const call of harness.setCookiesCalls) {
    const val = String((call.details as { value?: string } | null | undefined)?.value ?? '');
    if (call.partition === 'persist:tb-acc-acc_alpha') {
      assert.equal(
        val.includes('acc_beta'),
        false,
        'acc_beta cookie must never be injected into acc_alpha partition',
      );
    }
    if (call.partition === 'persist:tb-acc-acc_beta') {
      assert.equal(
        val.includes('acc_alpha'),
        false,
        'acc_alpha cookie must never be injected into acc_beta partition',
      );
    }
  }
  assert.ok(
    harness.emittedEvents.some((e) => e.type === 'tab-closed' && e.tabId === 'shared-dm-tab'),
    'must close old partition tab before recreating for new account',
  );
});

test('enforces MAX_CONCURRENT_TABS by evicting oldest non-active tab and tracks isLoginTab', () => {
  const harness = createFakeTabHarness({ maxTabs: 3 });
  assert.equal(harness.MAX_CONCURRENT_TABS, 12);

  const tab1 = harness.manager.openTab({
    tabId: 'tab-1',
    url: 'https://tieba.baidu.com/f?kw=one',
    accountKey: 'acc_a',
    activate: true,
  });
  const tab2 = harness.manager.openTab({
    tabId: 'tab-2',
    url: 'https://tieba.baidu.com/f?kw=two',
    accountKey: 'acc_a',
    activate: false,
  });
  const loginTab = harness.manager.openLoginTab('moderator', 'Login Test');
  assert.equal(harness.manager.isLoginTab(tab1.id), false);
  assert.equal(harness.manager.isLoginTab(loginTab.id), true);

  // Opening a 4th tab should evict the oldest non-active non-login tab (tab-2, since tab-1 was active? Wait: loginTab is now active).
  harness.manager.switchTab(tab1.id);
  harness.manager.openTab({
    tabId: 'tab-4',
    url: 'https://tieba.baidu.com/f?kw=four',
    accountKey: 'acc_a',
    activate: false,
  });

  const ids = harness.manager.listTabs().map((t) => t.id);
  assert.equal(ids.length, 3);
  assert.equal(ids.includes(tab1.id), true);
  assert.equal(ids.includes(tab2.id), false);
  assert.equal(ids.includes(loginTab.id), true);
  assert.equal(ids.includes('tab-4'), true);
});

test('rejects opening a new tab when cap is 1 and only active tab exists', () => {
  const harness = createFakeTabHarness({ maxTabs: 1 });
  harness.manager.openTab({
    tabId: 'solo-active',
    url: 'https://tieba.baidu.com/',
    accountKey: 'acc_a',
    activate: true,
  });
  assert.throws(
    () =>
      harness.manager.openTab({
        tabId: 'second-tab',
        url: 'https://tieba.baidu.com/f?kw=test',
        accountKey: 'acc_a',
        activate: false,
      }),
    /已达上限/,
  );
});

test('appendLoginTrace is suppressed when packaged and writes when unpackaged', () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tp-trace-gate-'));
  const tracePath = path.join(tmpDir, 'login-trace.jsonl');
  const prevEnv = process.env.TIEBA_PRIME_TRACE_LOGIN_PATH;
  process.env.TIEBA_PRIME_TRACE_LOGIN_PATH = tracePath;
  try {
    const harness = createFakeTabHarness();
    // Default (when app is undefined) and explicit isPackaged=true must not write.
    harness.appendLoginTrace({
      step: 'cookie_check',
      host: 'passport.baidu.com',
      path: '/',
      status: 'waiting_bduss',
      hasBduss: false,
      hasStoken: false,
    });
    harness.appendLoginTrace(
      {
        step: 'cookie_check',
        host: 'passport.baidu.com',
        path: '/',
        status: 'waiting_bduss',
        hasBduss: false,
        hasStoken: false,
      },
      true,
    );
    assert.equal(fs.existsSync(tracePath), false);

    // Explicit unpackaged (isPackaged=false) writes sanitized trace line.
    harness.appendLoginTrace(
      {
        step: 'cookie_check',
        host: 'passport.baidu.com',
        path: '/',
        status: 'waiting_bduss',
        hasBduss: false,
        hasStoken: false,
      },
      false,
    );
    assert.equal(fs.existsSync(tracePath), true);
    const lines = fs.readFileSync(tracePath, 'utf8').trim().split('\n');
    assert.equal(lines.length, 1);
    assert.equal(JSON.parse(lines[0]!).step, 'cookie_check');
  } finally {
    if (prevEnv === undefined) {
      delete process.env.TIEBA_PRIME_TRACE_LOGIN_PATH;
    } else {
      process.env.TIEBA_PRIME_TRACE_LOGIN_PATH = prevEnv;
    }
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
