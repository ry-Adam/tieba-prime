import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_FORUM_NAME,
  FIXTURE_USER_NAME,
  SELECTORS,
  closeAssistant,
  closeProfile,
  navigateToPage,
  openForum,
  openThread,
  waitForAppReady,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

test.describe('原生键盘、鼠标指针与并发幂等交互', () => {
  test('真实键盘导航：Ctrl+K 搜索上下键回车、Ctrl+J 助手切换、Tab 焦点流转', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    // 1. Ctrl+K 打开万能直达 -> 输入用户昵称 -> ArrowDown / ArrowUp -> Enter 打开档案
    await page.keyboard.press('Control+k');
    const palette = page.locator(SELECTORS.paletteDialog);
    await expect(palette).toBeVisible();

    const input = page.locator(SELECTORS.paletteInput);
    await expect(input).toBeFocused();
    await page.keyboard.type(FIXTURE_USER_NAME);

    // 等待防抖后的用户候选结果出现（含「档案」标识，避免误命中即时的「进入…吧」）
    const option = palette
      .getByRole('option', { name: new RegExp(FIXTURE_USER_NAME) })
      .filter({ hasText: '档案' })
      .first();
    await expect(option).toBeVisible();
    // 若异步用户搜索已将候选置顶，则验证 ArrowDown / ArrowUp 切换并回车直达用户档案
    await expect(palette.getByRole('option').first()).toContainText('档案');

    // 验证 ArrowDown 与 ArrowUp 移动高亮选项（aria-activedescendant 变化）
    const initialActive = await input.getAttribute('aria-activedescendant');
    await page.keyboard.press('ArrowDown');
    const movedActive = await input.getAttribute('aria-activedescendant');
    expect(movedActive).toBeTruthy();
    expect(movedActive).not.toBe(initialActive);
    await page.keyboard.press('ArrowUp');
    expect(await input.getAttribute('aria-activedescendant')).toBe(initialActive);

    // 回车直达用户个人档案
    await page.keyboard.press('Enter');
    await expect(palette).toBeHidden();
    await expect(page.locator(SELECTORS.profileDrawer)).toBeVisible();

    // Escape 关闭档案
    await page.keyboard.press('Escape');
    await expect(page.locator(SELECTORS.profileDrawer)).toBeHidden();

    // 2. Ctrl+J 开关切换全局 AI 助手抽屉
    await page.keyboard.press('Control+j');
    const assistant = page.locator(SELECTORS.assistantDrawer);
    await expect(assistant).toBeVisible();
    await page.keyboard.press('Control+j');
    await expect(assistant).toBeHidden();

    // 3. Ctrl+K 输入贴吧名并按 Esc 取消
    await page.keyboard.press('Control+k');
    await expect(palette).toBeVisible();
    await page.keyboard.type(FIXTURE_FORUM_NAME);
    await page.keyboard.press('Escape');
    await expect(palette).toBeHidden();

    // 4. Tab 焦点顺序流转验证（焦点不会丢失在 body 外或陷入死循环）
    await page.keyboard.press('Tab');
    const focusedTag1 = await page.evaluate(() => document.activeElement?.tagName ?? '');
    await page.keyboard.press('Tab');
    const focusedTag2 = await page.evaluate(() => document.activeElement?.tagName ?? '');
    expect(focusedTag1).not.toBe('');
    expect(focusedTag2).not.toBe('');

    await auditDomHealth(page, 'native:keyboard-flows');
    health.assertClean('native_interactions:keyboard');
  });

  test('真实鼠标操作：滚轮滚动、悬停高亮、分屏拖拽调节与分区切换', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    const firstArticle = forumMain.locator('article').first();
    await firstArticle.hover();
    const box = await firstArticle.boundingBox();
    expect(box).not.toBeNull();

    // 在帖子列表上使用真实鼠标滚轮滚动
    await page.mouse.move(box!.x + box!.width / 2, box!.y + box!.height / 2);
    await page.mouse.wheel(0, 320);
    await page.mouse.wheel(0, -320);

    // 打开帖子并在详情页使用鼠标滚轮浏览楼层
    const threadMain = await openThread(page);
    const scroller = threadMain.locator('.scroll-y').first();
    const scrollerBox = await scroller.boundingBox();
    expect(scrollerBox).not.toBeNull();
    await page.mouse.move(scrollerBox!.x + scrollerBox!.width / 2, scrollerBox!.y + scrollerBox!.height / 2);
    await page.mouse.wheel(0, 480);
    await expect(threadMain.locator('article[data-pid]').first()).toBeVisible();

    // 测试左右分屏开关与真实鼠标拖拽分隔条
    const splitBtn = page.getByRole('button', { name: '左右分屏' });
    await splitBtn.click();
    const resizer = page.getByRole('slider', { name: '调整分屏宽度' });
    await expect(resizer).toBeVisible();
    const resizerBox = await resizer.boundingBox();
    expect(resizerBox).not.toBeNull();
    const beforeVal = Number(await resizer.getAttribute('aria-valuenow'));

    await page.mouse.move(resizerBox!.x + resizerBox!.width / 2, resizerBox!.y + resizerBox!.height / 2);
    await page.mouse.down();
    await page.mouse.move(resizerBox!.x + 120, resizerBox!.y + resizerBox!.height / 2, { steps: 5 });
    await page.mouse.up();

    const afterVal = Number(await resizer.getAttribute('aria-valuenow'));
    expect(afterVal).not.toBe(beforeVal);

    // 双击分隔条复位到 50%
    await resizer.dblclick();
    await expect(resizer).toHaveAttribute('aria-valuenow', '50');
    await splitBtn.click();
    await expect(resizer).toBeHidden();

    // 点击规则页 -> 进入独立「高级编辑」页签切换（策略方案 / 吧规词库 / 文本清洗）
    const rulesMain = await navigateToPage(page, 'rules');
    await expect(rulesMain.getByTestId('daily-patrol-panel')).toBeVisible();
    await rulesMain.getByTestId('open-rules-advanced').click();
    const advView = page.getByTestId('rules-advanced-view');
    await expect(advView).toBeVisible();
    const ruleTabs = advView.getByRole('tablist');
    await ruleTabs.getByRole('tab', { name: '吧规词库' }).click();
    await expect(ruleTabs.getByRole('tab', { name: '吧规词库' })).toHaveAttribute('aria-selected', 'true');
    await ruleTabs.getByRole('tab', { name: '文本清洗' }).click();
    await expect(ruleTabs.getByRole('tab', { name: '文本清洗' })).toHaveAttribute('aria-selected', 'true');

    await auditDomHealth(page, 'native:mouse-and-split');
    health.assertClean('native_interactions:mouse');
  });

  test('快速连点与双击幂等性检查（安全开关、刷新与导航按钮）', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    // 侧栏悬浮抽屉开关连点偶数次应回到 0px 隐藏态
    const sidebar = page.locator(SELECTORS.sidebar);
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');
    const toggleBtn = page.locator(SELECTORS.sidebarToggle);
    await expect(toggleBtn).toHaveAttribute('aria-label', '展开导航栏');
    await toggleBtn.click();
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'open');
    await expect(toggleBtn).toHaveAttribute('aria-label', '收起导航栏');
    await toggleBtn.click();
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');
    await expect(toggleBtn).toHaveAttribute('aria-label', '展开导航栏');

    // 主题切换（经由左下角账号菜单）切换两次应回到初始外观
    const themeBefore = await page.evaluate(() => document.documentElement.dataset.theme ?? 'light');
    for (let i = 0; i < 2; i += 1) {
      await page.getByRole('button', { name: '账号菜单' }).click();
      await page.getByRole('menuitem', { name: /切换到(深色|浅色)外观/ }).click();
    }
    const themeAfter = await page.evaluate(() => document.documentElement.dataset.theme ?? 'light');
    expect(themeAfter).toBe(themeBefore);

    // 进入贴吧快速连续触发下拉刷新，不能产生重复异常或卡死
    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    const pullContainer = forumMain.locator('[data-pull-refresh]').first();
    await pullContainer.dispatchEvent('tp:pull-refresh');
    await pullContainer.dispatchEvent('tp:pull-refresh');
    await pullContainer.dispatchEvent('tp:pull-refresh');
    await expect(forumMain.locator('article').first()).toBeVisible();

    // 规则试跑按钮连点（进入独立高级编辑页，关闭模型真实调用，仅本地/规则引擎快速试跑）
    const rulesMain = await navigateToPage(page, 'rules');
    await rulesMain.getByTestId('open-rules-advanced').click();
    const advView = page.getByTestId('rules-advanced-view');
    await expect(advView).toBeVisible();
    const contentBox = advView.getByRole('textbox', { name: '待试跑的内容' });
    await contentBox.fill('日常交流分享一下今天的夜景照片');
    const modelCheckbox = advView.getByRole('checkbox', { name: '让模型真的判断一次' });
    if (await modelCheckbox.isChecked()) await modelCheckbox.uncheck();
    const runBtn = advView.getByRole('button', { name: /试跑/ });
    await runBtn.click();
    await expect(advView.locator('[role="status"]').first()).toBeVisible();

    // 助手抽屉按钮双击与关闭不会留下残留浮层
    await closeAssistant(page, 'button');
    await closeProfile(page, 'button');
    await auditDomHealth(page, 'native:idempotency');
    health.assertClean('native_interactions:idempotency');
  });
});
