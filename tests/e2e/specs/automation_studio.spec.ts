import { type Page } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  FIXTURE_FORUM_NAME,
  navigateToPage,
  openForum,
  waitForAppReady,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const R3_SHOTS_DIR = path.resolve(__dirname, '../artifacts/screenshots/round3');

async function snapR3(page: Page, filename: string, label: string): Promise<void> {
  await auditDomHealth(page, `round3:${label}`, { strictExternalImages: false });
  fs.mkdirSync(R3_SHOTS_DIR, { recursive: true });
  await page.screenshot({
    path: path.join(R3_SHOTS_DIR, filename),
    fullPage: false,
    animations: 'disabled',
  });
}

test.describe('Round 3 规则工坊与防误操作护栏（Q1 / Q4 / E-06 / 清洗分组）', () => {
  test('Q1: 从贴吧更多菜单「用规则验一下」→ 核验清洗差异与结论 → 「判错了，教它记住」保存放行例外', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    // 优先挑选最可能触发规则或第一条帖子的「更多操作」菜单
    const adRow = forumMain.locator('article').filter({ hasText: /薇|兼职|加|领|代刷|广告/ }).first();
    const targetRow = (await adRow.count()) > 0 ? adRow : forumMain.locator('article').first();
    const moreBtn = targetRow.getByRole('button', { name: '更多操作' }).first();
    await expect(moreBtn).toBeVisible();
    await moreBtn.click();

    const inspectMenuItem = page.getByRole('menuitem', { name: '用规则验一下' });
    await expect(inspectMenuItem).toBeVisible();
    const inspectPromise = page.waitForResponse(
      (res) => res.url().includes('/api/rules/inspect-item') && res.request().method() === 'POST',
    );
    await inspectMenuItem.click();
    const inspectRes = await inspectPromise;
    expect(inspectRes.status(), '规则核验接口应返回 2xx').toBeLessThan(300);

    const modal = page.getByTestId('inspect-item-modal');
    await expect(modal).toBeVisible();
    const dialog = page.locator('dialog').filter({ has: modal }).first();
    // 等待核验结论展示（不依赖具体阈值文案，断言结构化状态与操作按钮）
    await expect(dialog.getByRole('button', { name: '完成' })).toBeVisible();
    // R3-UX-02: 核验弹窗必须显示自然中文「主题帖 / 楼层回复 / 楼中楼」，不得泄漏类型枚举
    const modalText = await modal.innerText();
    expect(modalText).toMatch(/主题帖|楼层回复|楼中楼/);
    expect(modalText).not.toMatch(/类型：\s*(thread|post|comment)\b/);
    await snapR3(page, 'R3-01-inspect-modal.png', 'R3-01-inspect-modal');

    // R3P-07: 点击「判错了，教它记住」→ 先展开可编辑确认表单 → 点确认后才写入放行例外词条
    const teachBtn = dialog.getByTestId('inspect-teach-btn');
    if (await teachBtn.isVisible()) {
      await teachBtn.click();
      const teachForm = dialog.getByTestId('inspect-teach-form');
      await expect(teachForm).toBeVisible();
      const confirmBtn = teachForm.getByTestId('inspect-teach-confirm-btn');
      await expect(confirmBtn).toBeVisible();
      const saveLorePromise = page.waitForResponse(
        (res) => res.url().includes('/api/rules/lore') && res.request().method() === 'POST',
      );
      await confirmBtn.click();
      const saveLoreRes = await saveLorePromise;
      expect(saveLoreRes.status(), '保存放行例外词条应返回 2xx').toBeLessThan(300);
      await expect(teachBtn).toContainText('已教它记住');
    }

    await dialog.getByRole('button', { name: '完成' }).click();
    await expect(modal).toBeHidden();
    health.assertClean('automation_studio:q1_inspect_and_teach');
  });

  test('Q4: 规则与巡检 → 「从场景模板创建」展示 6 套双群体模板并可成功应用', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const rulesMain = await navigateToPage(page, 'rules');
    const openTplBtn = rulesMain.getByTestId('open-templates-btn');
    await expect(openTplBtn).toBeVisible();
    await openTplBtn.click();

    const modal = page.getByTestId('templates-modal');
    await expect(modal).toBeVisible();
    await expect(modal.getByText('逛吧清净（普通吧友）')).toBeVisible();
    await expect(modal.getByText('贴吧护航（吧务巡检）')).toBeVisible();

    const templateCards = modal.locator('article');
    await expect(templateCards).toHaveCount(6);
    await snapR3(page, 'R3-02-templates-modal.png', 'R3-02-templates-modal');

    // 应用第一套模板，确认调用保存接口并关闭弹窗
    const savePresetPromise = page.waitForResponse(
      (res) => res.url().includes('/api/rules/presets') && res.request().method() === 'POST',
    );
    await modal.locator('[data-testid^="apply-template-"]').first().click();
    const saveRes = await savePresetPromise;
    expect(saveRes.status(), '应用模板保存方案应返回 2xx').toBeLessThan(300);
    await expect(modal).toBeHidden({ timeout: 10_000 });
    await expect(page.getByText(/已创建/).first()).toBeVisible();

    health.assertClean('automation_studio:q4_templates');
  });

  test('E-06: 关闭自动巡检「演练模式」必须经过二次应用内确认弹窗', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const rulesMain = await navigateToPage(page, 'rules');
    // 切换至「自动巡检」作用域
    const scopeGroup = rulesMain.getByRole('radiogroup').first();
    const patrolRadio = scopeGroup.getByRole('radio', { name: /自动巡检/ });
    if (await patrolRadio.isVisible()) {
      await patrolRadio.click();
    }

    const dryRunSwitch = rulesMain.getByRole('switch', { name: '演练模式' }).first();
    await expect(dryRunSwitch).toBeVisible();

    // 若当前样本方案默认关闭演练模式，先打开它以测试从 true -> false 的护栏弹窗
    if ((await dryRunSwitch.getAttribute('aria-checked')) !== 'true') {
      await dryRunSwitch.click();
      await expect(dryRunSwitch).toHaveAttribute('aria-checked', 'true');
    }

    // 第一次尝试关闭 -> 必须弹出应用内二次确认 <dialog>
    await dryRunSwitch.click();
    const confirmDialog = page.locator('dialog').filter({ hasText: '确认关闭演练模式' }).first();
    await expect(confirmDialog).toBeVisible();
    await snapR3(page, 'R3-03-dryrun-confirm.png', 'R3-03-dryrun-confirm');

    // 点取消 -> 开关仍必须保持开启（true）
    await confirmDialog.getByRole('button', { name: '取消' }).click();
    await expect(confirmDialog).toBeHidden();
    await expect(dryRunSwitch).toHaveAttribute('aria-checked', 'true');

    // 再次尝试关闭并明确确认 -> 开关才真正切换为 false
    await dryRunSwitch.click();
    await expect(confirmDialog).toBeVisible();
    await confirmDialog.getByRole('button', { name: '确认关闭并启用自动处置' }).click();
    await expect(confirmDialog).toBeHidden();
    await expect(dryRunSwitch).toHaveAttribute('aria-checked', 'false');

    // 恢复为演练模式避免污染其它测试状态
    await dryRunSwitch.click();
    await expect(dryRunSwitch).toHaveAttribute('aria-checked', 'true');

    health.assertClean('automation_studio:e06_dry_run_guard');
  });

  test('R3-04: 规则工坊「文本清洗」内置字符还原组默认折叠呈现并支持展开', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const rulesMain = await navigateToPage(page, 'rules');
    await rulesMain.getByRole('tab', { name: /清洗/ }).click();

    const expandBtns = rulesMain.locator('button[aria-expanded]:visible');
    await expect(expandBtns.first()).toBeVisible();
    await expect(expandBtns.first()).toHaveAttribute('aria-expanded', 'false');
    await snapR3(page, 'R3-04-cleaners-grouped.png', 'R3-04-cleaners-grouped');

    // 展开确认子项呈现正常
    await expandBtns.first().click();
    await expect(expandBtns.first()).toHaveAttribute('aria-expanded', 'true');
    await auditDomHealth(page, 'round3:cleaners-expanded');

    health.assertClean('automation_studio:r3_cleaners_grouped');
  });
});
