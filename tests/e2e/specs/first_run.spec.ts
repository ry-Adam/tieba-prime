import { expect, test } from '@playwright/test';
import { DISCLAIMER_STORAGE_KEY, SELECTORS, startFreshServer, type FreshServerHandle } from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

// 刻意使用原生 `test`：这里要的是没有任何同意记录的干净上下文
test.describe('首次启动「使用须知」', () => {
  let server: FreshServerHandle;

  test.beforeAll(async () => {
    server = await startFreshServer();
  });

  test.afterAll(async () => {
    await server?.stop();
  });

  test('弹出使用须知 → 同意后进入主界面 → 刷新不再弹 → 设置页可只读重看', async ({ page }) => {
    const health = attachHealthTracker(page);
    await page.goto(server.url);

    const modal = page.getByTestId('first-run-disclaimer-modal');
    await expect(modal).toBeVisible();
    await expect(modal).toContainText('使用须知与免责声明');
    await auditDomHealth(page, 'first-run:disclaimer');

    // 首次须知不能被 Esc 绕过，也没有关闭按钮
    await page.keyboard.press('Escape');
    await expect(modal).toBeVisible();
    await expect(modal.getByRole('button', { name: '关闭' })).toHaveCount(0);

    await page.getByTestId('first-run-disclaimer-accept').click();
    await expect(modal).toBeHidden();
    await expect(page.locator(SELECTORS.homeRecommendFeed)).toBeVisible();
    expect(await page.evaluate((key) => localStorage.getItem(key), DISCLAIMER_STORAGE_KEY)).toBe('accepted');

    await page.reload();
    await expect(page.locator(SELECTORS.homeRecommendFeed)).toBeVisible();
    await expect(modal).toHaveCount(0);

    await page.locator(SELECTORS.accountMenuBtn).click();
    await page.locator('[role="menu"]').first().getByRole('menuitem', { name: '设置', exact: true }).click();
    await page.getByTestId('settings-disclaimer-btn').click();
    await expect(modal).toBeVisible();
    await expect(page.getByTestId('first-run-disclaimer-accept')).toHaveCount(0);
    await page.getByTestId('disclaimer-readonly-close').click();
    await expect(modal).toBeHidden();

    health.assertClean('first-run:disclaimer');
  });
});
