import assert from 'node:assert/strict';
import fs from 'node:fs';
import Module from 'node:module';
import path from 'node:path';
import { describe, it } from 'node:test';
import type * as BrowserTabsModule from '../src/main/browser-tabs';
import {
  hardenTabSession,
  isSafeCookieValue,
  partitionForAccount,
  queueExternalUrlConfirmation,
} from '../src/main/browser-tabs/session-utils';
import { attachTabEventListeners } from '../src/main/browser-tabs/tab-layout';
import {
  CoreProcessManager,
  validateDevServerUrl,
} from '../src/main/core-process';
import type * as IpcModule from '../src/main/ipc';
import type * as WindowWiringModule from '../src/main/app/window-wiring';
import { DEFAULT_DESKTOP_PREFS, type DesktopPrefsStore } from '../src/main/prefs';
import {
  buildStartupSplashHtml,
  isExactSplashUrl,
} from '../src/main/startup-splash';
import {
  buildMainWindowOptions,
  hardenDefaultSession,
} from '../src/main/window-config';
import {
  isAllowedEmbeddedBaiduHost,
  isBaiduDomain,
  isSafeHttpUrl,
  unwrapExternalUrl,
} from '../src/shared/tieba-url';
import { IPC_CHANNELS, type DesktopEvent, type DesktopPreferences } from '../src/shared/types';
import type { CdpService } from '../src/main/cdp-service';
import type { TrayNotificationManager } from '../src/main/tray-notify';
import type { ViewportCoordinator } from '../src/main/viewport-coordinator';

type AnyFn = (...args: unknown[]) => unknown;

function createMockSession() {
  let permissionRequestHandler: AnyFn | null = null;
  let permissionCheckHandler: AnyFn | null = null;
  let devicePermissionHandler: AnyFn | null = null;
  let displayMediaHandler: AnyFn | null = null;
  let bluetoothPairingHandler: AnyFn | null = null;
  const listeners = new Map<string, AnyFn[]>();
  const cleared: string[] = [];

  const sessionObj = {
    setPermissionRequestHandler: (fn: AnyFn) => {
      permissionRequestHandler = fn;
    },
    setPermissionCheckHandler: (fn: AnyFn) => {
      permissionCheckHandler = fn;
    },
    setDevicePermissionHandler: (fn: AnyFn) => {
      devicePermissionHandler = fn;
    },
    setDisplayMediaRequestHandler: (fn: AnyFn) => {
      displayMediaHandler = fn;
    },
    setBluetoothPairingHandler: (fn: AnyFn) => {
      bluetoothPairingHandler = fn;
    },
    on: (event: string, fn: AnyFn) => {
      const list = listeners.get(event) ?? [];
      list.push(fn);
      listeners.set(event, list);
    },
    clearStorageData: async () => {
      cleared.push('storage');
    },
    clearCache: async () => {
      cleared.push('cache');
    },
    clearAuthCache: async () => {
      cleared.push('auth');
    },
    setUserAgent: () => {},
    getUserAgent: () => 'Mozilla/5.0 Electron/35.0.0 Chrome/134.0.0.0',
  };

  return {
    sessionObj: sessionObj as unknown as Electron.Session,
    getPermissionRequestHandler: () => permissionRequestHandler,
    getPermissionCheckHandler: () => permissionCheckHandler,
    getDevicePermissionHandler: () => devicePermissionHandler,
    getDisplayMediaHandler: () => displayMediaHandler,
    getBluetoothPairingHandler: () => bluetoothPairingHandler,
    getListeners: (event: string) => listeners.get(event) ?? [],
    cleared,
  };
}

function createMockWebContents() {
  const listeners = new Map<string, AnyFn[]>();
  const wc = {
    isDestroyed: () => false,
    getURL: () => 'http://127.0.0.1:4000/',
    on: (event: string, fn: AnyFn) => {
      const list = listeners.get(event) ?? [];
      list.push(fn);
      listeners.set(event, list);
    },
    removeListener: (event: string, fn: AnyFn) => {
      const list = listeners.get(event);
      if (!list) return;
      listeners.set(
        event,
        list.filter((item) => item !== fn),
      );
    },
    setWindowOpenHandler: () => {},
  };
  return {
    wc,
    getListeners: (event: string) => listeners.get(event) ?? [],
  };
}

function loadIpcTestHarness() {
  const handlers = new Map<string, (event: unknown, ...args: unknown[]) => unknown>();
  const notifications: Array<Record<string, unknown>> = [];
  const traySummaries: Array<Record<string, unknown>> = [];
  const confirmedTokens: string[] = [];
  const clearedAccounts: string[] = [];

  const internalModule = Module as unknown as {
    _load: (request: string, parent: NodeModule | null, isMain: boolean) => unknown;
  };
  const originalLoad = internalModule._load;
  internalModule._load = function patchedLoad(request, parent, isMain) {
    if (request === 'electron') {
      return {
        ipcMain: {
          handle: (channel: string, handler: (event: unknown, ...args: unknown[]) => unknown) => {
            handlers.set(channel, handler);
          },
          removeHandler: (channel: string) => {
            handlers.delete(channel);
          },
        },
      };
    }
    return originalLoad.call(this, request, parent, isMain);
  };

  let registerDesktopIpcHandlers: typeof IpcModule.registerDesktopIpcHandlers;
  try {
    const resolved = require.resolve('../src/main/ipc');
    delete require.cache[resolved];
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    const mod = require(resolved) as typeof IpcModule;
    registerDesktopIpcHandlers = mod.registerDesktopIpcHandlers;
  } finally {
    internalModule._load = originalLoad;
  }

  const mainFrame = { url: 'http://127.0.0.1:4000/' };
  const win = {
    isDestroyed: () => false,
    webContents: { mainFrame },
  } as unknown as Electron.BrowserWindow;
  const trustedEvent = { sender: win.webContents, senderFrame: mainFrame };

  let prefs: DesktopPreferences = { ...DEFAULT_DESKTOP_PREFS };
  const prefsStore = {
    get: () => prefs,
    update: (patch: Partial<DesktopPreferences>) => {
      prefs = { ...prefs, ...patch };
      return prefs;
    },
  } as unknown as DesktopPrefsStore;

  const dispose = registerDesktopIpcHandlers({
    getMainWindow: () => win,
    isTrustedSenderUrl: (url) => url.startsWith('http://127.0.0.1:4000/'),
    coreProcess: {
      getConnectionInfo: () => ({
        baseUrl: 'http://127.0.0.1:4000',
        wsUrl: 'ws://127.0.0.1:4000/ws',
        token: null,
        managed: true,
      }),
      getStatusSnapshot: () => ({ status: 'ready', message: 'ok' }),
      fetchCoreApi: async () => ({ ok: true, status: 200, data: {} }),
    } as unknown as CoreProcessManager,
    coordinator: {
      updateLayout: () => ({}),
      setModalOverlayActive: () => {},
      clearLayout: () => {},
    } as unknown as ViewportCoordinator,
    tabManager: {
      listTabs: () => [],
      openTab: () => ({}),
      openLoginTab: () => ({}),
      closeTab: () => ({ ok: true }),
      switchTab: () => ({ ok: true }),
      navigateTab: () => ({ ok: true }),
      confirmExternalUrl: async (token: string) => {
        confirmedTokens.push(token);
        return { ok: true };
      },
      clearAccountSession: async (accountKey: string) => {
        clearedAccounts.push(accountKey);
        return { ok: true };
      },
    } as unknown as BrowserTabsModule.BrowserTabManager,
    cdpService: {
      captureTabScreenshot: async () => ({ ok: false, error: 'none' }),
      getTabReadOnlySummary: async () => ({ ok: false, error: 'none' }),
    } as unknown as CdpService,
    trayManager: {
      showNotification: (req: Record<string, unknown>) => {
        notifications.push(req);
        return { shown: true };
      },
      setPatrolPaused: (paused: boolean) => paused,
      setSignSummary: (summary: Record<string, unknown>) => {
        traySummaries.push(summary);
      },
    } as unknown as TrayNotificationManager,
    prefsStore,
    emitEvent: () => {},
  });

  return {
    invoke: (channel: string, ...args: unknown[]) => {
      const fn = handlers.get(channel);
      assert.ok(fn, `expected IPC handler for ${channel}`);
      return fn(trustedEvent, ...args);
    },
    notifications,
    traySummaries,
    confirmedTokens,
    clearedAccounts,
    dispose,
  };
}

describe('Electron sandbox & session permission boundaries', () => {
  it('enforces explicit sandbox, webSecurity, and anti-webview flags on main window', () => {
    const opts = buildMainWindowOptions({
      preloadPath: '/tmp/preload.js',
      platform: 'linux',
    });
    assert.deepEqual(opts.webPreferences, {
      preload: '/tmp/preload.js',
      contextIsolation: true,
      nodeIntegration: false,
      nodeIntegrationInSubFrames: false,
      nodeIntegrationInWorker: false,
      sandbox: true,
      webSecurity: true,
      allowRunningInsecureContent: false,
      webviewTag: false,
      navigateOnDragDrop: false,
      safeDialogs: true,
    });
  });

  it('denies all permissions, device access, display media, bluetooth pairing, and downloads on defaultSession', () => {
    const mock = createMockSession();
    hardenDefaultSession(mock.sessionObj);
    // Calling twice must not double-register will-download.
    hardenDefaultSession(mock.sessionObj);

    let reqAllowed: boolean | null = null;
    mock.getPermissionRequestHandler()?.(null, 'media', (allowed: boolean) => {
      reqAllowed = allowed;
    });
    assert.equal(reqAllowed, false);
    assert.equal(mock.getPermissionCheckHandler()?.(null, 'geolocation'), false);
    assert.equal(mock.getDevicePermissionHandler()?.({ deviceType: 'usb' }), false);

    let displayStreams: unknown = null;
    mock.getDisplayMediaHandler()?.({}, (streams: unknown) => {
      displayStreams = streams;
    });
    assert.deepEqual(displayStreams, {});

    let btResult: unknown = null;
    mock.getBluetoothPairingHandler()?.({}, (result: unknown) => {
      btResult = result;
    });
    assert.deepEqual(btResult, { confirmed: false });

    const downloadListeners = mock.getListeners('will-download');
    assert.equal(downloadListeners.length, 1);
    let prevented = false;
    let canceled = false;
    downloadListeners[0](
      { preventDefault: () => { prevented = true; } },
      { cancel: () => { canceled = true; } },
    );
    assert.equal(prevented, true);
    assert.equal(canceled, true);
  });

  it('denies all permissions, device access, display media, bluetooth pairing, and downloads on tab partitions', () => {
    const mock = createMockSession();
    const hardened = new Set<string>();
    hardenTabSession('persist:tieba_acct_1', mock.sessionObj, hardened);
    hardenTabSession('persist:tieba_acct_1', mock.sessionObj, hardened);

    let reqAllowed: boolean | null = null;
    mock.getPermissionRequestHandler()?.(null, 'clipboard-read', (allowed: boolean) => {
      reqAllowed = allowed;
    });
    assert.equal(reqAllowed, false);
    assert.equal(mock.getPermissionCheckHandler()?.(null, 'midi'), false);
    assert.equal(mock.getDevicePermissionHandler()?.({ deviceType: 'hid' }), false);

    let displayStreams: unknown = null;
    mock.getDisplayMediaHandler()?.({}, (streams: unknown) => {
      displayStreams = streams;
    });
    assert.deepEqual(displayStreams, {});

    let btResult: unknown = null;
    mock.getBluetoothPairingHandler()?.({}, (result: unknown) => {
      btResult = result;
    });
    assert.deepEqual(btResult, { confirmed: false });

    assert.equal(mock.getListeners('will-download').length, 1);
  });

  it('blocks will-attach-webview on main window and embedded tabs (and removes listener on cleanup)', () => {
    const internalModule = Module as unknown as {
      _load: (request: string, parent: NodeModule | null, isMain: boolean) => unknown;
    };
    const originalLoad = internalModule._load;
    internalModule._load = function patchedLoad(request, parent, isMain) {
      if (request === 'electron') {
        return { Menu: { buildFromTemplate: () => ({ popup: () => {} }) } };
      }
      return originalLoad.call(this, request, parent, isMain);
    };
    let wireMainWindowSecurityGuards: typeof WindowWiringModule.wireMainWindowSecurityGuards;
    try {
      const resolved = require.resolve('../src/main/app/window-wiring');
      delete require.cache[resolved];
      // eslint-disable-next-line @typescript-eslint/no-require-imports
      const mod = require(resolved) as typeof WindowWiringModule;
      wireMainWindowSecurityGuards = mod.wireMainWindowSecurityGuards;
    } finally {
      internalModule._load = originalLoad;
    }

    const mainWc = createMockWebContents();
    const mainWin = {
      isDestroyed: () => false,
      webContents: mainWc.wc,
      on: () => {},
    } as unknown as Electron.BrowserWindow;
    wireMainWindowSecurityGuards({
      win: mainWin,
      devMode: false,
      isNavigationAllowed: () => false,
      onExternalUrl: () => {},
    });
    const mainWebviewListeners = mainWc.getListeners('will-attach-webview');
    assert.equal(mainWebviewListeners.length, 1);
    let mainPrevented = false;
    mainWebviewListeners[0]({ preventDefault: () => { mainPrevented = true; } });
    assert.equal(mainPrevented, true);

    const tabWc = createMockWebContents();
    const record = {
      info: {
        id: 'tab_1',
        accountKey: 'acct_1',
        role: 'reader' as const,
        label: 'Test',
        url: 'https://tieba.baidu.com/',
        title: 'Test',
        isLoginTab: false,
        isLoading: false,
        canGoBack: false,
        canGoForward: false,
      },
      view: { webContents: tabWc.wc },
      partitionName: 'persist:tieba_acct_1',
      cleanupFns: [] as Array<() => void>,
    } as unknown as Parameters<typeof attachTabEventListeners>[0]['record'];
    attachTabEventListeners({
      id: 'tab_1',
      record,
      tabSession: createMockSession().sessionObj,
      emitEvent: () => {},
      onEjectExternalUrl: () => {},
      onScheduleLoginCheck: () => {},
      onShowContextMenu: () => {},
      onOpenTab: () => record.info,
    });
    const tabWebviewListeners = tabWc.getListeners('will-attach-webview');
    assert.equal(tabWebviewListeners.length, 1);
    let tabPrevented = false;
    tabWebviewListeners[0]({ preventDefault: () => { tabPrevented = true; } });
    assert.equal(tabPrevented, true);
    for (const fn of record.cleanupFns) fn();
    assert.equal(tabWc.getListeners('will-attach-webview').length, 0);
  });

  it('hardens BrowserTabManager WebContentsView flags and purges only cleared account pending tokens', async () => {
    const capturedWebPrefs: Array<Record<string, unknown>> = [];
    const sessionsByPartition = new Map<string, ReturnType<typeof createMockSession>>();
    const internalModule = Module as unknown as {
      _load: (request: string, parent: NodeModule | null, isMain: boolean) => unknown;
    };
    const originalLoad = internalModule._load;
    internalModule._load = function patchedLoad(request, parent, isMain) {
      if (request === 'electron') {
        return {
          session: {
            fromPartition: (name: string) => {
              let entry = sessionsByPartition.get(name);
              if (!entry) {
                entry = createMockSession();
                sessionsByPartition.set(name, entry);
              }
              return entry.sessionObj;
            },
          },
          WebContentsView: class {
            webContents: Record<string, unknown>;
            constructor(opts: { webPreferences: Record<string, unknown> }) {
              capturedWebPrefs.push(opts.webPreferences);
              const mockWc = createMockWebContents();
              this.webContents = {
                ...mockWc.wc,
                loadURL: async () => {},
                setUserAgent: () => {},
                getUserAgent: () => 'Mozilla/5.0 Electron/35.0.0 Chrome/134.0.0.0',
                close: () => {},
              };
            }
            setBounds() {}
            setVisible() {}
          },
        };
      }
      return originalLoad.call(this, request, parent, isMain);
    };

    try {
      const resolved = require.resolve('../src/main/browser-tabs');
      delete require.cache[resolved];
      // eslint-disable-next-line @typescript-eslint/no-require-imports
      const { BrowserTabManager } = require(resolved) as typeof BrowserTabsModule;
      const events: DesktopEvent[] = [];
      const coordinator = {
        registerView: () => {},
        unregisterView: () => {},
        setActiveTab: () => ({ activeWebTabId: null }),
        getState: () => ({ activeWebTabId: null }),
      } as unknown as ViewportCoordinator;
      const mgr = new BrowserTabManager({
        mainWindow: {
          isDestroyed: () => false,
        } as unknown as Electron.BrowserWindow,
        coordinator,
        viewBinder: {
          bind: () => {},
          unbind: () => {},
        },
        coreProcess: {
          getConnectionInfo: () => ({
            baseUrl: 'http://127.0.0.1:4000',
            wsUrl: 'ws://127.0.0.1:4000/ws',
            token: null,
            managed: true,
          }),
          fetchCoreApi: async () => ({ ok: true, status: 200, data: {} }),
          fetchDesktopAccountCookies: async () => null,
        } as unknown as CoreProcessManager,
        emitEvent: (ev: DesktopEvent) => events.push(ev),
        isPackaged: false,
      });

      mgr.openTab({ url: 'https://tieba.baidu.com/', accountKey: 'acct_a' });
      assert.equal(capturedWebPrefs.length, 1);
      assert.equal(capturedWebPrefs[0].contextIsolation, true);
      assert.equal(capturedWebPrefs[0].nodeIntegration, false);
      assert.equal(capturedWebPrefs[0].nodeIntegrationInSubFrames, false);
      assert.equal(capturedWebPrefs[0].nodeIntegrationInWorker, false);
      assert.equal(capturedWebPrefs[0].sandbox, true);
      assert.equal(capturedWebPrefs[0].webSecurity, true);
      assert.equal(capturedWebPrefs[0].allowRunningInsecureContent, false);
      assert.equal(capturedWebPrefs[0].webviewTag, false);
      assert.equal(capturedWebPrefs[0].navigateOnDragDrop, false);
      assert.equal(capturedWebPrefs[0].safeDialogs, true);

      const pending = (mgr as unknown as {
        pendingExternalUrls: Map<string, { url: string; host: string; expiresAt: number; accountKey: string }>;
      }).pendingExternalUrls;
      queueExternalUrlConfirmation({
        pendingExternalUrls: pending,
        emitEvent: () => {},
        url: 'https://example.org/a',
        accountKey: 'acct_a',
      });
      queueExternalUrlConfirmation({
        pendingExternalUrls: pending,
        emitEvent: () => {},
        url: 'https://example.org/b',
        accountKey: 'acct_b',
      });
      assert.equal(pending.size, 2);

      await mgr.clearAccountSession('acct_a');
      assert.equal(pending.size, 1);
      const remaining = Array.from(pending.values());
      assert.equal(remaining[0].accountKey, 'acct_b');
      const sesA = sessionsByPartition.get(partitionForAccount('acct_a'));
      assert.ok(sesA);
      assert.deepEqual(sesA.cleared, ['storage', 'cache', 'auth']);
      mgr.disposeAll();
    } finally {
      internalModule._load = originalLoad;
    }
  });
});

describe('URL, cookie, splash CSP, and dev-server validation boundaries', () => {
  it('rejects credentials, control characters, UNC paths, and dangerous schemes in URL helpers', () => {
    const blocked = [
      'file:///etc/passwd',
      'javascript:alert(1)',
      'data:text/html,<script>alert(1)</script>',
      'vbscript:msgbox(1)',
      '\\\\server\\share\\file.exe',
      '\\relative\\path',
      'https://user:pass@example.com/',
      'https://user@example.com/',
      'https://example.com/\r\nX-Injected: 1',
      'https://example.com/\0',
      'https://example.com/\tfoo',
    ];
    for (const url of blocked) {
      assert.equal(isSafeHttpUrl(url), false, `expected blocked: ${url}`);
    }
    assert.equal(isSafeHttpUrl('https://tieba.baidu.com/f?kw=test'), true);
    assert.equal(isSafeHttpUrl('http://example.com/path'), true);

    assert.equal(isBaiduDomain('ftp://tieba.baidu.com/'), false);
    assert.equal(isBaiduDomain('https://user:pass@tieba.baidu.com/'), false);
    assert.equal(isBaiduDomain('https://evil-baidu.com/'), false);
    assert.equal(isBaiduDomain('https://tieba.baidu.com/'), true);

    assert.equal(isAllowedEmbeddedBaiduHost('https://user:pass@tieba.baidu.com/'), false);
    assert.equal(isAllowedEmbeddedBaiduHost('https://tieba.baidu.com/\n'), false);
    assert.equal(isAllowedEmbeddedBaiduHost('https://tieba.baidu.com/'), true);
  });

  it('rejects deep redirect chains and credential-bearing hops in unwrapExternalUrl', () => {
    assert.equal(
      unwrapExternalUrl('https://tieba.baidu.com/mo/q/checkurl?url=https://user:pass@evil.example/'),
      null,
    );
    assert.equal(
      unwrapExternalUrl('https://tieba.baidu.com/mo/q/checkurl?url=https://evil.example/%0a'),
      null,
    );
    const hop3 = 'https://evil.example/landing';
    const hop2 = `https://jump2.bdimg.com/safecheck/index?url=${encodeURIComponent(hop3)}`;
    const hop1 = `https://tieba.baidu.com/mo/q/checkurl?url=${encodeURIComponent(hop2)}`;
    const hop0 = `https://tieba.baidu.com/mo/q/checkurl?url=${encodeURIComponent(hop1)}`;
    assert.equal(unwrapExternalUrl(hop0), null);
    assert.deepEqual(unwrapExternalUrl(hop1), {
      targetUrl: hop3,
      host: 'evil.example',
      unwrapped: true,
    });
  });

  it('rejects NUL and ASCII control chars in cookie values', () => {
    assert.equal(isSafeCookieValue('abc123_XYZ'), true);
    assert.equal(isSafeCookieValue(''), false);
    assert.equal(isSafeCookieValue('abc;Path=/'), false);
    assert.equal(isSafeCookieValue('abc\r\nX: 1'), false);
    assert.equal(isSafeCookieValue('abc\0def'), false);
    assert.equal(isSafeCookieValue('abc\x1fdef'), false);
    assert.equal(isSafeCookieValue('abc\x7fdef'), false);
  });

  it('adds per-render nonce CSP to splash HTML and enforces exact splash URL matching', () => {
    const loading1 = buildStartupSplashHtml({ message: '启动中' });
    const loading2 = buildStartupSplashHtml({ message: '启动中' });
    const decoded1 = decodeURIComponent(loading1.slice('data:text/html;charset=utf-8,'.length));
    const decoded2 = decodeURIComponent(loading2.slice('data:text/html;charset=utf-8,'.length));

    const nonceMatch1 = decoded1.match(/script-src 'nonce-([^']+)'/);
    const nonceMatch2 = decoded2.match(/script-src 'nonce-([^']+)'/);
    assert.ok(nonceMatch1);
    assert.ok(nonceMatch2);
    assert.notEqual(nonceMatch1[1], nonceMatch2[1]);
    assert.match(decoded1, /default-src 'none'/);
    assert.match(decoded1, /connect-src 'none'/);
    assert.match(decoded1, /frame-src 'none'/);
    assert.match(decoded1, /object-src 'none'/);
    assert.match(decoded1, /base-uri 'none'/);
    assert.match(decoded1, /form-action 'none'/);
    assert.ok(decoded1.includes(`<style nonce="${nonceMatch1[1]}">`));

    const failureSplash = buildStartupSplashHtml({
      failure: {
        category: 'unexpected_exit',
        title: '启动失败',
        description: '测试描述',
      },
    });
    const decodedFail = decodeURIComponent(
      failureSplash.slice('data:text/html;charset=utf-8,'.length),
    );
    const failNonce = decodedFail.match(/script-src 'nonce-([^']+)'/)?.[1];
    assert.ok(failNonce);
    assert.ok(decodedFail.includes(`<script nonce="${failNonce}">`));

    assert.equal(isExactSplashUrl(loading1, loading1), true);
    assert.equal(isExactSplashUrl(loading2, loading1), false);
    assert.equal(isExactSplashUrl('data:text/html;charset=utf-8,%3Cscript%3E%3C%2Fscript%3E', loading1), false);
    assert.equal(isExactSplashUrl(loading1, null), false);
  });

  it('locks TIEBA_PRIME_DEV_SERVER_URL to unpackaged loopback HTTP(S) and sets redirect: error', async () => {
    assert.throws(() => validateDevServerUrl('http://127.0.0.1:8080', true));
    assert.throws(() => validateDevServerUrl('https://evil.example', false));
    assert.throws(() => validateDevServerUrl('http://192.168.1.5:8080', false));
    assert.throws(() => validateDevServerUrl('http://localhost.evil.example', false));
    assert.throws(() => validateDevServerUrl('file:///etc/passwd', false));
    assert.throws(() => validateDevServerUrl('http://user:pass@127.0.0.1:8080', false));
    assert.throws(() => validateDevServerUrl('http://127.0.0.1:8080/?x=1', false));
    assert.throws(() => validateDevServerUrl('http://127.0.0.1:8080/#frag', false));
    assert.throws(() => validateDevServerUrl('http://localhost:3000', false));
    assert.equal(validateDevServerUrl('http://127.0.0.1:8080/', false), 'http://127.0.0.1:8080');
    assert.equal(validateDevServerUrl('http://[::1]:8080', false), 'http://[::1]:8080');

    const prevDevUrl = process.env.TIEBA_PRIME_DEV_SERVER_URL;
    const prevFetch = globalThis.fetch;
    try {
      process.env.TIEBA_PRIME_DEV_SERVER_URL = 'https://evil.example';
      const packagedMgr = new CoreProcessManager({ userDataDir: '/tmp/tp-sec-test', isPackaged: false });
      await assert.rejects(() => packagedMgr.start());

      process.env.TIEBA_PRIME_DEV_SERVER_URL = 'http://127.0.0.1:8080';
      const prodMgr = new CoreProcessManager({ userDataDir: '/tmp/tp-sec-test', isPackaged: true });
      await assert.rejects(() => prodMgr.start());

      let capturedRedirect: RequestInit['redirect'] | undefined;
      globalThis.fetch = (async (_url: unknown, init?: RequestInit) => {
        capturedRedirect = init?.redirect;
        return new Response(JSON.stringify({ ok: true, data: {} }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }) as typeof fetch;

      const devMgr = new CoreProcessManager({ userDataDir: '/tmp/tp-sec-test', isPackaged: false });
      await devMgr.start();
      const badPath = await devMgr.fetchCoreApi('//evil.example/steal');
      assert.equal(badPath.ok, false);
      const backslashPath = await devMgr.fetchCoreApi('/api\\..\\secret');
      assert.equal(backslashPath.ok, false);
      const okRes = await devMgr.fetchCoreApi('/api/health');
      assert.equal(okRes.ok, true);
      assert.equal(capturedRedirect, 'error');
    } finally {
      globalThis.fetch = prevFetch;
      if (prevDevUrl === undefined) {
        delete process.env.TIEBA_PRIME_DEV_SERVER_URL;
      } else {
        process.env.TIEBA_PRIME_DEV_SERVER_URL = prevDevUrl;
      }
    }
  });
});

describe('IPC input validation hardening', () => {
  it('validates external URL token format, tray summary bounds, accountKey bounds, and deepLink sanitization', async () => {
    const h = loadIpcTestHarness();
    try {
      await assert.rejects(() => Promise.resolve().then(() => h.invoke(IPC_CHANNELS.confirmExternalUrl, 'not-hex-token!')));
      await assert.rejects(() => Promise.resolve().then(() => h.invoke(IPC_CHANNELS.confirmExternalUrl, 'abcd1234')));
      const validToken = 'a'.repeat(64);
      await h.invoke(IPC_CHANNELS.confirmExternalUrl, validToken);
      assert.deepEqual(h.confirmedTokens, [validToken]);

      await assert.rejects(() =>
        Promise.resolve().then(() =>
          h.invoke(IPC_CHANNELS.updateTraySignSummary, { loggedIn: true, signed: Number.NaN, total: 1 }),
        ),
      );
      await assert.rejects(() =>
        Promise.resolve().then(() =>
          h.invoke(IPC_CHANNELS.updateTraySignSummary, { loggedIn: true, signed: -1, total: 1 }),
        ),
      );
      await assert.rejects(() =>
        Promise.resolve().then(() =>
          h.invoke(IPC_CHANNELS.updateTraySignSummary, {
            loggedIn: true,
            signed: 1,
            total: Number.POSITIVE_INFINITY,
          }),
        ),
      );
      await h.invoke(IPC_CHANNELS.updateTraySignSummary, { loggedIn: true, signed: 2.9, total: 5.1 });
      assert.equal(h.traySummaries[0].signed, 2);
      assert.equal(h.traySummaries[0].total, 5);

      await assert.rejects(() =>
        Promise.resolve().then(() =>
          h.invoke(IPC_CHANNELS.clearAccountSession, 'x'.repeat(129)),
        ),
      );
      await h.invoke(IPC_CHANNELS.clearAccountSession, 'acct_valid');
      assert.deepEqual(h.clearedAccounts, ['acct_valid']);

      await h.invoke(IPC_CHANNELS.showNativeNotification, {
        title: '测试',
        body: '内容',
        deepLink: {
          route: '/tasks',
          tab: 'ok',
          nested: { evil: true },
          'bad key!': 'drop',
          ctrl: 'bad\nvalue',
          long: 'z'.repeat(400),
          num: 42,
          badNum: Number.NaN,
          ['constructor']: 'pollute',
        },
      });
      const deepLink = h.notifications[0].deepLink as Record<string, unknown>;
      assert.deepEqual(Object.keys(deepLink).sort(), ['long', 'num', 'route', 'tab']);
      assert.equal((deepLink.long as string).length, 256);
      assert.equal(deepLink.num, 42);
    } finally {
      h.dispose();
    }
  });

  it('keeps main index.ts wired with global client-cert, webview, exact splash, and packaged flags', () => {
    const indexSrc = fs.readFileSync(
      path.join(__dirname, '../../src/main/index.ts'),
      'utf8',
    );
    assert.match(indexSrc, /select-client-certificate/);
    assert.match(indexSrc, /web-contents-created/);
    assert.match(indexSrc, /will-attach-webview/);
    assert.match(indexSrc, /isExactSplashUrl/);
    assert.doesNotMatch(indexSrc, /startsWith\('data:text\/html/);
    assert.match(indexSrc, /isPackaged:\s*app\.isPackaged/);

    const cookieSyncSrc = fs.readFileSync(
      path.join(__dirname, '../../src/main/browser-tabs/cookie-sync.ts'),
      'utf8',
    );
    assert.match(cookieSyncSrc, /redactDiagnosticText/);
  });
});
