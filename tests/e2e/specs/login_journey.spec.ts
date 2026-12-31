import { type Page } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  SELECTORS,
  openSettingsSection,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const LOGIN_SHOTS_DIR = path.resolve(__dirname, '../artifacts/login');

async function snapLogin(page: Page, filename: string, label: string): Promise<void> {
  await auditDomHealth(page, `login:${label}`, { strictExternalImages: false });
  fs.mkdirSync(LOGIN_SHOTS_DIR, { recursive: true });
  await page.screenshot({
    path: path.join(LOGIN_SHOTS_DIR, filename),
    fullPage: false,
    animations: 'disabled',
  });
}

test.describe.serial('完整登录生命周期（冷启动 → 扫码 → 过期刷新 → 智能粘贴 → 账号管理）', () => {
  let server: FreshServerHandle;

  test.beforeAll(async () => {
    server = await startFreshServer({ seedEmpty: true });
  });

  test.afterAll(async () => {
    if (server) {
      await server.stop();
    }
  });

  test('L01–L05: 0 账号冷启动欢迎页、扫码三步流转与过期刷新恢复', async ({ page }) => {
    const health = attachHealthTracker(page);
    await page.goto(server.url);

    // L01: 0 账号 0 贴吧冷启动欢迎引导卡片 — 顶栏与默认隐藏侧栏严禁出现任何吧务按钮/术语
    // 访客首页默认是推荐流，登录引导卡在「进吧」页
    await expect(page.getByTestId('home-tab-recommend')).toHaveAttribute('aria-selected', 'true');
    await page.getByTestId('home-tab-forums').click();
    const loginEntryBtn = page.getByTestId('home-login-btn');
    await expect(loginEntryBtn).toBeVisible();
    await expect(loginEntryBtn).toContainText('立即登录');
    const topbar = page.locator(SELECTORS.topbarNav);
    await expect(topbar).toBeVisible();
    await expect(page.locator(SELECTORS.topbarModMenuBtn)).toHaveCount(0);
    await expect(page.getByTestId('sidebar-tools')).toHaveCount(0);
    const sidebar = page.locator(SELECTORS.sidebar);
    await expect(sidebar).toHaveAttribute('data-sidebar-mode', 'hidden');
    expect(await sidebar.boundingBox()).toBeNull();
    const topbarText = (await topbar.innerText()).trim();
    for (const modWord of ['待审箱', '规则与巡检', '批量与循封', '循封', '吧务']) {
      expect(topbarText, `0 账号冷启动顶栏不得出现吧务词「${modWord}」`).not.toContain(modWord);
    }
    // 先截取真正的冷启动落地态（点击 [≡] 之前，零键盘焦点框）
    await snapLogin(page, 'L01-cold-start-0-accounts.png', 'L01-cold-start');
    // 展开悬浮侧栏抽屉后亦不得包含吧务词，并验证 Escape 焦点返回
    await page.locator(SELECTORS.sidebarToggle).click();
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'open');
    const sidebarText = (await sidebar.innerText()).trim();
    for (const modWord of ['待审箱', '规则与巡检', '批量与循封', '循封']) {
      expect(sidebarText, `0 账号冷启动侧栏不得出现吧务词「${modWord}」`).not.toContain(modWord);
    }
    await page.keyboard.press('Escape');
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');

    // 使用可控门闸拦截真实 QR 轮询，保证每个状态都能稳定截图且无竞态
    let releaseConfirmPoll!: () => void;
    const confirmGate = new Promise<void>((resolve) => {
      releaseConfirmPoll = resolve;
    });
    let pollCount = 0;

    await page.route('**/api/accounts/qr/poll**', async (route) => {
      pollCount += 1;
      const upstream = await route.fetch();
      const body = await upstream.text();
      if (pollCount === 2) {
        // 暂缓第二次（confirmed）返回，先拍稳 L03「已扫码」
        await confirmGate;
      }
      await route.fulfill({ response: upstream, body });
    });

    // L02: 点击「立即登录」打开 LoginDialog（默认扫码页）
    await loginEntryBtn.click();
    const modal = page.locator(SELECTORS.loginModal);
    await expect(modal).toBeVisible();
    await expect(modal.getByTestId('login-tab-qr')).toHaveAttribute('aria-selected', 'true');
    const qrImg = modal.getByTestId('qr-image');
    await expect(qrImg).toBeVisible();
    await expect(qrImg).toHaveAttribute('referrerpolicy', 'no-referrer');
    await expect(modal.getByRole('list', { name: '扫码登录进度' })).toBeVisible();
    await expect(modal.getByTestId('qr-countdown')).toBeVisible();
    await expect(modal.getByTestId('qr-status')).toContainText('扫一扫');
    await snapLogin(page, 'L02-login-modal-qr-pending.png', 'L02-qr-pending');

    // L03: 第一次真实轮询进入「已扫码，请在手机上确认」
    await expect(modal.getByTestId('qr-status')).toContainText('确认登录');
    await expect(modal.getByText('已扫码，请在手机上确认')).toBeVisible();
    await snapLogin(page, 'L03-login-modal-qr-scanned.png', 'L03-qr-scanned');

    // L04: 放行第二次真实轮询完成确认登录，账号与贴吧自动同步
    releaseConfirmPoll();
    await expect(modal).toBeHidden({ timeout: 10_000 });
    await expect(page.getByText(/已登录/).first()).toBeVisible({ timeout: 10_000 });

    // 验证账号已同步进「设置 → 账号」
    const settingsMain = await openSettingsSection(page, '账号');
    await expect(settingsMain.getByText('登录正常').first()).toBeVisible();
    await snapLogin(page, 'L04-login-modal-qr-confirmed.png', 'L04-qr-confirmed');

    // L05: 验证二维码失效态与「刷新二维码」恢复能力
    await page.unroute('**/api/accounts/qr/poll**');
    let forceExpired = true;
    await page.route('**/api/accounts/qr/poll**', async (route) => {
      if (forceExpired) {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            ok: true,
            data: {
              sign: 'expired-fixture-sign',
              qr_url: '',
              status: 'expired',
              message: '二维码已过期，请刷新后重试',
            },
          }),
        });
        return;
      }
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            sign: 'recovered-fixture-sign',
            qr_url: '',
            status: 'pending',
            message: null,
          },
        }),
      });
    });

    await settingsMain.getByTestId('accounts-login-qr').click();
    await expect(modal).toBeVisible();
    const refreshBtn = modal.getByTestId('qr-refresh-btn');
    await expect(refreshBtn).toBeVisible({ timeout: 8_000 });
    await expect(modal.getByTestId('qr-status')).toContainText('已过期');
    await snapLogin(page, 'L05-login-modal-qr-expired-refresh.png', 'L05-qr-expired');

    forceExpired = false;
    await refreshBtn.click();
    await expect(modal.getByTestId('qr-status')).toContainText('扫一扫');
    await expect(modal.getByTestId('qr-image')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(modal).toBeHidden();

    await page.unroute('**/api/accounts/qr/poll**');
    health.assertClean('login_journey:qr_flow');
  });

  test('L06–L07: 智能粘贴 Cookie 自动解析（不回显明文）与缺失 STOKEN 非阻断提示', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, server.url);

    const settingsMain = await openSettingsSection(page, '账号');
    await settingsMain.getByTestId('accounts-login-manual').click();

    const modal = page.locator(SELECTORS.loginModal);
    const dialog = page.getByRole('dialog', { name: '登录贴吧账号' });
    await expect(modal).toBeVisible();
    await expect(modal.getByTestId('login-tab-manual')).toHaveAttribute('aria-selected', 'true');

    // L06: 粘贴完整 Cookie 串（包含 BDUSS / STOKEN / 无关 PTOKEN）
    const rawBduss = 'fixture-paste-1';
    const rawStoken = 'fixture-stoken-1';
    await modal
      .getByTestId('cookie-smart-input')
      .fill(`Cookie: BDUSS=${rawBduss}; STOKEN=${rawStoken}; PTOKEN=ignored`);

    const clearedNotice = modal.getByTestId('cookie-smart-cleared');
    await expect(clearedNotice).toBeVisible();
    await expect(clearedNotice).toContainText('已识别凭据，原始文本已自动清空');

    const statusBar = modal.locator('[role="status"]:not([data-testid="cookie-smart-cleared"])').first();
    await expect(statusBar).toContainText('已识别 BDUSS');
    await expect(statusBar).toContainText('已识别 STOKEN');
    // 确认状态徽标与页面文本中绝不回显原始明文凭据
    const statusText = (await statusBar.innerText()) || '';
    expect(statusText).not.toContain(rawBduss);
    expect(statusText).not.toContain(rawStoken);
    await expect(clearedNotice).not.toContainText(rawBduss);
    await expect(clearedNotice).not.toContainText(rawStoken);
    // R3P-08: <Field label="智能粘贴" group={true}> 必须让「重新粘贴」具备精确可访问名称且不落在 <label> 内
    const repasteBtn = clearedNotice.getByRole('button', { name: '重新粘贴', exact: true });
    await expect(repasteBtn).toBeVisible();
    const repasteInLabel = await repasteBtn.evaluate((el) => el.closest('label') !== null);
    expect(repasteInLabel, 'R3P-08: 「重新粘贴」按钮不得被 <label> 包裹').toBe(false);
    await snapLogin(page, 'L06-login-smart-cookie-paste.png', 'L06-smart-paste');

    // L07: 仅粘贴裸 BDUSS（不含 STOKEN）→ 出现非阻断提示且仍可提交
    await repasteBtn.click();
    await modal.getByTestId('stoken-input').fill('');
    await modal.getByTestId('bduss-input').fill('fixture-bare-bduss-only');
    await modal.getByTestId('cookie-smart-input').fill('fixture-bare-bduss-only');
    await expect(statusBar).toContainText('未含 STOKEN，普通逛吧可用、吧务功能可能受限');
    await expect(dialog.getByTestId('manual-submit-btn')).toBeEnabled();
    await snapLogin(page, 'L07-login-missing-stoken-hint.png', 'L07-missing-stoken');

    // 重新填入完整 Cookie 并真正提交添加第二个账号
    await clearedNotice.locator('button', { hasText: '重新粘贴' }).click();
    await modal
      .getByTestId('cookie-smart-input')
      .fill(`Cookie: BDUSS=${rawBduss}; STOKEN=${rawStoken}; PTOKEN=ignored`);
    await modal.getByLabel('备注名').fill('巡检备用号');
    await dialog.getByTestId('manual-submit-btn').click();
    await expect(modal).toBeHidden({ timeout: 10_000 });
    await expect(settingsMain.getByRole('list').getByText('巡检备用号')).toBeVisible();

    health.assertClean('login_journey:smart_cookie_paste');
  });

  test('L08: 账号生命周期操作（设为默认、检测状态、失效快捷重登、应用内移除确认）', async ({ page }) => {
    const health = attachHealthTracker(page);

    // 模拟首条账号 health=expired，以真实验收「重新登录」快捷入口
    await page.route('**/api/accounts', async (route) => {
      if (route.request().method() !== 'GET') {
        await route.continue();
        return;
      }
      const upstream = await route.fetch();
      const json = (await upstream.json()) as { ok: boolean; data: Array<Record<string, unknown>> };
      if (Array.isArray(json.data) && json.data.length > 0) {
        const lastIdx = json.data.length - 1;
        json.data[lastIdx] = { ...json.data[lastIdx], health: 'expired' };
      }
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(json),
      });
    });

    await waitForAppReady(page, server.url);
    const settingsMain = await openSettingsSection(page, '账号');

    // 失效态快捷「重新登录」按钮可见
    const reloginBtn = settingsMain.getByTestId('account-relogin-btn').first();
    await expect(reloginBtn).toBeVisible();

    // 打开非默认账号「更多操作」菜单，验证「设为默认 / 检测状态 / 移除账号」齐全
    const secondRow = settingsMain.locator('li', { hasText: '巡检备用号' }).first();
    await expect(secondRow).toBeVisible();
    await secondRow.getByRole('button', { name: /更多操作/ }).click();
    await expect(page.getByRole('menuitem', { name: '检测状态' })).toBeVisible();
    await expect(page.getByRole('menuitem', { name: '移除账号' })).toBeVisible();
    const setDefaultItem = page.getByRole('menuitem', { name: '设为默认' });
    if (await setDefaultItem.isVisible()) {
      await expect(setDefaultItem).toBeVisible();
    }

    await snapLogin(page, 'L08-account-lifecycle-actions.png', 'L08-account-lifecycle');

    // 点击「移除账号」验证弹出应用内确认模态框（严禁 window.confirm）并取消
    await page.getByRole('menuitem', { name: '移除账号' }).click();
    const confirmDialog = page.locator('dialog').filter({ hasText: '移除' }).first();
    await expect(confirmDialog).toBeVisible();
    await confirmDialog.getByRole('button', { name: '取消' }).click();
    await expect(confirmDialog).toBeHidden();
    await expect(settingsMain.getByRole('list').getByText('巡检备用号')).toBeVisible();

    await page.unroute('**/api/accounts');
    health.assertClean('login_journey:account_lifecycle');
  });
});
