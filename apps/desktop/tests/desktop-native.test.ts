import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { describe, it } from 'node:test';
import { DEFAULT_DESKTOP_PREFS } from '../src/main/prefs';
import { buildTrayMenuTemplate } from '../src/main/tray-menu';
import {
  APP_DISPLAY_NAME,
  buildMainWindowOptions,
  resolveAppIconPath,
  resolveTrayIconPath,
  shouldHideMenuBar,
} from '../src/main/window-config';

const DESKTOP_ROOT = path.resolve(__dirname, '../..');
const ICONS_DIR = path.join(DESKTOP_ROOT, 'resources', 'icons');
const PNG_SIGNATURE = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);

const FORBIDDEN_UI_JARGON =
  /SillyTavern|TauriTavern|Prompt Manager|Lorebook|World Info|Outlets|Sidecar|WebContentsView|CDP|Partition|Confirm Token|C0\/C1\/C2|L1\/L2|Token 桶|systemd|schtasks|launchd|cron|--run-due-once/i;

function readPngHeader(filePath: string): {
  width: number;
  height: number;
  bitDepth: number;
  colorType: number;
} {
  const buf = fs.readFileSync(filePath);
  assert.ok(buf.length >= 33, `PNG too small: ${filePath}`);
  assert.deepEqual(buf.subarray(0, 8), PNG_SIGNATURE, `Invalid PNG magic: ${filePath}`);
  assert.equal(buf.subarray(12, 16).toString('ascii'), 'IHDR', 'Missing IHDR chunk');
  return {
    width: buf.readUInt32BE(16),
    height: buf.readUInt32BE(20),
    bitDepth: buf[24],
    colorType: buf[25],
  };
}

describe('K-02: main window menu bar & security configuration', () => {
  it('hides native menu bar by default on Windows and Linux, keeps it on macOS', () => {
    assert.equal(shouldHideMenuBar('win32'), true);
    assert.equal(shouldHideMenuBar('linux'), true);
    assert.equal(shouldHideMenuBar('darwin'), false);

    const winOpts = buildMainWindowOptions({
      platform: 'win32',
      preloadPath: '/app/preload.js',
      iconPath: '/app/icons/icon.ico',
    });
    assert.equal(winOpts.autoHideMenuBar, true);
    assert.equal(winOpts.icon, '/app/icons/icon.ico');
    assert.equal(winOpts.title, APP_DISPLAY_NAME);
    assert.equal(winOpts.webPreferences.sandbox, true);
    assert.equal(winOpts.webPreferences.contextIsolation, true);
    assert.equal(winOpts.webPreferences.nodeIntegration, false);
    assert.equal(winOpts.webPreferences.webSecurity, true);

    const linuxOpts = buildMainWindowOptions({
      platform: 'linux',
      preloadPath: '/app/preload.js',
      iconPath: '/app/icons/icon.png',
    });
    assert.equal(linuxOpts.autoHideMenuBar, true);
    assert.equal(linuxOpts.icon, '/app/icons/icon.png');

    const macOpts = buildMainWindowOptions({
      platform: 'darwin',
      preloadPath: '/app/preload.js',
    });
    assert.equal(macOpts.autoHideMenuBar, false);
    assert.equal('icon' in macOpts, false);
  });

  it('resolves packaged and dev icon paths with graceful undefined fallback', () => {
    const winFound = resolveAppIconPath(
      '/pkg/resources',
      '/pkg/dist/main',
      'win32',
      (p) => p === path.join('/pkg/resources', 'icons', 'icon.ico'),
    );
    assert.equal(winFound, path.join('/pkg/resources', 'icons', 'icon.ico'));

    const linuxFound = resolveAppIconPath(
      '/pkg/resources',
      '/pkg/dist/main',
      'linux',
      (p) => p === path.join('/pkg/resources', 'icons', 'icon.png'),
    );
    assert.equal(linuxFound, path.join('/pkg/resources', 'icons', 'icon.png'));

    const trayFound = resolveTrayIconPath(
      '/pkg/resources',
      '/pkg/dist/main',
      (p) => p === path.join('/pkg/resources', 'icons', 'tray.png'),
    );
    assert.equal(trayFound, path.join('/pkg/resources', 'icons', 'tray.png'));

    assert.equal(
      resolveAppIconPath('/missing', '/missing', 'linux', () => false),
      undefined,
    );
    assert.equal(
      resolveTrayIconPath('/missing', '/missing', () => false),
      undefined,
    );
  });
});

describe('K-03: native Chinese tray context menu', () => {
  function createHarness(overrides?: {
    isMainWindowShown?: boolean;
    patrolPaused?: boolean;
    patrolToggleBusy?: boolean;
    scheduledWakeupBusy?: boolean;
    autoStart?: boolean;
    closeToTray?: boolean;
    scheduledWakeupEnabled?: boolean;
  }) {
    const events: string[] = [];
    const template = buildTrayMenuTemplate({
      isMainWindowShown: overrides?.isMainWindowShown ?? true,
      patrolPaused: overrides?.patrolPaused ?? false,
      patrolToggleBusy: overrides?.patrolToggleBusy ?? false,
      scheduledWakeupBusy: overrides?.scheduledWakeupBusy ?? false,
      prefs: {
        ...DEFAULT_DESKTOP_PREFS,
        autoStart: overrides?.autoStart ?? false,
        closeToTray: overrides?.closeToTray ?? true,
        scheduledWakeupEnabled: overrides?.scheduledWakeupEnabled ?? false,
      },
      onShowMainWindow: () => events.push('show'),
      onHideMainWindow: () => events.push('hide'),
      onNavigateRoute: (route) => events.push(`nav:${route}`),
      onTogglePatrol: () => events.push('patrol:toggle'),
      onToggleAutoStart: (checked) => events.push(`autoStart:${checked}`),
      onToggleCloseToTray: (checked) => events.push(`closeToTray:${checked}`),
      onToggleScheduledWakeup: (checked) => events.push(`wakeup:${checked}`),
      onOpenUserDataDir: () => events.push('openDataDir'),
      onRequestQuit: () => events.push('quit'),
    });
    return { template, events };
  }

  it('includes all required Chinese items with zero technical jargon', () => {
    const { template } = createHarness({ isMainWindowShown: true, patrolPaused: false });
    const collectLabels = (items: typeof template): string[] =>
      items.flatMap((item) => [
        ...(typeof item.label === 'string' ? [item.label] : []),
        ...(item.submenu ? collectLabels(item.submenu) : []),
      ]);
    const labels = collectLabels(template);

    assert.ok(labels.includes('打开 贴吧 Prime'));
    assert.ok(labels.includes('待审处理箱'));
    assert.ok(labels.includes('循封任务'));
    assert.ok(labels.includes('暂停后台巡检'));
    assert.ok(labels.includes('偏好设置'));
    assert.ok(labels.includes('打开软件设置'));
    assert.ok(labels.includes('开机自动启动'));
    assert.ok(labels.includes('关闭窗口时留在托盘'));
    assert.ok(labels.includes('定时唤醒完成循封'));
    assert.ok(labels.includes('打开数据目录'));
    assert.ok(labels.includes('退出 贴吧 Prime'));

    for (const label of labels) {
      assert.equal(
        FORBIDDEN_UI_JARGON.test(label),
        false,
        `Forbidden jargon leaked into tray menu label: ${label}`,
      );
    }
  });

  it('flips show/hide, patrol pause/resume, busy states, and checkbox bindings accurately', () => {
    const { template, events } = createHarness({
      isMainWindowShown: false,
      patrolPaused: true,
      patrolToggleBusy: true,
      scheduledWakeupBusy: true,
      autoStart: true,
      closeToTray: false,
      scheduledWakeupEnabled: true,
    });

    const byId = new Map(template.filter((item) => item.id).map((item) => [item.id!, item]));
    const subById = new Map(
      (byId.get('prefs-submenu')?.submenu ?? [])
        .filter((item) => item.id)
        .map((item) => [item.id!, item]),
    );
    assert.equal(byId.get('open-app')?.label, '打开 贴吧 Prime');
    assert.equal(byId.get('toggle-patrol')?.label, '恢复后台巡检');
    assert.equal(byId.get('toggle-patrol')?.enabled, false);
    assert.equal(subById.get('pref-auto-start')?.checked, true);
    assert.equal(subById.get('pref-close-to-tray')?.checked, false);
    assert.equal(subById.get('pref-scheduled-wakeup')?.checked, true);
    assert.equal(subById.get('pref-scheduled-wakeup')?.enabled, false);

    byId.get('open-app')?.click?.({});
    byId.get('nav-inbox')?.click?.({});
    byId.get('nav-batch')?.click?.({});
    byId.get('toggle-patrol')?.click?.({});
    byId.get('quit')?.click?.({});

    const prefsSubmenu = byId.get('prefs-submenu');
    assert.equal(prefsSubmenu?.type, 'submenu');
    assert.equal(prefsSubmenu?.label, '偏好设置');
    subById.get('pref-auto-start')?.click?.({ checked: false });
    subById.get('pref-close-to-tray')?.click?.({ checked: true });
    subById.get('pref-scheduled-wakeup')?.click?.({ checked: false });
    subById.get('nav-settings')?.click?.({});
    subById.get('open-data-dir')?.click?.({});

    assert.deepEqual(events, [
      'show',
      'nav:#/inbox',
      'nav:#/batch',
      'patrol:toggle',
      'quit',
      'autoStart:false',
      'closeToTray:true',
      'wakeup:false',
      'nav:#/settings',
      'openDataDir',
    ]);
  });
});

describe('branded desktop icons & ASCII packaging config', () => {
  it('has valid 512x512 icon.png and 32x32 tray.png RGBA PNG files', () => {
    const appIcon = readPngHeader(path.join(ICONS_DIR, 'icon.png'));
    assert.deepEqual(appIcon, {
      width: 512,
      height: 512,
      bitDepth: 8,
      colorType: 6,
    });

    const trayIcon = readPngHeader(path.join(ICONS_DIR, 'tray.png'));
    assert.deepEqual(trayIcon, {
      width: 32,
      height: 32,
      bitDepth: 8,
      colorType: 6,
    });
  });

  it('has valid multi-size Windows icon.ico (256/64/48/32/16)', () => {
    const icoPath = path.join(ICONS_DIR, 'icon.ico');
    const buf = fs.readFileSync(icoPath);
    assert.ok(buf.length > 6 + 5 * 16, 'ICO file too small');
    assert.equal(buf.readUInt16LE(0), 0, 'ICO reserved header must be 0');
    assert.equal(buf.readUInt16LE(2), 1, 'ICO type header must be 1');
    const count = buf.readUInt16LE(4);
    assert.equal(count, 5, 'Expected 5 icon sizes in icon.ico');

    const sizes: number[] = [];
    for (let i = 0; i < count; i++) {
      const entryOffset = 6 + i * 16;
      const w = buf[entryOffset] === 0 ? 256 : buf[entryOffset];
      const h = buf[entryOffset + 1] === 0 ? 256 : buf[entryOffset + 1];
      assert.equal(w, h, `ICO entry ${i} must be square`);
      const payloadSize = buf.readUInt32LE(entryOffset + 8);
      const payloadOffset = buf.readUInt32LE(entryOffset + 12);
      assert.ok(payloadOffset + payloadSize <= buf.length, `ICO entry ${i} out of bounds`);
      sizes.push(w);

      if (w === 256) {
        assert.deepEqual(
          buf.subarray(payloadOffset, payloadOffset + 8),
          PNG_SIGNATURE,
          '256x256 ICO entry should contain PNG payload',
        );
      } else {
        assert.equal(
          buf.readUInt32LE(payloadOffset),
          40,
          `${w}x${h} ICO entry should contain BITMAPINFOHEADER`,
        );
      }
    }

    assert.deepEqual(sizes, [256, 64, 48, 32, 16]);
  });

  it('wires branded icons, pure-ASCII package internals, and Chinese display names in electron-builder.yml', () => {
    const configPath = path.join(DESKTOP_ROOT, 'electron-builder.yml');
    const yml = fs.readFileSync(configPath, 'utf8');
    assert.match(yml, /^productName:\s*Tieba Prime$/m);
    assert.match(yml, /icon:\s*resources\/icons\/icon\.ico/);
    assert.match(yml, /icon:\s*resources\/icons\/icon\.png/);
    assert.match(yml, /^win:\s*\n(?:[ \t]+.+\n)*?[ \t]+executableName:\s*TiebaPrime$/m);
    assert.match(yml, /^win:\s*\n(?:[ \t]+.+\n)*?[ \t]+target:\s*\n(?:[ \t]+-\s*(?:target:\s*)?\w+\s*\n)*?[ \t]+-\s*(?:target:\s*)?nsis\b/m);
    assert.match(yml, /^win:\s*\n(?:[ \t]+.+\n)*?[ \t]+target:\s*\n(?:[ \t]+-\s*(?:target:\s*)?\w+\s*\n)*?[ \t]+-\s*(?:target:\s*)?portable\b/m);
    assert.match(yml, /^win:\s*\n(?:[ \t]+.+\n)*?[ \t]+target:\s*\n(?:[ \t]+-\s*(?:target:\s*)?\w+\s*\n)*?[ \t]+-\s*(?:target:\s*)?zip\b/m);
    assert.match(yml, /^linux:\s*\n(?:[ \t]+.+\n)*?[ \t]+executableName:\s*tieba-prime-desktop$/m);
    assert.match(yml, /^deb:\s*\n(?:[ \t]+.+\n)*?[ \t]+packageName:\s*tieba-prime-desktop$/m);
    assert.match(yml, /Name:\s*贴吧 Prime/);
    assert.match(yml, /shortcutName:\s*贴吧 Prime/);
    assert.match(yml, /uninstallDisplayName:\s*贴吧 Prime/);
    assert.match(yml, /^win:\s*\n(?:[ \t]+.+\n)*?[ \t]+artifactName:\s*TiebaPrime-\$\{version\}-win-\$\{arch\}\.\$\{ext\}$/m);
    assert.match(yml, /^nsis:\s*\n(?:[ \t]+.+\n)*?[ \t]+artifactName:\s*TiebaPrime-\$\{version\}-win-\$\{arch\}-Setup\.\$\{ext\}$/m);
    assert.match(yml, /^portable:\s*\n(?:[ \t]+.+\n)*?[ \t]+artifactName:\s*TiebaPrime-\$\{version\}-win-\$\{arch\}-Portable\.\$\{ext\}$/m);
    assert.match(yml, /^mac:\s*\n(?:[ \t]+.+\n)*?[ \t]+artifactName:\s*TiebaPrime-\$\{version\}-macos-\$\{arch\}\.\$\{ext\}$/m);
    const artifactLines = yml
      .split(/\r?\n/)
      .filter((line) => line.trim().startsWith('artifactName:'));
    assert.ok(artifactLines.length > 0);
    for (const line of artifactLines) {
      assert.equal(
        /^[\x20-\x7E]+$/.test(line),
        true,
        `artifactName line must be pure ASCII: ${line}`,
      );
    }
  });
});
