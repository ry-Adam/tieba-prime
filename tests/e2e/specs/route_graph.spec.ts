import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_FORUM_NAME,
  FIXTURE_USER_NAME,
  PRIMARY_PAGES,
  SELECTORS,
  closeAssistant,
  closePalette,
  closeProfile,
  isMobileViewport,
  navigateToPage,
  openAssistant,
  openForum,
  openPalette,
  openThread,
  waitForAppReady,
  waitForDossierReady,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth, expectDrawerExitWorks } from '../helpers/dom-health';

test.describe('全路由健康巡检与抽屉进出闭合度', () => {
  test('遍历全部 5 个主页面并验证零报错、零黑话、零溢出', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    for (const def of PRIMARY_PAGES) {
      await navigateToPage(page, def.key);
      await auditDomHealth(page, `page:${def.key}`);
    }

    // 额外验证「逛贴 -> 贴吧 -> 帖子详情」深层浏览动线
    await navigateToPage(page, 'home');
    await openForum(page, FIXTURE_FORUM_NAME);
    await auditDomHealth(page, 'page:forum');

    await openThread(page);
    await auditDomHealth(page, 'page:thread');

    health.assertClean('route_graph:primary_pages');
  });

  test('所有主要弹层与抽屉均能顺畅打开，并支持 Esc 与关闭按钮双重退出', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    // 1. 万能直达 CommandPalette：Ctrl+K 打开 -> Esc 退出
    await openPalette(page);
    await auditDomHealth(page, 'overlay:command-palette');
    await expectDrawerExitWorks(page, SELECTORS.paletteDialog, '万能直达');

    // 移动端顶部搜索按钮进入全屏搜索页，返回后回到首页
    if (isMobileViewport(page)) {
      await page.getByTestId('mobile-search-btn').click();
      const searchMain = page.locator('main[aria-label="搜索"]');
      await expect(searchMain.getByRole('searchbox').or(searchMain.getByLabel('搜索关键词')).first()).toBeVisible();
      await page.getByRole('button', { name: '返回上一页' }).click();
      await expect(searchMain).toBeHidden();
    }

    // 2. 全局 AI 助手抽屉：Ctrl+J 打开 -> Esc 退出，再验证按钮退出
    const assistant = await openAssistant(page);
    await auditDomHealth(page, 'overlay:assistant-drawer');
    await expectDrawerExitWorks(page, SELECTORS.assistantDrawer, 'AI 助手');

    if (isMobileViewport(page)) {
      await page.getByRole('button', { name: '打开助手' }).click();
    } else {
      await page.keyboard.press('Control+j');
    }
    await expect(assistant).toBeVisible();
    await closeAssistant(page, 'button');

    // 3. 个人档案抽屉：在帖子/列表内点击用户头像打开 -> Esc 退出，再点击昵称打开 -> 关闭按钮退出
    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    const avatarBtn = forumMain
      .getByRole('button', { name: new RegExp(`查看 ${FIXTURE_USER_NAME} 的档案`) })
      .first();
    await expect(avatarBtn).toBeVisible();
    await avatarBtn.click();

    const profileDrawer = page.locator(SELECTORS.profileDrawer);
    await expect(profileDrawer).toBeVisible();
    await waitForDossierReady(profileDrawer);
    await auditDomHealth(page, 'overlay:profile-drawer');
    await expectDrawerExitWorks(page, SELECTORS.profileDrawer, '个人档案');

    // 再次通过点击用户名打开并点「关闭档案」按钮关闭
    await forumMain.getByRole('button', { name: FIXTURE_USER_NAME, exact: true }).first().click();
    await expect(profileDrawer).toBeVisible();
    await waitForDossierReady(profileDrawer);
    await closeProfile(page, 'button');

    health.assertClean('route_graph:drawers_and_modals');
  });
});
