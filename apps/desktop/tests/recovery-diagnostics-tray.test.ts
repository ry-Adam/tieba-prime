import assert from 'node:assert/strict';
import Module from 'node:module';
import { describe, it } from 'node:test';
import {
  CORE_FAILURE_COPY,
  classifyCoreFailure,
} from '../src/main/core-process';
import {
  DiagnosticLogRingBuffer,
  MAX_DIAGNOSTIC_BYTES,
  MAX_DIAGNOSTIC_LOG_LINES,
  buildDiagnosticBundle,
  redactDiagnosticText,
} from '../src/main/diagnostic-bundle';
import { bindPowerMonitorWake, createSleepWakeController } from '../src/main/power-wake';
import { DEFAULT_DESKTOP_PREFS } from '../src/main/prefs';
import { buildStartupSplashHtml } from '../src/main/startup-splash';
import { buildTrayMenuTemplate, formatTraySignLabel } from '../src/main/tray-menu';
import {
  IPC_CHANNELS,
  type CoreFailureCategory,
  type DesktopPreferences,
} from '../src/shared/types';
import type * as IpcModule from '../src/main/ipc';

const FORBIDDEN_UI_TERMS = [
  'ENOENT',
  'EACCES',
  'EPERM',
  'EADDRINUSE',
  'ETIMEDOUT',
  'spawn',
  'Sidecar',
  'code=',
  'signal=',
  'TIEBA_PRIME_',
  'WebContentsView',
  'Partition',
  'CDP',
  'Confirm Token',
  'Token 桶',
];

describe('Friendly failure categories & recovery splash UI', () => {
  it('maps errno errors into the 4 structured Chinese categories without forbidden jargon', () => {
    const cases: Array<{ err: unknown; expected: CoreFailureCategory }> = [
      {
        err: Object.assign(new Error('spawn ENOENT'), { code: 'ENOENT' }),
        expected: 'missing_or_quarantined',
      },
      {
        err: Object.assign(new Error('spawn EACCES'), { code: 'EACCES' }),
        expected: 'permission_denied',
      },
      {
        err: Object.assign(new Error('startup timeout'), { code: 'ETIMEDOUT' }),
        expected: 'startup_timeout',
      },
      {
        err: new Error('unexpected crash code=101'),
        expected: 'unexpected_exit',
      },
    ];

    for (const c of cases) {
      const info = classifyCoreFailure(c.err);
      assert.equal(info.category, c.expected);
      assert.ok(info.title.length > 0);
      assert.ok(info.description.length > 0);
      for (const term of FORBIDDEN_UI_TERMS) {
        assert.equal(
          info.title.includes(term) || info.description.includes(term),
          false,
          `Failure copy for ${c.expected} must not contain "${term}"`,
        );
      }
    }
  });

  it('renders calm recovery splash HTML with adaptive theme, amber shield, actions, and zero jargon', () => {
    const dataUrl = buildStartupSplashHtml({
      failure: CORE_FAILURE_COPY.missing_or_quarantined,
    });
    assert.ok(dataUrl.startsWith('data:text/html;charset=utf-8,'));
    const html = decodeURIComponent(dataUrl.slice('data:text/html;charset=utf-8,'.length));

    assert.match(html, /prefers-color-scheme:\s*dark/);
    assert.match(html, /#b45309/i);
    assert.match(html, /#fef3c7/i);
    assert.match(html, /重试启动/);
    assert.match(html, /正在重新启动…/);
    assert.match(html, /导出诊断日志/);
    assert.match(html, /已导出，内容不含任何账号凭据/);
    assert.match(html, /打开安装目录/);
    assert.match(html, /查看排查说明/);
    assert.match(html, /无需关闭安全软件的整体防护/);

    for (const term of FORBIDDEN_UI_TERMS) {
      assert.equal(html.includes(term), false, `Splash HTML must not contain "${term}"`);
    }
  });
});

describe('Diagnostic bundle redaction & size bounds', () => {
  it('redacts every sentinel secret category with zero leaks', () => {
    const sentinels = {
      bduss: 'SENTINEL_BDUSS_9f8a7b6c5d4e',
      stoken: 'SENTINEL_STOKEN_1a2b3c4d5e',
      bfess: 'SENTINEL_BFESS_777888999000',
      ptoken: 'SENTINEL_PTOKEN_aa11bb22cc33',
      localToken: 'SENTINEL_LOCAL_TOKEN_xyz123',
      masterKey: 'SENTINEL_MASTER_KEY_abc456',
      bridgeSecret: 'SENTINEL_BRIDGE_SECRET_789',
      adminPass: 'SENTINEL_ADMIN_PASS_000111',
      bearer: 'SENTINEL_BEARER_JWT_aaa.bbb.ccc',
      cookieVal: 'SENTINEL_COOKIE_HEADER_value',
      openaiKey: 'sk-SENTINEL_OPENAI_1234567890abcdef',
      geminiKey: 'AIzaSySENTINEL_GEMINI_1234567890xyz',
      serverChanKey: 'SCT_SENTINEL_FTQQ_KEY_987654',
      telegramBot: '123456789:SENTINEL_TG_BOT_TOKEN_xyz',
      webhookQueryToken: 'SENTINEL_WEBHOOK_QUERY_SECRET',
      winUser: 'AliceSentinelWin',
      linuxUser: 'bobsentinellinux',
      macUser: 'carolsentinelmac',
    };

    const raw = [
      `cookie line BDUSS=${sentinels.bduss}; STOKEN=${sentinels.stoken}; BDUSS_BFESS=${sentinels.bfess}`,
      `json {"PTOKEN": "${sentinels.ptoken}", "api_key": "SENTINEL_API_KEY_99"}`,
      `TIEBA_PRIME_LOCAL_TOKEN=${sentinels.localToken} TIEBA_PRIME_MASTER_KEY=${sentinels.masterKey}`,
      `TIEBA_PRIME_DESKTOP_BRIDGE_SECRET=${sentinels.bridgeSecret} TIEBA_PRIME_ADMIN_PASSWORD=${sentinels.adminPass}`,
      `Authorization: Bearer ${sentinels.bearer}`,
      `Cookie: foo=${sentinels.cookieVal}; bar=1`,
      `Set-Cookie: sid=${sentinels.cookieVal}; HttpOnly`,
      `openai=${sentinels.openaiKey} gemini=${sentinels.geminiKey}`,
      `https://sctapi.ftqq.com/${sentinels.serverChanKey}.send`,
      `https://api.telegram.org/bot${sentinels.telegramBot}/sendMessage`,
      `https://example.com/hook?token=${sentinels.webhookQueryToken}&msg=hi`,
      `path C:\\Users\\${sentinels.winUser}\\AppData\\Roaming\\tieba-prime`,
      `path /home/${sentinels.linuxUser}/.config/tieba-prime-test/test-account.env`,
      `path /Users/${sentinels.macUser}/Library/Application Support/tieba-prime`,
    ].join('\n');

    const bundle = buildDiagnosticBundle({
      appVersion: '0.1.0',
      platform: 'win32',
      arch: 'x64',
      scaleFactor: 1.5,
      coreStatus: 'error',
      failureCategory: 'missing_or_quarantined',
      health: { status: 'degraded', token: sentinels.localToken },
      logs: raw.split('\n'),
      runtimeSecrets: [sentinels.localToken, sentinels.masterKey, sentinels.bridgeSecret],
    });

    for (const [name, value] of Object.entries(sentinels)) {
      assert.equal(bundle.includes(value), false, `Sentinel "${name}" leaked into diagnostic bundle`);
    }
    assert.equal(bundle.includes('SENTINEL_API_KEY_99'), false);
    assert.match(bundle, /\[已脱敏_会话凭据\]/);
    assert.match(bundle, /\[已脱敏_内部令牌\]/);
    assert.match(bundle, /\[已脱敏_请求头\]/);
    assert.match(bundle, /\[已脱敏_密钥\]/);
    assert.match(bundle, /<USER_HOME>/);
    assert.match(bundle, /导出内容已自动隐藏账号登录凭据与密钥/);
    assert.ok(Buffer.byteLength(bundle, 'utf8') <= MAX_DIAGNOSTIC_BYTES);
  });

  it('caps DiagnosticLogRingBuffer to 200 lines and enforces 2 MiB output limit', () => {
    const ring = new DiagnosticLogRingBuffer();
    for (let i = 0; i < 300; i += 1) {
      ring.push('core', `line-${i} BDUSS=SECRET_${i}`);
    }
    const lines = ring.getLines();
    assert.equal(lines.length, MAX_DIAGNOSTIC_LOG_LINES);
    assert.equal(lines.some((l) => l.includes('SECRET_')), false);

    // Build with oversized lines to verify strict <= 2 MiB truncation
    const hugeLines = Array.from({ length: 200 }, (_, i) => `row-${i}-${'X'.repeat(20_000)}`);
    const bundle = buildDiagnosticBundle({
      appVersion: '0.1.0',
      platform: 'linux',
      arch: 'x64',
      coreStatus: 'ready',
      logs: hugeLines,
    });
    assert.ok(Buffer.byteLength(bundle, 'utf8') <= MAX_DIAGNOSTIC_BYTES);
    assert.equal(redactDiagnosticText('plain ok message'), 'plain ok message');
  });
});

describe('Streamlined tray menu & sign summary', () => {
  it('formats sign summary labels and orders top-level menu with collapsed prefs submenu', () => {
    assert.equal(formatTraySignLabel(null), null);
    assert.equal(
      formatTraySignLabel({ loggedIn: false, signed: 0, total: 5 }),
      null,
    );
    assert.equal(
      formatTraySignLabel({ loggedIn: true, signed: 3, total: 10 }),
      '今日签到：已签 3/10',
    );
    assert.equal(
      formatTraySignLabel({ loggedIn: true, signed: 10, total: 10 }),
      '今日已全部签到',
    );

    const template = buildTrayMenuTemplate({
      patrolPaused: false,
      patrolToggleBusy: false,
      signSummary: { loggedIn: true, signed: 4, total: 12 },
      prefs: { ...DEFAULT_DESKTOP_PREFS },
      onShowMainWindow: () => {},
      onNavigateRoute: () => {},
      onTogglePatrol: () => {},
      onToggleAutoStart: () => {},
      onToggleCloseToTray: () => {},
      onToggleScheduledWakeup: () => {},
      onOpenUserDataDir: () => {},
      onRequestQuit: () => {},
    });

    const visible = template.filter((item) => item.type !== 'separator');
    assert.deepEqual(
      visible.map((item) => item.label),
      [
        '打开 贴吧 Prime',
        '今日签到：已签 4/12',
        '待审处理箱',
        '循封任务',
        '暂停后台巡检',
        '偏好设置',
        '退出 贴吧 Prime',
      ],
    );
    const prefsSubmenu = visible.find((item) => item.id === 'prefs-submenu');
    assert.equal(prefsSubmenu?.type, 'submenu');
    assert.ok((prefsSubmenu?.submenu?.length ?? 0) >= 5);
  });
});

describe('IPC prefs bidirectional sync & splash sender isolation', () => {
  it('syncs updateDesktopPrefs with tray menu and blocks privileged IPC from splash URL', async () => {
    const handlers = new Map<string, (event: unknown, ...args: unknown[]) => unknown>();
    const fakeElectron = {
      ipcMain: {
        handle: (channel: string, handler: (event: unknown, ...args: unknown[]) => unknown) => {
          handlers.set(channel, handler);
        },
        removeHandler: (channel: string) => {
          handlers.delete(channel);
        },
      },
    };
    const moduleAny = Module as unknown as {
      _load: (request: string, parent: unknown, isMain: boolean) => unknown;
    };
    const origLoad = moduleAny._load;
    moduleAny._load = function (request: string, parent: unknown, isMain: boolean) {
      if (request === 'electron') return fakeElectron;
      return origLoad.call(this, request, parent, isMain);
    };

    let dispose: (() => void) | null = null;
    try {
      // eslint-disable-next-line @typescript-eslint/no-require-imports
      const { registerDesktopIpcHandlers } = require('../src/main/ipc') as typeof IpcModule;
      let prefs: DesktopPreferences = { ...DEFAULT_DESKTOP_PREFS };
      let trayRefreshCount = 0;
      let lastSignSummary: unknown = undefined;
      const mainFrame = { url: 'http://127.0.0.1:8080/' };
      const splashFrame = { url: 'data:text/html;charset=utf-8,recovery' };
      const fakeWin = {
        isDestroyed: () => false,
        webContents: { mainFrame },
      };

      dispose = registerDesktopIpcHandlers({
        getMainWindow: () => fakeWin as never,
        isTrustedSenderUrl: (url) => url.startsWith('http://127.0.0.1:8080/'),
        isSplashSenderUrl: (url) => url.startsWith('data:text/html;'),
        coreProcess: {
          getConnectionInfo: () => ({
            baseUrl: 'http://127.0.0.1:8080',
            wsUrl: 'ws://127.0.0.1:8080/api/ws',
            token: null,
            mode: 'desktop_local',
            managed: true,
          }),
        } as never,
        coordinator: {} as never,
        tabManager: {} as never,
        cdpService: {} as never,
        trayManager: {
          refreshMenu: () => {
            trayRefreshCount += 1;
          },
          setSignSummary: (s: unknown) => {
            lastSignSummary = s;
          },
        } as never,
        prefsStore: {
          get: () => ({ ...prefs }),
          update: (patch: Partial<DesktopPreferences>) => {
            prefs = { ...prefs, ...patch };
            return { ...prefs };
          },
        } as never,
        exportDiagnostics: async () => ({
          ok: true,
          message: '已导出，内容不含任何账号凭据',
        }),
        retryCoreStart: async () => ({ ok: true }),
        emitEvent: () => {},
      });

      const appEvent = { sender: fakeWin.webContents, senderFrame: mainFrame };
      const splashEvent = { sender: fakeWin.webContents, senderFrame: splashFrame };

      // 1. updateDesktopPrefs syncs prefs and triggers tray refresh
      const updated = (await handlers.get(IPC_CHANNELS.updateDesktopPrefs)!(appEvent, {
        autoStart: true,
        closeToTray: false,
        scheduledWakeupEnabled: true, // must be stripped!
      })) as DesktopPreferences;
      assert.equal(updated.autoStart, true);
      assert.equal(updated.closeToTray, false);
      assert.equal(updated.scheduledWakeupEnabled, false);
      assert.equal(trayRefreshCount, 1);

      // 2. updateTraySignSummary forwards summary
      await handlers.get(IPC_CHANNELS.updateTraySignSummary)!(appEvent, {
        loggedIn: true,
        signed: 2,
        total: 5,
      });
      assert.deepEqual(lastSignSummary, { loggedIn: true, signed: 2, total: 5 });

      // 3. Recovery splash CAN call exportDiagnostics / retryCoreStart...
      fakeWin.webContents.mainFrame = splashFrame;
      const diag = (await handlers.get(IPC_CHANNELS.exportDiagnostics)!(splashEvent)) as {
        ok: boolean;
      };
      assert.equal(diag.ok, true);

      // 4. ...but CANNOT call privileged channels!
      await assert.rejects(() =>
        Promise.resolve(handlers.get(IPC_CHANNELS.getServerConnection)!(splashEvent)),
      );
      await assert.rejects(() =>
        Promise.resolve(handlers.get(IPC_CHANNELS.updateDesktopPrefs)!(splashEvent, { autoStart: false })),
      );
    } finally {
      dispose?.();
      moduleAny._load = origLoad;
    }
  });
});

describe('Sleep/wake 2s debouncer', () => {
  it('merges rapid resume and unlock-screen events into a single wake callback', async () => {
    const listeners = new Map<string, Array<() => void>>();
    const fakeMonitor = {
      on(event: 'resume' | 'unlock-screen', fn: () => void) {
        const list = listeners.get(event) ?? [];
        list.push(fn);
        listeners.set(event, list);
      },
      removeListener(event: 'resume' | 'unlock-screen', fn: () => void) {
        const list = listeners.get(event) ?? [];
        listeners.set(
          event,
          list.filter((item) => item !== fn),
        );
      },
    };

    let wakeCount = 0;
    const unbind = bindPowerMonitorWake(
      fakeMonitor,
      () => {
        wakeCount += 1;
      },
      60,
    );

    const emit = (ev: string) => {
      for (const fn of listeners.get(ev) ?? []) fn();
    };

    emit('resume');
    await new Promise((r) => setTimeout(r, 20));
    emit('unlock-screen');
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(wakeCount, 0, 'Should still be debounced inside window');

    await new Promise((r) => setTimeout(r, 80));
    assert.equal(wakeCount, 1, 'Should coalesce burst into one wake trigger');

    const ctrl = createSleepWakeController(() => {
      wakeCount += 1;
    }, 30);
    ctrl.trigger();
    ctrl.dispose();
    await new Promise((r) => setTimeout(r, 60));
    assert.equal(wakeCount, 1, 'Disposed controller must not fire');

    unbind();
  });
});

describe('Standalone bare Bearer token redaction', () => {
  it('redacts bare Bearer tokens without an Authorization header prefix', () => {
    const bareJwt = 'eyJhbGciOiJIUzI1NiJ9.SENTINEL_BARE_PAYLOAD.SENTINEL_SIG_98765';
    const raw = `upstream rejected token: Bearer ${bareJwt} during retry`;
    const redacted = redactDiagnosticText(raw);
    assert.equal(redacted.includes(bareJwt), false, 'Bare Bearer token must never leak');
    assert.equal(
      redacted.includes('SENTINEL_BARE_PAYLOAD'),
      false,
      'Bare Bearer payload must never leak',
    );
    assert.match(redacted, /Bearer \[已脱敏_请求头\]/);
  });

  it('redacts X-Tieba-Desktop-Bridge-Secret, Proxy-Authorization, and non-HTTP URL credentials', () => {
    const raw = [
      'X-Tieba-Desktop-Bridge-Secret: SENTINEL_BRIDGE_HEADER_123',
      'Proxy-Authorization: Basic SENTINEL_PROXY_AUTH_456',
      'proxy=socks5://socksuser:SENTINEL_SOCKS_789@127.0.0.1:1080',
      'proxy2=socks5h://suser:SENTINEL_SOCKS5H_111@proxy.local:1080',
      'db=postgres://pguser:SENTINEL_PG_222@db.internal:5432/tieba',
      'db2=postgresql://pg2:SENTINEL_PGSQL_333@db.internal:5432/tieba',
      'cache=redis://:SENTINEL_REDIS_444@127.0.0.1:6379/0',
      'cache2=rediss://ruser:SENTINEL_REDISS_555@cache.internal:6380/0',
      'ws=wss://wsuser:SENTINEL_WSS_666@example.com/api/ws',
    ].join('\n');
    const redacted = redactDiagnosticText(raw);
    for (const sentinel of [
      'SENTINEL_BRIDGE_HEADER_123',
      'SENTINEL_PROXY_AUTH_456',
      'SENTINEL_SOCKS_789',
      'SENTINEL_SOCKS5H_111',
      'SENTINEL_PG_222',
      'SENTINEL_PGSQL_333',
      'SENTINEL_REDIS_444',
      'SENTINEL_REDISS_555',
      'SENTINEL_WSS_666',
    ]) {
      assert.equal(redacted.includes(sentinel), false, `${sentinel} must be redacted`);
    }
  });
});
