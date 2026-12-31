import { _electron as electron, expect, test } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  WEB_DIST_DIR,
  acceptDisclaimer,
  startFreshServer,
  type FreshServerHandle,
} from '../helpers/app';
import {
  attachHealthTracker,
  auditDomHealth,
  waitForHomeDigestSettled,
} from '../helpers/dom-health';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '../../..');
const DESKTOP_MAIN = path.join(REPO_ROOT, 'apps/desktop/dist/main/index.js');
const ARTIFACTS_DIR = path.resolve(__dirname, '../artifacts');
const ELECTRON_SHOTS_DIR = path.join(ARTIFACTS_DIR, 'screenshots', 'electron');

interface TiebaDesktopHandle {
  isDesktop: boolean;
  getServerConnection: () => Promise<{ baseUrl: string; wsUrl: string; mode: string; managed: boolean }>;
  getDesktopPrefs?: () => Promise<{ theme?: string; closeToTray?: boolean; hardwareAcceleration?: boolean }>;
  setModalOverlayActive: (active: boolean, sourceId?: string) => Promise<unknown>;
  updateViewportLayout: (input: {
    activeWebTabId?: string | null;
    contentRect?: { x: number; y: number; width: number; height: number };
    rightDrawerWidth?: number;
  }) => Promise<unknown>;
}

/**
 * 自动定位 Electron 35 可执行文件：
 * 1. `TIEBA_PRIME_ELECTRON_EXECUTABLE_PATH`
 * 2. `apps/desktop/node_modules/electron/dist/electron(.exe)`
 * 3. 若本机 `~/.cache/electron/electron-v35.7.5-linux-x64.zip` 存在，自动解压到 `/tmp/electron-35-test`
 */
function findElectronExecutable(): string | undefined {
  const fromEnv = process.env.TIEBA_PRIME_ELECTRON_EXECUTABLE_PATH?.trim();
  if (fromEnv && fs.existsSync(fromEnv)) return fromEnv;

  const candidates = [
    path.join(REPO_ROOT, 'apps/desktop/node_modules/electron/dist/electron'),
    path.join(REPO_ROOT, 'apps/desktop/node_modules/electron/dist/electron.exe'),
    '/tmp/electron-35-test/electron',
  ];
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) return candidate;
  }

  const cachedZip = path.join(os.homedir(), '.cache', 'electron', 'electron-v35.7.5-linux-x64.zip');
  if (process.platform === 'linux' && fs.existsSync(cachedZip)) {
    const extractDir = '/tmp/electron-35-test';
    fs.mkdirSync(extractDir, { recursive: true });
    execFileSync('unzip', ['-q', '-o', cachedZip, '-d', extractDir], { stdio: 'ignore' });
    const extracted = path.join(extractDir, 'electron');
    if (fs.existsSync(extracted)) {
      fs.chmodSync(extracted, 0o755);
      return extracted;
    }
  }

  return undefined;
}

test.describe('Electron 真桌面窗口冒烟与浮层协同验证', () => {
  test('启动桌面主进程、校验 sandbox preload 与 getDesktopPrefs、模态遮罩协同并输出双主题实拍', async () => {
    // CI 共享 runner 在 Xvfb 软件渲染下冷启 Electron + 重载 + 多次截图容易超过默认 30s
    test.setTimeout(120_000);
    const isCI = process.env.CI === 'true' || process.env.CI === '1';
    if (!fs.existsSync(DESKTOP_MAIN)) {
      if (isCI) throw new Error(`CI 缺少桌面端构建产物：${DESKTOP_MAIN}`);
      test.skip(true, `缺少构建产物：${DESKTOP_MAIN}`);
    }

    const executablePath = findElectronExecutable();
    if (!executablePath) {
      if (isCI) throw new Error('CI 未找到 Electron 35 可执行文件或本地缓存包');
      test.skip(true, '未找到 Electron 35 可执行文件或本地缓存包');
    }

    const envUrl = process.env.TIEBA_PRIME_DEV_SERVER_URL?.trim() || process.env.TIEBA_PRIME_E2E_URL?.trim();
    let ownedServer: FreshServerHandle | null = null;
    const serverUrl = envUrl ? envUrl.replace(/\/+$/, '') : (ownedServer = await startFreshServer()).url;

    let app: Awaited<ReturnType<typeof electron.launch>> | null = null;
    // 独立的应用数据目录：不读写本机真实桌面端配置，每次都是干净起点
    const userDataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tp-e2e-electron-'));

    try {
      app = await electron.launch({
        executablePath,
        args: [DESKTOP_MAIN, '--no-sandbox', '--disable-dev-shm-usage', `--user-data-dir=${userDataDir}`],
        env: {
          ...process.env,
          TIEBA_PRIME_DEV_SERVER_URL: serverUrl,
          TIEBA_PRIME_WEB_DIR: WEB_DIST_DIR,
        },
      });

      const page = await app.firstWindow();
      const health = attachHealthTracker(page);

      // 等待桌面端从启动闪屏切换到核心服务地址后再写入免责声明并刷新，避免 ERR_ABORTED 竞态
      const expectedOrigin = new URL(serverUrl).origin;
      await page.waitForURL((u) => u.origin === expectedOrigin, { timeout: 30_000 });
      await page.waitForLoadState('domcontentloaded');
      await acceptDisclaimer(page.context());
      await page.reload({ waitUntil: 'domcontentloaded' });
      await expect(page.locator('main:not(.hidden)').first()).toBeVisible();
      const topbarNav = page.locator('[data-testid="topbar-nav"]');
      await expect(topbarNav).toBeVisible();
      await expect(topbarNav.getByTestId('nav-item-home')).toBeVisible();
      await expect(topbarNav.getByTestId('nav-item-messages')).toBeVisible();
      await expect(topbarNav.getByTestId('open-palette-btn')).toBeVisible();

      const sidebar = page.locator('aside[aria-label="导航"]');
      await expect(sidebar).toHaveAttribute('data-sidebar-mode', 'hidden');
      expect(await sidebar.boundingBox(), 'Electron 启动默认侧栏应为 0px 隐藏').toBeNull();

      // 校验 sandbox preload 暴露的桌面桥接口与 getDesktopPrefs
      const bridgeState = await page.evaluate(async () => {
        const api = (window as unknown as { tiebaDesktop?: TiebaDesktopHandle }).tiebaDesktop;
        if (!api) {
          return { present: false, isDesktop: false, baseUrl: '', mode: '', hasPrefsFn: false, prefsOk: false };
        }
        const conn = await api.getServerConnection();
        const hasPrefsFn = typeof api.getDesktopPrefs === 'function';
        const prefs = hasPrefsFn ? await api.getDesktopPrefs!() : null;
        return {
          present: true,
          isDesktop: api.isDesktop === true,
          baseUrl: conn.baseUrl,
          mode: conn.mode,
          hasPrefsFn,
          prefsOk: prefs !== null && typeof prefs === 'object',
        };
      });

      expect(bridgeState.present, 'window.tiebaDesktop 必须已通过 sandbox preload 注入').toBe(true);
      expect(bridgeState.isDesktop, 'window.tiebaDesktop.isDesktop 必须为 true').toBe(true);
      expect(bridgeState.baseUrl).toBe(serverUrl);
      expect(bridgeState.hasPrefsFn, 'window.tiebaDesktop.getDesktopPrefs 必须可用').toBe(true);
      expect(bridgeState.prefsOk, 'getDesktopPrefs() 应返回有效偏好对象').toBe(true);

      // 验证浮层模态协同 IPC（setModalOverlayActive + updateViewportLayout）双向调用无异常
      await page.evaluate(async () => {
        const api = (window as unknown as { tiebaDesktop: TiebaDesktopHandle }).tiebaDesktop;
        await api.setModalOverlayActive(true, 'e2e-smoke');
        await api.updateViewportLayout({
          activeWebTabId: null,
          contentRect: { x: 240, y: 0, width: 1200, height: 900 },
          rightDrawerWidth: 0,
        });
        await api.setModalOverlayActive(false, 'e2e-smoke');
      });

      // Light 主题审计与截图（E01 + electron-window.png）
      await page.evaluate(() => {
        window.localStorage.setItem('tp.theme', 'light');
        document.documentElement.dataset.theme = 'light';
      });
      await waitForHomeDigestSettled(page);
      await auditDomHealth(page, 'electron:main-window-light', { strictExternalImages: false });
      fs.mkdirSync(ARTIFACTS_DIR, { recursive: true });
      fs.mkdirSync(ELECTRON_SHOTS_DIR, { recursive: true });
      await page.screenshot({
        path: path.join(ARTIFACTS_DIR, 'electron-window.png'),
        fullPage: false,
        animations: 'disabled',
      });
      await page.screenshot({
        path: path.join(ELECTRON_SHOTS_DIR, 'E01-electron-main-home.png'),
        fullPage: false,
        animations: 'disabled',
      });

      // 截完冷启动首屏图（零键盘焦点框）后再验证抽屉式侧栏展开/收起与 Escape 返回
      await page.locator('[data-testid="sidebar-toggle"]').click();
      await expect(sidebar).toHaveAttribute('data-sidebar-state', 'open');
      await expect(sidebar).toBeVisible();
      await page.keyboard.press('Escape');
      const escapeClosedDrawer =
        (await sidebar.getAttribute('data-sidebar-state')) === 'closed';
      if (!escapeClosedDrawer) {
        await page.locator('[data-testid="sidebar-backdrop"]').click();
        await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');
      }

      // E03: 打开 CommandPalette 验证模态覆盖层协同
      await page.keyboard.press('Control+k');
      await expect(page.locator('dialog[aria-label="万能直达"]')).toBeVisible();
      await page.screenshot({
        path: path.join(ELECTRON_SHOTS_DIR, 'E03-electron-modal-overlay.png'),
        fullPage: false,
        animations: 'disabled',
      });
      await page.keyboard.press('Escape');

      // Dark 主题审计与截图（electron-window-dark.png）
      await page.evaluate(() => {
        window.localStorage.setItem('tp.theme', 'dark');
        document.documentElement.dataset.theme = 'dark';
      });
      await waitForHomeDigestSettled(page);
      await auditDomHealth(page, 'electron:main-window-dark', { strictExternalImages: false });
      await page.screenshot({
        path: path.join(ARTIFACTS_DIR, 'electron-window-dark.png'),
        fullPage: false,
        animations: 'disabled',
      });

      health.assertClean('electron:main-window');
      expect(
        escapeClosedDrawer,
        'BUG-R4-02: Electron 桌面壳按 Escape 必须关闭悬浮侧栏抽屉（当前 App.svelte/Sidebar.svelte 未处理 sidebarDrawerOpen）',
      ).toBe(true);
    } finally {
      if (app) {
        const proc = app.process();
        await Promise.race([
          app.close().catch(() => {}),
          new Promise<void>((resolve) => setTimeout(resolve, 10_000)),
        ]);
        if (proc && proc.exitCode === null && !proc.killed) {
          try {
            proc.kill('SIGKILL');
          } catch {
            // ignore already-exited process
          }
        }
      }
      fs.rmSync(userDataDir, { recursive: true, force: true });
      if (ownedServer) await ownedServer.stop();
    }
  });
});
