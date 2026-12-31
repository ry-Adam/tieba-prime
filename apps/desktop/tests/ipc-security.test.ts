import assert from 'node:assert/strict';
import Module from 'node:module';
import { describe, it } from 'node:test';
import type * as IpcModule from '../src/main/ipc';
import type { BrowserTabManager } from '../src/main/browser-tabs';
import type { CdpService } from '../src/main/cdp-service';
import type { CoreProcessManager } from '../src/main/core-process';
import { DEFAULT_DESKTOP_PREFS, type DesktopPrefsStore } from '../src/main/prefs';
import type { TrayNotificationManager } from '../src/main/tray-notify';
import type { ViewportCoordinator } from '../src/main/viewport-coordinator';
import { IPC_CHANNELS, type DesktopPreferences } from '../src/shared/types';

type IpcHandler = (event: unknown, ...args: unknown[]) => unknown;

function loadIpcHarness() {
  const handlers = new Map<string, IpcHandler>();
  const internalModule = Module as unknown as {
    _load: (request: string, parent: NodeModule | null, isMain: boolean) => unknown;
  };
  const originalLoad = internalModule._load;
  internalModule._load = function patchedLoad(request, parent, isMain) {
    if (request === 'electron') {
      return {
        ipcMain: {
          handle: (channel: string, handler: IpcHandler) => {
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

  let prefs: DesktopPreferences = { ...DEFAULT_DESKTOP_PREFS };
  const confirmedUrls: string[] = [];
  const clearedAccounts: string[] = [];
  const openedTabArgs: unknown[] = [];

  const mainFrame = { url: 'http://127.0.0.1:4173/' };
  const webContents = { mainFrame };
  const fakeWindow = {
    isDestroyed: () => false,
    webContents,
  } as unknown as Electron.BrowserWindow;
  const fakeEvent = { sender: webContents, senderFrame: mainFrame };

  const prefsStore = {
    get: () => ({ ...prefs }),
    update: (patch: Partial<DesktopPreferences>) => {
      prefs = { ...prefs, ...patch };
      return { ...prefs };
    },
  } as unknown as DesktopPrefsStore;

  const dispose = registerDesktopIpcHandlers({
    getMainWindow: () => fakeWindow,
    isTrustedSenderUrl: (url) => url.startsWith('http://127.0.0.1:4173/'),
    coreProcess: {} as unknown as CoreProcessManager,
    coordinator: {} as unknown as ViewportCoordinator,
    tabManager: {
      openTab: (req: unknown) => {
        openedTabArgs.push(req);
        return { id: 'tab-ok' };
      },
      confirmExternalUrl: async (url: string) => {
        confirmedUrls.push(url);
        return { ok: true };
      },
      clearAccountSession: async (accountKey: string) => {
        clearedAccounts.push(accountKey);
        return { ok: true };
      },
    } as unknown as BrowserTabManager,
    cdpService: {} as unknown as CdpService,
    trayManager: {} as unknown as TrayNotificationManager,
    prefsStore,
    emitEvent: () => {},
  });

  const invoke = (channel: string, ...args: unknown[]) => {
    const handler = handlers.get(channel);
    assert.ok(handler, `Missing IPC handler for ${channel}`);
    return handler(fakeEvent, ...args);
  };

  return {
    invoke,
    dispose,
    getPrefs: () => ({ ...prefs }),
    confirmedUrls,
    clearedAccounts,
    openedTabArgs,
  };
}

describe('IPC security guards (R3-15, R3P-02, R3P-03, R3P-06)', () => {
  it('strips scheduledWakeupEnabled and scheduledWakeupIntervalMinutes in setDesktopPrefs', async () => {
    const h = loadIpcHarness();
    try {
      const updated = (await h.invoke(IPC_CHANNELS.setDesktopPrefs, {
        closeToTray: false,
        scheduledWakeupEnabled: true,
        scheduledWakeupIntervalMinutes: 60,
      })) as DesktopPreferences;

      assert.equal(updated.closeToTray, false);
      assert.equal(updated.scheduledWakeupEnabled, DEFAULT_DESKTOP_PREFS.scheduledWakeupEnabled);
      assert.equal(
        updated.scheduledWakeupIntervalMinutes,
        DEFAULT_DESKTOP_PREFS.scheduledWakeupIntervalMinutes,
      );
      assert.equal(h.getPrefs().scheduledWakeupEnabled, false);
    } finally {
      h.dispose();
    }
  });

  it('rejects missing or default accountKey on openWebTab IPC', async () => {
    const h = loadIpcHarness();
    try {
      await assert.rejects(() =>
        Promise.resolve(
          h.invoke(IPC_CHANNELS.openWebTab, {
            url: 'https://tieba.baidu.com/',
          }),
        ),
      );
      await assert.rejects(() =>
        Promise.resolve(
          h.invoke(IPC_CHANNELS.openWebTab, {
            url: 'https://tieba.baidu.com/',
            accountKey: 'default',
          }),
        ),
      );
      await h.invoke(IPC_CHANNELS.openWebTab, {
        url: 'https://tieba.baidu.com/',
        accountKey: 'acc_42',
      });
      assert.equal(h.openedTabArgs.length, 1);
    } finally {
      h.dispose();
    }
  });

  it('wires confirmExternalUrl (token) and clearAccountSession IPC channels with validation', async () => {
    const h = loadIpcHarness();
    try {
      await assert.rejects(() =>
        Promise.resolve(h.invoke(IPC_CHANNELS.confirmExternalUrl, '   ')),
      );
      await assert.rejects(() =>
        Promise.resolve(h.invoke(IPC_CHANNELS.confirmExternalUrl, 'a'.repeat(129))),
      );
      const token = '0123456789abcdef0123456789abcdef';
      const openRes = await h.invoke(IPC_CHANNELS.confirmExternalUrl, token);
      assert.deepEqual(openRes, { ok: true });
      assert.deepEqual(h.confirmedUrls, [token]);

      await assert.rejects(() =>
        Promise.resolve(h.invoke(IPC_CHANNELS.clearAccountSession, '')),
      );
      const clearRes = await h.invoke(IPC_CHANNELS.clearAccountSession, 'acc_42');
      assert.deepEqual(clearRes, { ok: true });
      assert.deepEqual(h.clearedAccounts, ['acc_42']);
    } finally {
      h.dispose();
    }
  });
});
