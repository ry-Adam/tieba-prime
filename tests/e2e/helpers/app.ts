import { expect, type BrowserContext, type Locator, type Page } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
export const REPO_ROOT = path.resolve(__dirname, '../../..');
export const WEB_DIST_DIR = path.join(REPO_ROOT, 'apps/web/dist');

export type PrimaryPageKey = 'home' | 'forums' | 'messages' | 'mine' | 'inbox' | 'rules' | 'batch' | 'settings';
export type ThemeMode = 'light' | 'dark' | 'system';

export interface PrimaryPageDef {
  key: PrimaryPageKey;
  label: string;
  shortLabel: string;
  mainAriaLabel: string;
}

export const PRIMARY_PAGES: readonly PrimaryPageDef[] = [
  { key: 'home', label: '逛贴', shortLabel: '首页', mainAriaLabel: '首页' },
  { key: 'messages', label: '消息', shortLabel: '消息', mainAriaLabel: '消息' },
  { key: 'inbox', label: '待审箱', shortLabel: '待审', mainAriaLabel: '待审箱' },
  { key: 'rules', label: '规则与巡检', shortLabel: '规则', mainAriaLabel: '规则与巡检' },
  { key: 'batch', label: '批量与循封', shortLabel: '批量', mainAriaLabel: '批量与循封' },
  { key: 'settings', label: '设置', shortLabel: '设置', mainAriaLabel: '设置' },
];

export const FIXTURE_FORUM_NAME = '城市漫游';
export const FIXTURE_FORUM_TITLE = '城市漫游吧';
export const FIXTURE_THREAD_TITLE = '雨后的老街，试试这组三张夜景';
export const FIXTURE_USER_NAME = '月光晒台';
export const FIXTURE_USER_PORTRAIT = 'tb.1.luna';
export const FIXTURE_BAWU_UID = '1234567893'; // 站务小周（城市漫游吧务）
export const FIXTURE_TARGET_UID = '1234567890'; // 小纸船（普通吧友）

export const SELECTORS = {
  sidebar: 'aside[aria-label="导航"]',
  sidebarBackdrop: '[data-testid="sidebar-backdrop"]',
  sidebarTools: '[data-testid="sidebar-tools"]',
  sidebarToggle: '[data-testid="sidebar-toggle"]',
  topbarNav: '[data-testid="topbar-nav"]',
  topbarModMenuBtn: '[data-testid="topbar-mod-menu-btn"]',
  topbarLoginBtn: '[data-testid="topbar-login-btn"]',
  accountMenuBtn: '[data-testid="account-menu-btn"]',
  homeFrequentForums: '[data-testid="home-frequent-forums"]',
  homeRecommendFeed: '[data-testid="home-recommend-feed"]',
  homeTabRecommend: '[data-testid="home-tab-recommend"]',
  homeTabForums: '[data-testid="home-tab-forums"]',
  mineView: '[data-testid="view-mine"]',
  forumsHubView: '[data-testid="view-forums"]',
  forumInfoRail: '[data-testid="forum-info-rail"]',
  threadQuickReplyBar: '[data-testid="thread-quick-reply-bar"]',
  openPaletteBtn: '[data-testid="open-palette-btn"]',
  mobileBottomNav: '[data-testid="mobile-bottom-nav"]',
  messagesView: '[data-testid="view-messages"]',
  paletteDialog: 'dialog[aria-label="万能直达"]',
  paletteInput: 'dialog[aria-label="万能直达"] input[role="combobox"]',
  assistantDrawer: 'aside:has(h2:text-is("助手")), aside:has(button[aria-label="助手设置"])',
  profileDrawer: 'aside:has(h2:text-is("个人档案"))',
  activeMain: 'main:not(.hidden):not([aria-hidden="true"])',
  loginModal: '[data-testid="login-modal"]',
} as const;

export function isMobileViewport(page: Page): boolean {
  const vp = page.viewportSize();
  return !!vp && vp.width < 768;
}

/** 解析已编译的 `tieba-prime` 统一二进制（绝不使用废弃的 tieba-prime-server） */
export function findServerBinary(): string | undefined {
  const fromEnv = process.env.TIEBA_PRIME_SERVER_BIN?.trim();
  if (fromEnv && fs.existsSync(fromEnv)) return fromEnv;
  const candidates = [
    path.join(REPO_ROOT, 'target/release/tieba-prime'),
    path.join(REPO_ROOT, 'target/debug/tieba-prime'),
  ];
  return candidates.find((p) => fs.existsSync(p));
}

export async function getFreePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      if (addr && typeof addr === 'object') {
        const { port } = addr;
        server.close(() => resolve(port));
      } else {
        server.close(() => reject(new Error('无法分配本地空闲端口')));
      }
    });
    server.on('error', reject);
  });
}

export async function waitForServerHealth(baseUrl: string, timeoutMs = 30_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  const url = `${baseUrl.replace(/\/+$/, '')}/api/health`;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(1_200) });
      if (res.ok) return;
    } catch {
      // 等待服务端启动
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`tieba-prime 服务端健康检查超时: ${url}`);
}

export interface FreshServerHandle {
  url: string;
  port: number;
  dbFile: string;
  child: ChildProcess;
  stop: () => Promise<void>;
}

/**
 * 通过 REST API 清空指定服务实例上的全部贴吧账号。
 * 用于真实验证 J1/J2 零账号冷启动引导流程。
 */
export async function deleteAllAccounts(baseUrl: string): Promise<number> {
  const base = baseUrl.replace(/\/+$/, '');
  const listRes = await fetch(`${base}/api/accounts`);
  if (!listRes.ok) {
    throw new Error(`读取账号列表失败: HTTP ${listRes.status}`);
  }
  const envelope = (await listRes.json()) as { data?: Array<{ id: string }> };
  const accounts = envelope.data ?? [];
  for (const acc of accounts) {
    const delRes = await fetch(`${base}/api/accounts/${encodeURIComponent(acc.id)}`, {
      method: 'DELETE',
    });
    if (!delRes.ok) {
      throw new Error(`删除账号 ${acc.id} 失败: HTTP ${delRes.status}`);
    }
  }
  return accounts.length;
}

/**
 * 通过 REST API 清空指定服务实例上的全部贴吧绑定，
 * 与 deleteAllAccounts 组合得到真正的「0 账号 0 贴吧」冷启动态。
 */
export async function deleteAllForums(baseUrl: string): Promise<number> {
  const base = baseUrl.replace(/\/+$/, '');
  const listRes = await fetch(`${base}/api/forums`);
  if (!listRes.ok) {
    throw new Error(`读取贴吧列表失败: HTTP ${listRes.status}`);
  }
  const envelope = (await listRes.json()) as { data?: Array<{ fid: number }> };
  const forums = envelope.data ?? [];
  for (const forum of forums) {
    const delRes = await fetch(`${base}/api/forums/${forum.fid}`, {
      method: 'DELETE',
    });
    if (!delRes.ok) {
      throw new Error(`删除贴吧 ${forum.fid} 失败: HTTP ${delRes.status}`);
    }
  }
  return forums.length;
}

export interface StartFreshServerOptions {
  /** 为 true 时启动后通过 REST API 清空预置账号与贴吧，进入真正的 0 账号冷启动态 */
  seedEmpty?: boolean;
  /** 可选运行模式（默认为 desktop） */
  mode?: 'desktop' | 'cloud' | 'local';
}

/**
 * 启动一个隔离的 `tieba-prime --fixture-mode` 子进程，
 * 自动指向 `apps/web/dist` 并使用独立临时目录（优先 `/dev/shm`）存放 SQLite 数据库与锁文件，
 * 同时捕获 stdout/stderr 尾部以便启动失败时立即输出完整退出码与崩溃日志。
 */
export async function startFreshServer(
  options: StartFreshServerOptions = {},
): Promise<FreshServerHandle> {
  const binary = findServerBinary();
  if (!binary) {
    throw new Error(
      '未找到已编译的 tieba-prime 二进制（期望 target/release/tieba-prime 或 target/debug/tieba-prime）',
    );
  }
  if (!fs.existsSync(path.join(WEB_DIST_DIR, 'index.html'))) {
    throw new Error(`缺少前端构建产物: ${path.join(WEB_DIST_DIR, 'index.html')}`);
  }

  const port = await getFreePort();
  const baseDir = fs.existsSync('/dev/shm') ? '/dev/shm' : os.tmpdir();
  const tempDir = fs.mkdtempSync(path.join(baseDir, 'tp-e2e-'));
  const dbFile = path.join(tempDir, 'state.db');
  const url = `http://127.0.0.1:${port}`;
  const MAX_LOG_CHARS = 16_384;
  let stdoutTail = '';
  let stderrTail = '';
  let exitInfo: { code: number | null; signal: NodeJS.Signals | null } | null = null;
  let spawnError: Error | null = null;

  const appendTail = (current: string, chunk: Buffer | string): string => {
    const next = current + chunk.toString();
    return next.length > MAX_LOG_CHARS ? next.slice(next.length - MAX_LOG_CHARS) : next;
  };

  const childEnv: NodeJS.ProcessEnv = {
    ...process.env,
    TIEBA_PRIME_WEB_DIR: process.env.TIEBA_PRIME_WEB_DIR || WEB_DIST_DIR,
  };
  delete childEnv.TIEBA_PRIME_ADMIN_PASSWORD;
  delete childEnv.TIEBA_PRIME_LOCAL_TOKEN;
  delete childEnv.TIEBA_PRIME_API_TOKEN;

  const child = spawn(
    binary,
    [
      '--host',
      '127.0.0.1',
      '--port',
      String(port),
      '--database-url',
      `sqlite://${dbFile}`,
      '--fixture-mode',
      '--mode',
      options.mode ?? 'desktop',
    ],
    {
      stdio: ['ignore', 'pipe', 'pipe'],
      env: childEnv,
    },
  );
  child.stdout?.on('data', (chunk: Buffer) => {
    stdoutTail = appendTail(stdoutTail, chunk);
  });
  child.stderr?.on('data', (chunk: Buffer) => {
    stderrTail = appendTail(stderrTail, chunk);
  });
  child.once('error', (err) => {
    spawnError = err;
  });
  child.once('exit', (code, signal) => {
    exitInfo = { code, signal };
  });

  const formatServerDiag = (reason: string): string => {
    const exitDesc = spawnError
      ? `spawnError=${spawnError.message}`
      : exitInfo
        ? `code=${exitInfo.code} signal=${exitInfo.signal}`
        : `running(pid=${child.pid ?? '?'})`;
    const stderrText = stderrTail.trim() || '(empty)';
    const stdoutText = stdoutTail.trim();
    return [
      `${reason} (${url}, db=${dbFile}, ${exitDesc})`,
      `--- server stderr tail ---`,
      stderrText,
      ...(stdoutText ? [`--- server stdout tail ---`, stdoutText] : []),
    ].join('\n');
  };

  let stopped = false;
  const stop = async () => {
    if (stopped) return;
    stopped = true;
    if (child.exitCode === null && child.signalCode === null && !child.killed) {
      child.kill('SIGTERM');
      await new Promise<void>((resolve) => {
        const timer = setTimeout(() => {
          try {
            child.kill('SIGKILL');
          } catch {
            // ignore
          }
          resolve();
        }, 3_000);
        child.once('exit', () => {
          clearTimeout(timer);
          resolve();
        });
      });
    }
    try {
      fs.rmSync(tempDir, { recursive: true, force: true });
    } catch {
      for (const suffix of ['', '-wal', '-shm']) {
        try {
          fs.rmSync(`${dbFile}${suffix}`, { force: true });
        } catch {
          // ignore
        }
      }
    }
  };

  try {
    const deadline = Date.now() + 30_000;
    let healthy = false;
    while (Date.now() < deadline) {
      if (spawnError || exitInfo) {
        throw new Error(formatServerDiag('tieba-prime 服务端启动阶段提前退出'));
      }
      try {
        const res = await fetch(`${url}/api/health`);
        if (res.ok) {
          healthy = true;
          break;
        }
      } catch {
        // retry until deadline or early exit
      }
      await new Promise((r) => setTimeout(r, 150));
    }
    if (!healthy) {
      throw new Error(formatServerDiag('tieba-prime 服务端健康检查超时'));
    }
    if (options.seedEmpty) {
      await deleteAllAccounts(url);
      await deleteAllForums(url);
    }
  } catch (err) {
    await stop();
    throw err;
  }

  return { url, port, dbFile, child, stop };
}

/** 在页面加载前注入主题偏好（light / dark / system，与 ui.svelte.ts 的 raw localStorage 读取一致） */
export async function applyThemePreference(page: Page, theme: ThemeMode): Promise<void> {
  await page.addInitScript((mode) => {
    try {
      window.localStorage.setItem('tp.theme', mode);
    } catch {
      // ignore storage restriction
    }
  }, theme);
  if (theme === 'dark' || theme === 'light') {
    await page.emulateMedia({ colorScheme: theme });
  }
}

/** 动态切换当前页面主题并等待 `data-theme` 生效 */
export async function switchTheme(page: Page, theme: ThemeMode): Promise<void> {
  const expected =
    theme === 'system'
      ? await page.evaluate(() => (window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'))
      : theme;
  await page.evaluate(
    ({ mode, resolved }) => {
      window.localStorage.setItem('tp.theme', mode);
      document.documentElement.dataset.theme = resolved;
    },
    { mode: theme, resolved: expected },
  );
  await expect(page.locator('html')).toHaveAttribute('data-theme', expected);
}

export const DISCLAIMER_STORAGE_KEY = 'tieba_prime_disclaimer_v1';

/** 在页面脚本运行前写入「使用须知」同意记录（首次启动弹窗另有独立用例覆盖） */
export async function acceptDisclaimer(context: BrowserContext): Promise<void> {
  await context.addInitScript((key) => {
    try {
      window.localStorage.setItem(key, 'accepted');
    } catch {
      // ignore storage restriction
    }
  }, DISCLAIMER_STORAGE_KEY);
}

/** 打开应用并等待真实服务端就绪与首页首屏渲染完成（零固定延时） */
export async function waitForAppReady(page: Page, targetUrl = '/'): Promise<void> {
  await acceptDisclaimer(page.context());
  await page.goto(targetUrl);
  const main = page.locator(SELECTORS.activeMain).first();
  await expect(main).toBeVisible();
  if (isMobileViewport(page)) {
    await expect(page.locator(SELECTORS.mobileBottomNav)).toBeVisible();
  } else {
    await expect(page.locator(SELECTORS.topbarNav)).toBeVisible();
  }
  await expect(
    main.getByText(/推荐|我关注的贴吧|我管理的吧|常逛的吧|欢迎来到贴吧 Prime|从添加一个贴吧开始|登录后查看/).first(),
  ).toBeVisible();
}

/** 返回主导航容器（桌面为统一 56px 顶栏 topbar-nav，移动为底部「主导航」） */
export function primaryNav(page: Page): Locator {
  return isMobileViewport(page)
    ? page.locator(SELECTORS.mobileBottomNav)
    : page.locator(SELECTORS.topbarNav);
}

/** 打开桌面侧栏悬浮抽屉（若已打开/已固定则直接返回） */
export async function openSidebarDrawer(page: Page): Promise<Locator> {
  const sidebar = page.locator(SELECTORS.sidebar);
  const state = await sidebar.getAttribute('data-sidebar-state');
  if (state !== 'open') {
    await page.locator(SELECTORS.sidebarToggle).click();
  }
  await expect(sidebar).toHaveAttribute('data-sidebar-state', 'open');
  await expect(sidebar).toBeVisible();
  return sidebar;
}

/** 关闭桌面侧栏悬浮抽屉 */
export async function closeSidebarDrawer(page: Page, method: 'backdrop' | 'escape' | 'toggle' = 'backdrop'): Promise<void> {
  const sidebar = page.locator(SELECTORS.sidebar);
  const mode = await sidebar.getAttribute('data-sidebar-mode');
  if (mode === 'hidden') return;
  if (method === 'escape') {
    await page.keyboard.press('Escape');
  } else if (method === 'toggle') {
    await page.locator(SELECTORS.sidebarToggle).click();
  } else {
    const backdrop = page.locator(SELECTORS.sidebarBackdrop);
    if (await backdrop.isVisible()) {
      await backdrop.click();
    } else {
      await page.locator(SELECTORS.sidebarToggle).click();
    }
  }
  await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');
}

/** 切换到指定主页面并等待对应 main 区域可见（Round 4 隐藏侧栏态下 100% 经由统一顶栏/下拉菜单直达） */
export async function navigateToPage(page: Page, pageKey: PrimaryPageKey): Promise<Locator> {
  const def = PRIMARY_PAGES.find((p) => p.key === pageKey);
  const fallbackLabels: Partial<Record<PrimaryPageKey, { label: string; mainAriaLabel: string }>> = {
    forums: { label: '进吧', mainAriaLabel: '进吧' },
    mine: { label: '我的', mainAriaLabel: '我的' },
  };
  const resolvedDef = def ?? fallbackLabels[pageKey];
  if (!resolvedDef) throw new Error(`Unknown page key: ${pageKey}`);

  const nav = primaryNav(page);
  if (isMobileViewport(page)) {
    // 若当前停留在隐藏底栏的子页面（如搜索/帖子/设置/吧务工作台），先逐级返回直到移动底栏重新出现
    for (let step = 0; step < 4 && !(await nav.isVisible().catch(() => false)); step += 1) {
      const backBtn = page
        .locator('header:visible button[aria-label*="返回"], main:not(.hidden) button[aria-label*="返回"], button[data-testid="settings-mobile-back"]:visible')
        .first();
      if (!(await backBtn.isVisible().catch(() => false))) break;
      await backBtn.click().catch(() => {});
      await page.waitForTimeout(180);
    }
    if (pageKey === 'inbox' || pageKey === 'rules' || pageKey === 'batch' || pageKey === 'settings') {
      await nav.getByTestId('nav-item-mine').first().click();
      const mineMain = page.locator('main[aria-label="我的"]');
      await expect(mineMain).toBeVisible();
      if (pageKey === 'settings') {
        await mineMain.getByTestId('mine-open-settings').click();
      } else {
        // 手机端吧务能力统一收在「我的 → 吧务工作台」
        await mineMain.getByTestId('mine-open-modhub').click();
        const hub = page.locator('main[aria-label="吧务工作台"]');
        await expect(hub).toBeVisible();
        const entry = {
          inbox: /待审箱|巡检待审/,
          rules: /自动巡检与吧规|吧规与判定规则/,
          batch: /批量封禁与循封/,
        }[pageKey];
        await hub.getByRole('button', { name: entry }).first().click();
      }
    } else {
      await nav.getByTestId(`nav-item-${pageKey}`).first().click();
    }
  } else if (pageKey === 'home' || pageKey === 'messages') {
    await nav.getByTestId(`nav-item-${pageKey}`).first().click();
  } else if (pageKey === 'forums') {
    await nav.getByTestId('nav-item-home').first().click();
    await page.getByTestId('home-tab-forums').first().click();
  } else if (pageKey === 'mine') {
    const accountBtn = page.locator(SELECTORS.accountMenuBtn);
    await expect(accountBtn).toBeVisible();
    await accountBtn.click();
    const menu = page.locator('[role="menu"]').first();
    await expect(menu).toBeVisible();
    await menu.getByRole('menuitem', { name: /设置/ }).first().click();
  } else if (pageKey === 'inbox' || pageKey === 'rules' || pageKey === 'batch') {
    const modBtn = page.locator(SELECTORS.topbarModMenuBtn);
    await expect(modBtn).toBeVisible();
    await modBtn.click();
    const menu = page.locator('[role="menu"]').first();
    await expect(menu).toBeVisible();
    await menu.getByRole('menuitem', { name: new RegExp(resolvedDef.label) }).first().click();
  } else if (pageKey === 'settings') {
    const directSettingsBtn = nav.getByTestId('nav-item-settings');
    if ((await directSettingsBtn.count()) > 0 && (await directSettingsBtn.first().isVisible())) {
      await directSettingsBtn.first().click();
    } else {
      const accountBtn = page.locator(SELECTORS.accountMenuBtn);
      await expect(accountBtn).toBeVisible();
      await accountBtn.click();
      const menu = page.locator('[role="menu"]').first();
      await expect(menu).toBeVisible();
      await menu.getByRole('menuitem', { name: /设置/ }).first().click();
    }
  }

  if (pageKey === 'home' || (!isMobileViewport(page) && pageKey === 'forums')) {
    const main = page.locator(SELECTORS.activeMain).first();
    await expect(main).toBeVisible();
    return main;
  }
  const fallbackAriaLabels: Partial<Record<PrimaryPageKey, string>> = {
    forums: '进吧',
    mine: '我的',
  };
  const main = page.locator(`main[aria-label="${def?.mainAriaLabel ?? fallbackAriaLabels[pageKey] ?? pageKey}"]`);
  await expect(main).toBeVisible();
  return main;
}

/** 在逛贴首页点击进入指定贴吧（默认「城市漫游吧」），会自动切换到「进吧」视图 */
export async function openForum(page: Page, forumName = FIXTURE_FORUM_NAME): Promise<Locator> {
  const forumTitle = forumName.endsWith('吧') ? forumName : `${forumName}吧`;
  if (isMobileViewport(page)) {
    const forumsNav = page.locator(SELECTORS.mobileBottomNav).getByTestId('nav-item-forums');
    if (await forumsNav.isVisible().catch(() => false)) {
      await forumsNav.click();
      await expect(page.locator(SELECTORS.homeFrequentForums).first()).toBeVisible();
    }
  } else {
    const forumsTab = page.getByTestId('home-tab-forums').first();
    if (await forumsTab.isVisible().catch(() => false)) {
      await forumsTab.click();
      await expect(page.locator(SELECTORS.homeFrequentForums).first()).toBeVisible();
    }
  }
  const main = page.locator(SELECTORS.activeMain).first();
  await main.getByRole('button', { name: new RegExp(forumName) }).first().click();
  const forumMain = page.locator(`main[aria-label="${forumTitle}"]`);
  await expect(forumMain).toBeVisible();
  await expect(forumMain.locator('article').first()).toBeVisible();
  return forumMain;
}

/** 在当前贴吧打开帖子详情（默认优先匹配含 fixture 数据的夜景帖，否则点第一条） */
export async function openThread(
  page: Page,
  titleHint: string = FIXTURE_THREAD_TITLE,
): Promise<Locator> {
  const forumMain = page.locator(SELECTORS.activeMain).first();
  const target = forumMain.locator('article h3 [role="button"]', { hasText: titleHint });
  const chosen = (await target.count()) > 0
    ? target.first()
    : forumMain.locator('article h3 [role="button"]').first();
  await expect(chosen).toBeVisible();
  await chosen.click();

  const threadMain = page.locator(SELECTORS.activeMain).first();
  await expect(threadMain.locator('article[data-pid]').first()).toBeVisible();
  return threadMain;
}

/** 打开帖子页顶栏右上角「···」菜单，返回菜单本体 */
export async function openThreadMoreMenu(page: Page): Promise<Locator> {
  const threadMain = page.locator(SELECTORS.activeMain).first();
  await threadMain.getByRole('button', { name: '更多操作', exact: true }).first().click();
  const menu = page.locator('[role="menu"]').first();
  await expect(menu).toBeVisible();
  return menu;
}

/** 帖子页的次要工具（帖内搜索 / 阅读设置 / 离线存档 / 清理水贴）统一从「···」菜单进入 */
export async function pickThreadMenuItem(page: Page, name: string | RegExp): Promise<void> {
  const menu = await openThreadMoreMenu(page);
  await menu.getByRole('menuitem', { name }).first().click();
}

/** 通过快捷键打开「万能直达」搜索框 */
export async function openPalette(page: Page): Promise<Locator> {
  await page.keyboard.press('Control+k');
  const dialog = page.locator(SELECTORS.paletteDialog);
  await expect(dialog).toBeVisible();
  await expect(page.locator(SELECTORS.paletteInput)).toBeFocused();
  return dialog;
}

/** 通过 Escape 关闭「万能直达」搜索框 */
export async function closePalette(page: Page): Promise<void> {
  const dialog = page.locator(SELECTORS.paletteDialog);
  if (await dialog.isVisible()) {
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  }
}

/** 通过页面可见入口打开全局 AI 助手抽屉（桌面 Topbar / 移动顶栏），不可见时回退到 Ctrl+J 快捷键 */
export async function openAssistant(page: Page): Promise<Locator> {
  const drawer = page.locator(SELECTORS.assistantDrawer);
  if (await drawer.isVisible().catch(() => false)) {
    return drawer;
  }
  const mobileBtn = page.getByRole('button', { name: '打开助手' }).first();
  const desktopBtn = page.getByRole('button', { name: 'AI 助手' }).first();
  if (isMobileViewport(page) && (await mobileBtn.isVisible().catch(() => false))) {
    await mobileBtn.click();
  } else if (await desktopBtn.isVisible().catch(() => false)) {
    await desktopBtn.click();
  } else if (await mobileBtn.isVisible().catch(() => false)) {
    await mobileBtn.click();
  } else {
    await page.keyboard.press('Control+j');
  }
  await expect(drawer).toBeVisible();
  return drawer;
}

/** 通过关闭按钮或 Escape 关闭全局 AI 助手抽屉 */
export async function closeAssistant(page: Page, method: 'escape' | 'button' = 'escape'): Promise<void> {
  const drawer = page.locator(SELECTORS.assistantDrawer);
  if (!(await drawer.isVisible())) return;
  if (method === 'button') {
    await drawer.getByRole('button', { name: /^(关闭助手|关闭)$/ }).first().click();
  } else {
    await page.keyboard.press('Escape');
  }
  await expect(drawer).toBeHidden();
}

/** 通过「万能直达」搜索用户并打开其个人档案抽屉 */
export async function openProfileBySearch(
  page: Page,
  query = FIXTURE_USER_NAME,
): Promise<Locator> {
  const palette = await openPalette(page);
  await page.locator(SELECTORS.paletteInput).fill(query);
  const userOption = palette
    .getByRole('option', { name: new RegExp(query) })
    .filter({ hasText: '档案' })
    .first();
  await expect(userOption).toBeVisible();
  await userOption.click();

  const drawer = page.locator(SELECTORS.profileDrawer);
  await expect(drawer).toBeVisible();
  await expect(drawer.getByRole('heading', { level: 3 }).first()).toBeVisible();
  return drawer;
}

/** 等待个人档案中「历史分析 / 足迹与分布」的数据与 SVG 图表加载完成 */
export async function waitForDossierReady(drawer: Locator): Promise<void> {
  const analysisTab = drawer
    .getByRole('radiogroup', { name: '用户档案页签' })
    .getByRole('radio', { name: /历史分析|成分/ });
  if (await analysisTab.isVisible().catch(() => false)) {
    const checked = await analysisTab.getAttribute('aria-checked');
    if (checked !== 'true') {
      await analysisTab.click();
    }
  }
  await expect(drawer.getByText('贴吧分布')).toBeVisible();
  await expect(drawer.getByText('足迹时间轴')).toBeVisible();
}

/** 关闭个人档案抽屉 */
export async function closeProfile(page: Page, method: 'escape' | 'button' = 'escape'): Promise<void> {
  const drawer = page.locator(SELECTORS.profileDrawer);
  if (!(await drawer.isVisible())) return;
  if (method === 'button') {
    await drawer.getByRole('button', { name: '关闭档案' }).click();
  } else {
    await page.keyboard.press('Escape');
  }
  await expect(drawer).toBeHidden();
}

export type SettingsSectionLabel =
  | '账号'
  | '账号管理'
  | '模型'
  | 'AI 助手'
  | 'AI 助手与模型'
  | '提醒'
  | '消息提醒'
  | '外观与连接'
  | '操作记录';

const SETTINGS_SECTION_MAP: Record<
  SettingsSectionLabel,
  { canonical: string; subAnchor?: string }
> = {
  账号: { canonical: '账号管理' },
  账号管理: { canonical: '账号管理' },
  模型: { canonical: 'AI 助手与模型', subAnchor: '模型服务' },
  'AI 助手': { canonical: 'AI 助手与模型', subAnchor: '助手权限' },
  'AI 助手与模型': { canonical: 'AI 助手与模型' },
  提醒: { canonical: '消息提醒' },
  消息提醒: { canonical: '消息提醒' },
  外观与连接: { canonical: '外观与连接' },
  操作记录: { canonical: '操作记录' },
};

/** 打开设置中心指定分类（兼容旧标签「账号 / 模型 / AI 助手 / 提醒」与新统一标签） */
export async function openSettingsSection(
  page: Page,
  sectionLabel: SettingsSectionLabel,
): Promise<Locator> {
  const main = await navigateToPage(page, 'settings');
  const mapped = SETTINGS_SECTION_MAP[sectionLabel];
  const matcher = new RegExp(
    mapped.canonical === sectionLabel ? mapped.canonical : `${mapped.canonical}|${sectionLabel}`,
  );
  if (isMobileViewport(page)) {
    // 手机端设置是单层清单：若停在某个子页面，先返回清单
    const back = main.getByTestId('settings-mobile-back');
    if (await back.isVisible()) await back.click();
    await main.getByRole('button', { name: matcher }).first().click();
  } else {
    await main.getByRole('navigation', { name: '设置分类' }).getByRole('button', { name: matcher }).first().click();
  }
  if (mapped.subAnchor) {
    const anchorBtn = main.getByRole('button', { name: mapped.subAnchor, exact: true }).first();
    if (await anchorBtn.isVisible().catch(() => false)) {
      await anchorBtn.click();
    }
  }
  return main;
}

/** 在测试中确保抽屉全部关闭，避免影响后续步骤 */
export async function closeAnyDrawer(page: Page): Promise<void> {
  await closePalette(page);
  await closeProfile(page, 'button');
  await closeAssistant(page, 'button');
}
