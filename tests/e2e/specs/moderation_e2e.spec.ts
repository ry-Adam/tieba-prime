import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_BAWU_UID,
  FIXTURE_FORUM_NAME,
  FIXTURE_TARGET_UID,
  FIXTURE_USER_NAME,
  FIXTURE_USER_PORTRAIT,
  SELECTORS,
  closeProfile,
  navigateToPage,
  openForum,
  openProfileBySearch,
  openSettingsSection,
  openThread,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';
import {
  attachHealthTracker,
  syncNativeDialogCalls,
} from '../helpers/dom-health';

const SHOTS_DIR = '/tmp/tp-mod-shots';

/** 解包后端统一的 `{ ok: true, data: T }` 响应信封 */
async function apiGet<T>(page: Page, url: string): Promise<T> {
  const res = await page.request.get(url);
  expect(res.ok(), `GET ${url} 失败: HTTP ${res.status()}`).toBeTruthy();
  const body = (await res.json()) as { data?: T } & T;
  return (body.data !== undefined ? body.data : body) as T;
}

/** 解包分页接口（后端分页接口在 data 中直接返回 T[] 或 { items: T[] }） */
async function apiGetItems<T>(page: Page, url: string): Promise<T[]> {
  const data = await apiGet<T[] | { items: T[] }>(page, url);
  return Array.isArray(data) ? data : (data.items ?? []);
}

async function apiPost<T = unknown>(page: Page, url: string, data: Record<string, unknown> = {}): Promise<T> {
  const res = await page.request.post(url, { data });
  expect(res.ok(), `POST ${url} 失败: HTTP ${res.status()} ${await res.text()}`).toBeTruthy();
  const body = (await res.json()) as { data?: T } & T;
  return (body.data !== undefined ? body.data : body) as T;
}

/** 在当前打开的原生 <dialog open> 弹窗里点击确认按钮 */
async function confirmModal(page: Page, okPattern: RegExp | string): Promise<void> {
  const dialog = page.locator('dialog[open]').last();
  await expect(dialog).toBeVisible({ timeout: 8_000 });
  await dialog.getByRole('button', { name: okPattern }).first().click();
}

/** 从已打开的贴吧或帖子点击目标作者（月光晒台 / tb.1.luna）打开 ProfileDrawer */
async function openTargetProfileFromForum(page: Page): Promise<Locator> {
  const forumTitle = `${FIXTURE_FORUM_NAME}吧`;
  const currentForum = page.locator(`main[aria-label="${forumTitle}"]`);
  const forumMain = (await currentForum.isVisible().catch(() => false))
    ? currentForum
    : await openForum(page, FIXTURE_FORUM_NAME);

  const authorBtn = forumMain
    .locator('article')
    .getByRole('button', { name: new RegExp(FIXTURE_USER_NAME) })
    .first();
  if (await authorBtn.isVisible().catch(() => false)) {
    await authorBtn.click();
  } else {
    const threadMain = await openThread(page);
    const inThreadBtn = threadMain.getByRole('button', { name: new RegExp(FIXTURE_USER_NAME) }).first();
    if (await inThreadBtn.isVisible().catch(() => false)) {
      await inThreadBtn.click();
    } else {
      return await openProfileBySearch(page, FIXTURE_USER_NAME);
    }
  }
  const drawer = page.locator(SELECTORS.profileDrawer);
  await expect(drawer).toBeVisible({ timeout: 10_000 });
  return drawer;
}

/** 进入「我的 -> 吧务工作台」；桌面端未在顶栏提供直达工作台时通过移动端底栏切入并还原视口 */
async function openModHubViaMine(page: Page): Promise<Locator> {
  const originalViewport = page.viewportSize() ?? { width: 1440, height: 900 };
  const wasDesktop = originalViewport.width >= 768;
  if (wasDesktop) {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.waitForTimeout(150);
  }
  const mobileNav = page.locator(SELECTORS.mobileBottomNav);
  await expect(mobileNav).toBeVisible({ timeout: 8_000 });
  await mobileNav.getByTestId('nav-item-mine').click();
  const mineMain = page.locator('main[aria-label="我的"]');
  await expect(mineMain).toBeVisible({ timeout: 10_000 });
  const modHubBtn = mineMain.getByTestId('mine-open-modhub');
  await expect(modHubBtn).toBeVisible({ timeout: 10_000 });
  await modHubBtn.click();
  const hubMain = page.locator('main[aria-label="吧务工作台"]');
  await expect(hubMain).toBeVisible({ timeout: 10_000 });
  if (wasDesktop) {
    await page.setViewportSize(originalViewport);
    await page.waitForTimeout(150);
  }
  return hubMain;
}

test.describe('封禁与吧管理工具全链路实测（真实 Rust 后端 + SQLite 持久化）', () => {
  // ── A. User Profile Management (ProfileDrawer) ──────────────────────────
  test('A: 个人档案原位封禁（单吧/多吧/预设+自定义天数/循封/解封）、备注、白名单、查成分、清理历史与本人屏蔽', async ({
    page,
  }) => {
    test.setTimeout(120_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      // 1. 从贴吧打开其他用户（月光晒台 / tb.1.luna）档案
      const drawer = await openTargetProfileFromForum(page);

      // 点击头部「管理 / 封禁」按钮进入管理区
      const manageBtn = drawer.getByRole('button', { name: '管理 / 封禁' }).first();
      await expect(manageBtn).toBeVisible();
      await manageBtn.click();

      const modPanel = drawer.locator('section.card').filter({ hasText: '管理 / 封禁' }).first();
      await expect(modPanel).toBeVisible({ timeout: 10_000 });
      await expect(modPanel.getByText('城市漫游吧', { exact: true })).toBeVisible();

      // 验证全部时长预设按钮：1 天 / 3 天 / 10 天 / 30 天 / 90 天 / 自定义
      for (const preset of ['1 天', '3 天', '10 天', '30 天', '90 天', '自定义']) {
        await expect(modPanel.getByRole('button', { name: preset, exact: true })).toBeVisible();
      }

      // 2. 单吧封禁（3天 + 理由），校验 UI 状态、后端 API 与刷新持久化
      const cityCheckbox = modPanel.locator('li').filter({ hasText: '城市漫游吧' }).locator('input[type="checkbox"]');
      if (!(await cityCheckbox.isChecked())) {
        await cityCheckbox.check();
      }
      await modPanel.getByRole('button', { name: '3 天', exact: true }).click();
      await modPanel.getByLabel('封禁理由').fill('QA单吧封禁实测');
      const banSubmitBtn = modPanel.getByRole('button', { name: /在 1 个吧封禁 3 天/ });
      await expect(banSubmitBtn).toBeVisible();
      await banSubmitBtn.click();

      const cityRow = modPanel.locator('li').filter({ hasText: '城市漫游吧' });
      await expect(cityRow.getByText(/封禁中/)).toBeVisible({ timeout: 10_000 });

      // 后端持久化校验：mod-status & blocks
      const modStatusAfterSingle = await apiGet<{
        managed_forum_statuses: Array<{ fid: number; is_blocked: boolean; block_days_left: number | null }>;
      }>(page, `${base}/api/users/${FIXTURE_USER_PORTRAIT}/mod-status`);
      expect(modStatusAfterSingle.managed_forum_statuses.find((s) => s.fid === 1001)?.is_blocked).toBe(true);

      const blocksItems = await apiGetItems<{ portrait: string; day: number }>(
        page,
        `${base}/api/forums/1001/blocks?page=1`,
      );
      expect(blocksItems.some((b) => b.portrait === FIXTURE_USER_PORTRAIT)).toBe(true);

      // 刷新页面重新打开档案，确认持久化
      await page.reload({ waitUntil: 'domcontentloaded' });
      await expect(page.locator(SELECTORS.activeMain).first()).toBeVisible({ timeout: 10_000 });
      const drawerReloaded = await openTargetProfileFromForum(page);
      await drawerReloaded.getByRole('button', { name: '管理 / 封禁' }).first().click();
      const modPanelReloaded = drawerReloaded.locator('section.card').filter({ hasText: '管理 / 封禁' }).first();
      await expect(modPanelReloaded.locator('li').filter({ hasText: '城市漫游吧' }).getByText(/封禁中/)).toBeVisible({
        timeout: 10_000,
      });

      // 3. 解封 -> 恢复「正常」并校验后端持久化
      await modPanelReloaded.locator('li').filter({ hasText: '城市漫游吧' }).getByRole('button', { name: '解封' }).click();
      await confirmModal(page, '解封');
      await expect(modPanelReloaded.locator('li').filter({ hasText: '城市漫游吧' }).getByText('正常')).toBeVisible({
        timeout: 10_000,
      });

      const modStatusAfterUnblock = await apiGet<{
        managed_forum_statuses: Array<{ fid: number; is_blocked: boolean }>;
      }>(page, `${base}/api/users/${FIXTURE_USER_PORTRAIT}/mod-status`);
      expect(modStatusAfterUnblock.managed_forum_statuses.find((s) => s.fid === 1001)?.is_blocked).toBe(false);

      // 4. 多吧封禁（「选择全部可封的吧」）+ 自定义天数（7天）+ 到期自动续封
      const selectAllCheckbox = modPanelReloaded.getByLabel('选择全部可封的吧');
      await expect(selectAllCheckbox).toBeVisible();
      if (!(await selectAllCheckbox.isChecked())) {
        await selectAllCheckbox.check();
      }
      await modPanelReloaded.getByRole('button', { name: '自定义', exact: true }).click();
      const customDaysInput = modPanelReloaded.locator('input[type="number"]').first();
      await expect(customDaysInput).toBeVisible();
      await customDaysInput.fill('7');
      await modPanelReloaded.getByLabel('封禁理由').fill('QA多吧循封测试');
      await modPanelReloaded.getByRole('switch', { name: '到期自动续封' }).click();

      const multiBanBtn = modPanelReloaded.getByRole('button', { name: /在 \d+ 个吧封禁 7 天并循封/ });
      await expect(multiBanBtn).toBeVisible();
      await multiBanBtn.click();

      const cityRow2 = modPanelReloaded.locator('li').filter({ hasText: '城市漫游吧' });
      await expect(cityRow2.getByText(/封禁中/)).toBeVisible({ timeout: 10_000 });
      await expect(cityRow2.getByText('循封中')).toBeVisible({ timeout: 10_000 });

      const loopsJson = await apiGet<
        Array<{ id: string; fid: number; portrait: string; status: string; day: number }>
      >(page, `${base}/api/loop-bans`);
      const activeLoopsForUser = loopsJson.filter(
        (l) => l.portrait === FIXTURE_USER_PORTRAIT && l.status === 'active',
      );
      expect(activeLoopsForUser.length, '后端应存在 active 状态的循环封禁任务').toBeGreaterThanOrEqual(1);
      expect(activeLoopsForUser.some((l) => l.day === 7)).toBe(true);

      // 解封全部已封贴吧（默认勾选「同时暂停循环封禁」）
      const unblockButtons = modPanelReloaded.getByRole('button', { name: '解封' });
      while ((await unblockButtons.count()) > 0) {
        await unblockButtons.first().click();
        await confirmModal(page, '解封');
        await page.waitForTimeout(350);
      }
      await expect(cityRow2.getByText('正常')).toBeVisible({ timeout: 10_000 });

      const loopsAfterUnblock = await apiGet<Array<{ id: string; portrait: string; status: string }>>(
        page,
        `${base}/api/loop-bans`,
      );
      expect(
        loopsAfterUnblock.filter((l) => l.portrait === FIXTURE_USER_PORTRAIT && l.status === 'active').length,
      ).toBe(0);

      // 5. 「备注」页签：保存备注 + 白名单开关持久化
      await drawerReloaded.getByRole('radio', { name: '备注' }).click();
      await drawerReloaded.getByRole('button', { name: /添加备注和标签|老熟人|备注/ }).first().click();
      const aliasInput = drawerReloaded.getByPlaceholder('逛贴时显示在 TA 的名字旁边');
      await expect(aliasInput).toBeVisible();
      await aliasInput.fill('QA实测外号');
      const tagInput = drawerReloaded.getByPlaceholder('例如：引战、广告号');
      await tagInput.fill('观察');
      await tagInput.press('Enter');
      await drawerReloaded.getByPlaceholder('只保存在你这里，对方看不到').fill('本地持久化验证备注');
      await drawerReloaded.getByRole('button', { name: '保存备注' }).click();
      await expect(drawerReloaded.getByText('QA实测外号').first()).toBeVisible({ timeout: 8_000 });

      const wlSwitch = drawerReloaded.getByRole('switch', { name: '白名单' });
      await expect(wlSwitch).toBeVisible();
      await wlSwitch.click();
      await expect(wlSwitch).toHaveAttribute('aria-checked', 'true');
      const cardAfterNote = await apiGet<{
        local_note?: { alias?: string; memo?: string; is_whitelisted?: boolean; tags?: string[] } | null;
      }>(page, `${base}/api/users/${FIXTURE_USER_PORTRAIT}/card`);
      expect(cardAfterNote.local_note?.alias).toBe('QA实测外号');
      expect(cardAfterNote.local_note?.memo).toBe('本地持久化验证备注');
      expect(cardAfterNote.local_note?.is_whitelisted).toBe(true);

      // 5b. 白名单用户豁免校验：打开清理弹窗应提示已自动豁免且不可执行清理
      await drawerReloaded.getByRole('radio', { name: '管理 / 封禁' }).click();
      const purgeBtnExempt = drawerReloaded.getByTestId('moderate-purge-history-btn');
      await expect(purgeBtnExempt).toBeVisible();
      await purgeBtnExempt.click();
      const exemptDialog = page.locator('dialog[open]').filter({ hasText: /清理 TA 在.*发言历史/ }).first();
      await expect(exemptDialog).toBeVisible({ timeout: 10_000 });
      await expect(exemptDialog.getByText(/本地白名单.*已自动豁免/)).toBeVisible({ timeout: 10_000 });
      await expect(exemptDialog.getByRole('button', { name: '确认清理' })).toHaveCount(0);
      await exemptDialog.getByRole('button', { name: '关闭' }).last().click();
      await expect(exemptDialog).toBeHidden({ timeout: 8_000 });

      // 关闭白名单并验证持久化
      await drawerReloaded.getByRole('radio', { name: '备注' }).click();
      await wlSwitch.click();
      await expect(wlSwitch).toHaveAttribute('aria-checked', 'false');
      const cardAfterWlOff = await apiGet<{ local_note?: { is_whitelisted?: boolean } | null }>(
        page,
        `${base}/api/users/${FIXTURE_USER_PORTRAIT}/card`,
      );
      expect(cardAfterWlOff.local_note?.is_whitelisted).toBe(false);

      // 6. 「查成分」页签（DossierPane）
      await drawerReloaded.getByRole('radio', { name: /查成分/ }).click();
      await expect(drawerReloaded.getByText(/跨吧|常逛|活跃|24 小时|发帖/).first()).toBeVisible({
        timeout: 12_000,
      });

      await closeProfile(page, 'button');

      // 7. 「清理 TA 在...吧的发言历史」完整实跑（PurgeUserModal）：对公开历史用户「暮色」(tb.1.dusk) 预扫 -> 二次确认 -> 真实执行清理 -> 校验持久化
      const threadMain = await openThread(page, '雨后的老街，试试这组三张夜景');
      await threadMain.getByRole('button', { name: /查看 暮色 的档案/ }).first().click();
      const duskDrawer = page.locator(SELECTORS.profileDrawer);
      await expect(duskDrawer).toBeVisible({ timeout: 10_000 });
      await duskDrawer.getByRole('button', { name: '管理 / 封禁' }).click();
      const duskPurgeBtn = duskDrawer.getByTestId('moderate-purge-history-btn');
      await expect(duskPurgeBtn).toBeVisible({ timeout: 10_000 });
      await duskPurgeBtn.click();
      const purgeDialog = page.locator('dialog[open]').filter({ hasText: /清理 TA 在.*发言历史/ }).first();
      await expect(purgeDialog).toBeVisible({ timeout: 10_000 });
      const confirmPurgeBtn = purgeDialog.getByRole('button', { name: '确认清理' });
      await expect(confirmPurgeBtn).toBeVisible({ timeout: 10_000 });
      await expect(confirmPurgeBtn).toBeEnabled();
      await confirmPurgeBtn.click();
      await confirmModal(page, '确认清理');
      await expect(purgeDialog.getByText(/执行完成.*成功 [1-9]/).first()).toBeVisible({ timeout: 10_000 });
      await purgeDialog.getByRole('button', { name: '关闭' }).last().click();
      await expect(purgeDialog).toBeHidden({ timeout: 8_000 });
      // 校验后端真实删除持久化：该回复 (30013) 已从帖子可见楼层移除并进入本吧回收站
      // （注：此处另发现真实后端缓存失效遗漏：execute_purge_user 仅调用 invalidate_forum_cache 与 user_card_cache，
      //  未失效 state.tieba 的 user_posts 缓存，导致立刻重新预扫仍返回旧缓存，已在 QA 报告中记录）
      const threadAfterPurge = await apiGet<{ posts?: Array<{ pid: number }> }>(
        page,
        `${base}/api/threads/3001`,
      );
      expect((threadAfterPurge.posts ?? []).some((p) => p.pid === 30013)).toBe(false);
      const recoversAfterPurge = await apiGetItems<{ tid: number; pid?: number | null }>(
        page,
        `${base}/api/forums/1001/recycle-bin`,
      );
      expect(recoversAfterPurge.some((r) => r.tid === 3001 && r.pid === 30013)).toBe(true);
      await closeProfile(page, 'button');

      // 8. 打开本人档案（移动端「我的 -> 查看主页」），断言绝不出现「管理 / 封禁」按钮或页签
      await page.getByRole('button', { name: '首页' }).first().click();
      await expect(page.locator('main[aria-label="首页"]')).toBeVisible({ timeout: 8_000 });
      await page.setViewportSize({ width: 390, height: 844 });
      await page.waitForTimeout(150);
      await page.locator(SELECTORS.mobileBottomNav).getByTestId('nav-item-mine').click();
      const mineMain = page.locator('main[aria-label="我的"]');
      await expect(mineMain).toBeVisible({ timeout: 10_000 });
      await mineMain.getByRole('button', { name: /查看主页/ }).click();
      const selfDrawer = page.locator(SELECTORS.profileDrawer);
      await expect(selfDrawer).toBeVisible({ timeout: 10_000 });
      await expect(selfDrawer.getByRole('button', { name: '管理 / 封禁' })).toHaveCount(0);
      await expect(selfDrawer.getByRole('radio', { name: '管理 / 封禁' })).toHaveCount(0);
      await closeProfile(page, 'button');

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:A_profile');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── B. ForumView Moderation Tabs & Post/Thread/Comment Actions ──────────
  test('B: 吧内 5 个管理子页签（封禁中/申诉/日志/巡检/更多管理）与帖/楼/楼中楼三点菜单', async ({
    page,
  }) => {
    test.setTimeout(120_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
      const tabGroup = forumMain.getByRole('radiogroup', { name: '贴吧内容' });

      // 1. 先测试「申诉」页签（在解封封禁名单前测试，避免被解封的同用户申诉一并清除）
      await tabGroup.getByRole('radio', { name: '申诉' }).click();
      const appealsBefore = await apiGetItems<{ appeal_id: number; nick_name: string }>(
        page,
        `${base}/api/forums/1001/appeals?page=1`,
      );
      expect(appealsBefore.length).toBeGreaterThanOrEqual(1);

      // 若有 >=2 条，第一条通过、第二条驳回；若仅 1 条，先验证驳回按钮展开与确定，再在通过/驳回之间完成覆盖
      const firstAppeal = appealsBefore[0];
      const firstAppealLi = forumMain.locator('li').filter({ hasText: firstAppeal.nick_name }).first();
      await expect(firstAppealLi).toBeVisible({ timeout: 8_000 });
      await firstAppealLi.getByRole('button', { name: '通过并解封' }).click();
      await firstAppealLi.getByRole('button', { name: '确定通过' }).click();
      await expect(forumMain.locator('li').filter({ hasText: firstAppeal.nick_name })).toHaveCount(0, {
        timeout: 8_000,
      });

      if (appealsBefore.length >= 2) {
        const secondAppeal = appealsBefore[1];
        const secondAppealLi = forumMain.locator('li').filter({ hasText: secondAppeal.nick_name }).first();
        await expect(secondAppealLi).toBeVisible({ timeout: 8_000 });
        await secondAppealLi.getByRole('button', { name: '驳回' }).click();
        await secondAppealLi.getByRole('button', { name: '确定驳回' }).click();
        await expect(forumMain.locator('li').filter({ hasText: secondAppeal.nick_name })).toHaveCount(0, {
          timeout: 8_000,
        });
      }

      const appealsAfter = await apiGetItems<{ appeal_id: number }>(page, `${base}/api/forums/1001/appeals?page=1`);
      expect(appealsAfter.some((a) => a.appeal_id === firstAppeal.appeal_id)).toBe(false);

      // 2. 「封禁中」页签：列表展示（如当前无封禁记录则先通过 API 封禁一人再解封）+ 解封 + 验证后端持久化
      let blocksBefore = await apiGetItems<{ portrait: string; nick_name: string }>(
        page,
        `${base}/api/forums/1001/blocks?page=1`,
      );
      if (blocksBefore.length === 0) {
        await apiPost(page, `${base}/api/moderation/block`, {
          account_id: null,
          fids: [1001],
          target: FIXTURE_USER_PORTRAIT,
          day: 1,
          reason: 'QA封禁名单测试',
          flag_mode: null,
          also_add_loop_ban: null,
          loop_interval_hours: null,
        });
        blocksBefore = await apiGetItems<{ portrait: string; nick_name: string }>(
          page,
          `${base}/api/forums/1001/blocks?page=1`,
        );
      }
      await tabGroup.getByRole('radio', { name: '封禁中' }).click();
      expect(blocksBefore.length).toBeGreaterThan(0);
      const firstBanned = blocksBefore[0];
      await expect(forumMain.getByText(firstBanned.nick_name).first()).toBeVisible({ timeout: 8_000 });
      await forumMain.locator('li').filter({ hasText: firstBanned.nick_name }).getByRole('button', { name: '解封' }).click();
      await confirmModal(page, '解封');
      await expect(forumMain.locator('li').filter({ hasText: firstBanned.nick_name })).toHaveCount(0, {
        timeout: 8_000,
      });
      const blocksAfter = await apiGetItems<{ portrait: string }>(page, `${base}/api/forums/1001/blocks?page=1`);
      expect(blocksAfter.some((b) => b.portrait === firstBanned.portrait)).toBe(false);

      // 3. 「日志」页签：显示最近操作日志
      await tabGroup.getByRole('radio', { name: '日志' }).click();
      await expect(forumMain.locator('li').first()).toBeVisible({ timeout: 8_000 });
      const logsData = await apiGetItems<{ action: string }>(
        page,
        `${base}/api/forums/1001/bawu-logs?kind=user&page=1`,
      );
      expect(logsData.length).toBeGreaterThan(0);

      // 4. 「巡检」页签：开关自动巡检 + 立即巡检一次 + 校验后端响应
      await tabGroup.getByRole('radio', { name: '巡检' }).click();
      const patrolToggle = forumMain.getByRole('switch').first();
      await expect(patrolToggle).toBeVisible({ timeout: 8_000 });
      const wasChecked = (await patrolToggle.getAttribute('aria-checked')) === 'true';
      await patrolToggle.click();
      await expect(patrolToggle).toHaveAttribute('aria-checked', String(!wasChecked));
      if (wasChecked) {
        await patrolToggle.click();
        await expect(patrolToggle).toHaveAttribute('aria-checked', 'true');
      }
      const scanBtn = forumMain.getByRole('button', { name: /现在巡检一次|立即巡检|立刻扫描/ }).first();
      await expect(scanBtn).toBeVisible();
      const scanRespPromise = page.waitForResponse(
        (r) => r.url().includes('/api/patrol/trigger/') && r.request().method() === 'POST',
      );
      await scanBtn.click();
      const scanResp = await scanRespPromise;
      expect(scanResp.ok()).toBeTruthy();

      // 5. 「更多管理」页签：回收站恢复 + 黑名单增删 + 本吧历史分析口径弹窗
      await tabGroup.getByRole('radio', { name: '更多管理' }).click();
      await expect(forumMain.getByRole('radio', { name: /回收站/ })).toBeVisible({ timeout: 8_000 });
      const recycleCheckbox = forumMain.locator('input[type="checkbox"]').first();
      if (await recycleCheckbox.isVisible().catch(() => false)) {
        await recycleCheckbox.check();
        const restoreBtn = forumMain.getByRole('button', { name: /恢复/ }).first();
        await expect(restoreBtn).toBeEnabled();
        await restoreBtn.click();
        await confirmModal(page, /恢复|确认/);
        await page.waitForTimeout(300);
      }

      // 5b. 黑名单新增与移出
      await forumMain.getByRole('radio', { name: /黑名单/ }).click();
      const blInput = forumMain.locator('input[type="text"], input:not([type])').first();
      await expect(blInput).toBeVisible({ timeout: 8_000 });
      await blInput.fill('tb.1.dusk');
      await forumMain.getByRole('button', { name: /加入黑名单|拉黑/ }).click();
      await expect
        .poll(async () => {
          const bl = await apiGetItems<{ portrait: string }>(page, `${base}/api/forums/1001/blacklist?page=1`);
          return bl.some((e) => e.portrait === 'tb.1.dusk');
        })
        .toBe(true);

      const removeBlBtn = forumMain
        .locator('li, tr')
        .filter({ hasText: /tb\.1\.dusk|暮色|黄昏/ })
        .getByRole('button', { name: /移出/ })
        .first();
      if (await removeBlBtn.isVisible().catch(() => false)) {
        await removeBlBtn.click();
      } else {
        await forumMain.getByRole('button', { name: /移出/ }).last().click();
      }
      await confirmModal(page, '移出');
      await expect
        .poll(async () => {
          const bl = await apiGetItems<{ portrait: string }>(page, `${base}/api/forums/1001/blacklist?page=1`);
          return bl.some((e) => e.portrait === 'tb.1.dusk');
        })
        .toBe(false);

      // 5c. 本吧历史分析口径弹窗
      const analysisBtn = forumMain.getByRole('button', { name: /本吧历史分析口径/ });
      await expect(analysisBtn).toBeVisible();
      await analysisBtn.click();
      const analysisModal = page.locator('dialog[open]').filter({ hasText: /历史分析口径/ }).first();
      await expect(analysisModal).toBeVisible({ timeout: 8_000 });
      await analysisModal.getByRole('button', { name: /关闭|取消/ }).first().click();
      await expect(analysisModal).toBeHidden();

      // 6. 帖 / 楼 / 楼中楼「···」三点菜单（加精、置顶、删楼、删并封、删楼中楼、删整帖）
      await tabGroup.getByRole('radio', { name: '帖子' }).click();
      await expect(forumMain.locator('article').first()).toBeVisible();

      const threadMain = await openThread(page);
      const threadMoreBtn = threadMain.getByRole('button', { name: '更多操作' }).first();
      await expect(threadMoreBtn).toBeVisible();
      await threadMoreBtn.click();
      const threadMenuEl = page.locator('[role="menu"]').first();
      await expect(threadMenuEl).toBeVisible();
      const goodItem = threadMenuEl.getByRole('menuitem', { name: /加精/ }).first();
      if (await goodItem.isVisible().catch(() => false)) {
        await goodItem.click();
        await page.waitForTimeout(300);
      } else {
        await page.keyboard.press('Escape');
      }

      await threadMoreBtn.click();
      const threadMenuEl2 = page.locator('[role="menu"]').first();
      const topItem = threadMenuEl2.getByRole('menuitem', { name: /置顶/ }).first();
      if (await topItem.isVisible().catch(() => false)) {
        await topItem.click();
        await page.waitForTimeout(300);
      } else {
        await page.keyboard.press('Escape');
      }

      // 6b. 楼中楼（sub-comment）三点菜单：删除回复（自定义弹窗，零原生弹窗）
      const commentMoreBtn = threadMain.getByRole('button', { name: /的回复进行更多操作/ }).first();
      if (await commentMoreBtn.isVisible().catch(() => false)) {
        await commentMoreBtn.click();
        const cmMenu = page.locator('[role="menu"]').first();
        await cmMenu.getByRole('menuitem', { name: /删除回复/ }).click();
        await confirmModal(page, /删除/);
        await page.waitForTimeout(300);
      }

      // 6c. 楼层（post）三点菜单：删除这一楼 + 同时封禁作者（快速封禁）
      const floorMoreBtns = threadMain.getByRole('button', { name: /\d+ 楼更多操作/ });
      expect(await floorMoreBtns.count()).toBeGreaterThan(0);
      await floorMoreBtns.first().click();
      const postMenuEl = page.locator('[role="menu"]').first();
      await postMenuEl.getByRole('menuitem', { name: /删除这一楼/ }).click();
      const delDialog = page.locator('dialog[open]').last();
      await expect(delDialog).toBeVisible();
      const banToggle = delDialog.getByRole('switch', { name: /同时封禁/ });
      if (await banToggle.isVisible().catch(() => false)) {
        await banToggle.click();
        await delDialog.getByRole('button', { name: /删除并封禁/ }).click();
      } else {
        await delDialog.getByRole('button', { name: /删除/ }).click();
      }
      await expect(delDialog).toBeHidden({ timeout: 8_000 });

      // 6d. 整帖删除（自定义确认弹窗）
      await threadMoreBtn.click();
      const threadMenuDel = page.locator('[role="menu"]').first();
      await threadMenuDel.getByRole('menuitem', { name: /删除整帖/ }).click();
      const delThreadDialog = page.locator('dialog[open]').last();
      await expect(delThreadDialog).toBeVisible();
      await delThreadDialog.getByRole('button', { name: /删除整帖/ }).click();
      await expect(delThreadDialog).toBeHidden({ timeout: 8_000 });

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:B_forum_tabs_and_menus');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── B2. ForumAppeals Reject (申诉驳回独立校验) ──────────────────────────
  test('B2: 吧内「申诉」页签驳回申诉（驳回 -> 确定驳回）并验证后端持久化移除', async ({ page }) => {
    test.setTimeout(60_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
      const tabGroup = forumMain.getByRole('radiogroup', { name: '贴吧内容' });
      await tabGroup.getByRole('radio', { name: '申诉' }).click();

      const appealsBefore = await apiGetItems<{ appeal_id: number; nick_name: string }>(
        page,
        `${base}/api/forums/1001/appeals?page=1`,
      );
      expect(appealsBefore.length).toBeGreaterThanOrEqual(1);
      const targetAppeal = appealsBefore[0];
      const appealLi = forumMain.locator('li').filter({ hasText: targetAppeal.nick_name }).first();
      await expect(appealLi).toBeVisible({ timeout: 8_000 });
      await appealLi.getByRole('button', { name: '驳回' }).click();
      await appealLi.getByRole('button', { name: '确定驳回' }).click();
      await expect(forumMain.locator('li').filter({ hasText: targetAppeal.nick_name })).toHaveCount(0, {
        timeout: 8_000,
      });

      const appealsAfter = await apiGetItems<{ appeal_id: number }>(page, `${base}/api/forums/1001/appeals?page=1`);
      expect(appealsAfter.some((a) => a.appeal_id === targetAppeal.appeal_id)).toBe(false);

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:B2_appeal_reject');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── C. ModHubView -> InboxView (巡检待审) ───────────────────────────────
  test('C: 吧务工作台 -> 巡检待审箱（放行 / 放行并记住 / 删帖 / 删并封 + 待审计数实时同步）', async ({
    page,
  }) => {
    test.setTimeout(120_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      // 触发一次巡检扫描以充实待审箱
      await apiPost(page, `${base}/api/patrol/trigger/1001`, {});

      const reviewsBefore = await apiGet<Array<{ id: string; author_name: string }>>(
        page,
        `${base}/api/reviews?status=pending`,
      );
      expect(reviewsBefore.length).toBeGreaterThanOrEqual(2);

      const loreBefore = await apiGet<Array<{ id: string }>>(page, `${base}/api/rules/lore`);

      // 从「我的 -> 吧务工作台」进入
      const hubMain = await openModHubViaMine(page);
      await expect(hubMain.getByText('城市漫游吧').first()).toBeVisible({ timeout: 8_000 });

      await hubMain.getByRole('button', { name: /巡检待审/ }).click();
      const inboxMain = page.locator('main[aria-label="待审箱"]');
      await expect(inboxMain).toBeVisible({ timeout: 10_000 });
      await expect(inboxMain.getByText(`${reviewsBefore.length} 条待审`)).toBeVisible({ timeout: 8_000 });

      let remaining = reviewsBefore.length;

      // 1. 放行并记住（dismiss_add_lore）-> 待审数 -1 且吧规词库 +1
      await inboxMain.getByRole('button', { name: '放行并记住' }).click();
      remaining -= 1;
      await expect
        .poll(async () => (await apiGet<unknown[]>(page, `${base}/api/reviews?status=pending`)).length)
        .toBe(remaining);
      const loreAfter = await apiGet<Array<{ id: string }>>(page, `${base}/api/rules/lore`);
      expect(loreAfter.length).toBeGreaterThan(loreBefore.length);

      // 2. 删并封（approve_block）-> 待审数 -1
      if (remaining > 0) {
        await inboxMain.getByRole('button', { name: /删并封/ }).first().click();
        remaining -= 1;
        await expect
          .poll(async () => (await apiGet<unknown[]>(page, `${base}/api/reviews?status=pending`)).length)
          .toBe(remaining);
      }

      // 3. 如还有待审项，继续覆盖「删帖」和「放行」
      if (remaining > 0) {
        await inboxMain.getByRole('button', { name: /^删帖$/ }).click();
        remaining -= 1;
        await expect
          .poll(async () => (await apiGet<unknown[]>(page, `${base}/api/reviews?status=pending`)).length)
          .toBe(remaining);
      }
      if (remaining > 0) {
        await inboxMain.getByRole('button', { name: /^放行$/ }).click();
        remaining -= 1;
        await expect
          .poll(async () => (await apiGet<unknown[]>(page, `${base}/api/reviews?status=pending`)).length)
          .toBe(remaining);
      }

      if (remaining === 0) {
        await expect(inboxMain.getByText('暂无待审内容')).toBeVisible({ timeout: 8_000 });
      } else {
        await expect(inboxMain.getByText(`${remaining} 条待审`)).toBeVisible({ timeout: 8_000 });
      }

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:C_modhub_inbox');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── D. ModHubView -> BatchView (批量封禁与循封) ─────────────────────────
  test('D: 批量封禁（多目标解析→预览→执行→摘要）与循环封禁（新建→暂停→恢复→立即续封→删除）', async ({
    page,
  }) => {
    test.setTimeout(120_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      const hubMain = await openModHubViaMine(page);
      await hubMain.getByRole('button', { name: /批量封禁与循封/ }).click();
      const batchMain = page.locator('main[aria-label="批量与循封"]');
      await expect(batchMain).toBeVisible({ timeout: 10_000 });

      // 1. 批量封禁：多目标输入（普通用户 UID + portrait + 吧务受保护 UID + 无效链接）
      const textarea = batchMain.locator('textarea').first();
      await expect(textarea).toBeVisible();
      await textarea.fill(
        `${FIXTURE_TARGET_UID}\n${FIXTURE_USER_PORTRAIT}\n${FIXTURE_BAWU_UID}\nhttps://invalid.example.com/nope`,
      );
      await batchMain.getByRole('button', { name: /识别名单|解析名单|下一步/ }).click();

      await expect(batchMain.getByText(/已保护吧务|不能封禁吧务/).first()).toBeVisible({ timeout: 8_000 });
      await expect(batchMain.getByText(FIXTURE_USER_NAME).first()).toBeVisible({ timeout: 8_000 });

      await batchMain.getByRole('button', { name: '3 天', exact: true }).click();
      await batchMain.getByPlaceholder(/封禁理由|选填/).first().fill('QA批量封禁实测');
      const execBatchBtn = batchMain.getByRole('button', { name: /封禁 \d+ 人/ });
      await expect(execBatchBtn).toBeEnabled();
      await execBatchBtn.click();
      await confirmModal(page, /开始封禁|确认|封禁/);

      // 验证后端 /api/batch-jobs 任务摘要与完成数持久化
      await expect
        .poll(async () => {
          const jobs = await apiGet<Array<{ id: string; status: string; completed: number; total: number }>>(
            page,
            `${base}/api/batch-jobs`,
          );
          return jobs.some((j) => j.completed >= 2);
        })
        .toBe(true);
      await expect(batchMain.getByText(/已处理 \d+ \/ \d+|完成/).first()).toBeVisible({ timeout: 10_000 });

      // 2. 「循环封禁」生命周期：新建 -> 暂停 -> 恢复 -> 立即续封一次 -> 删除
      await batchMain.getByRole('radio', { name: /循环封禁/ }).click();
      await batchMain.getByRole('button', { name: /添加循封|新建循封/ }).first().click();
      const loopModal = page.locator('dialog[open]').filter({ hasText: /添加循环封禁|新建循封/ }).first();
      await expect(loopModal).toBeVisible({ timeout: 8_000 });
      await loopModal.getByPlaceholder(/贴吧号|用户名|主页链接/).first().fill('tb.1.dusk');
      await loopModal.getByRole('button', { name: '3 天', exact: true }).click();
      await loopModal.getByLabel('封禁理由').fill('QA循封生命周期测试');
      await loopModal.getByRole('button', { name: '开始循封' }).click();
      await expect(loopModal).toBeHidden({ timeout: 10_000 });

      const loopsCreated = await apiGet<
        Array<{ id: string; portrait: string; status: string; executed_rounds: number }>
      >(page, `${base}/api/loop-bans`);
      const myLoop = loopsCreated.find((l) => l.portrait === 'tb.1.dusk');
      expect(myLoop).toBeTruthy();
      expect(myLoop?.status).toBe('active');
      const loopId = myLoop!.id;

      const loopRow = batchMain.locator('li').filter({ hasText: /暮色|tb\.1\.dusk/ }).first();
      await expect(loopRow).toBeVisible({ timeout: 8_000 });

      // 暂停
      await loopRow.getByRole('button', { name: /更多操作/ }).click();
      await page.locator('[role="menu"]').first().getByRole('menuitem', { name: '暂停' }).click();
      await expect
        .poll(async () => {
          const arr = await apiGet<Array<{ id: string; status: string }>>(page, `${base}/api/loop-bans`);
          return arr.find((l) => l.id === loopId)?.status;
        })
        .toBe('paused');

      // 恢复
      await loopRow.getByRole('button', { name: /更多操作/ }).click();
      await page.locator('[role="menu"]').first().getByRole('menuitem', { name: '恢复' }).click();
      await expect
        .poll(async () => {
          const arr = await apiGet<Array<{ id: string; status: string }>>(page, `${base}/api/loop-bans`);
          return arr.find((l) => l.id === loopId)?.status;
        })
        .toBe('active');

      // 立即续封一次
      const roundsBefore =
        (await apiGet<Array<{ id: string; executed_rounds: number }>>(page, `${base}/api/loop-bans`)).find(
          (l) => l.id === loopId,
        )?.executed_rounds ?? 0;
      await loopRow.getByRole('button', { name: /更多操作/ }).click();
      await page.locator('[role="menu"]').first().getByRole('menuitem', { name: /立即续封/ }).click();
      await expect
        .poll(async () => {
          const arr = await apiGet<Array<{ id: string; executed_rounds: number }>>(page, `${base}/api/loop-bans`);
          return arr.find((l) => l.id === loopId)?.executed_rounds ?? 0;
        })
        .toBeGreaterThan(roundsBefore);

      // 删除
      await loopRow.getByRole('button', { name: /更多操作/ }).click();
      await page.locator('[role="menu"]').first().getByRole('menuitem', { name: '删除' }).click();
      await confirmModal(page, /删除|移除|确定/);
      await expect
        .poll(async () => {
          const arr = await apiGet<Array<{ id: string }>>(page, `${base}/api/loop-bans`);
          return arr.some((l) => l.id === loopId);
        })
        .toBe(false);

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:D_batch_and_loop');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── E. ModHubView -> RulesView (Desktop + Mobile TestPanel) ─────────────
  test('E: 规则工坊（策略方案/吧规词库/文本清洗编辑持久化）+ 桌面端与移动端规则试跑', async ({
    page,
  }) => {
    test.setTimeout(120_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      const hubMain = await openModHubViaMine(page);
      await hubMain.getByRole('button', { name: /吧规与判定规则/ }).click();
      const rulesMain = page.locator('main[aria-label="规则与巡检"]');
      await expect(rulesMain).toBeVisible({ timeout: 10_000 });

      const tablist = rulesMain.getByRole('tablist').first();
      await expect(tablist.getByRole('tab', { name: /策略方案/ })).toBeVisible();
      await expect(tablist.getByRole('tab', { name: /吧规词库/ })).toBeVisible();
      await expect(tablist.getByRole('tab', { name: /文本清洗/ })).toBeVisible();

      // 吧规词库新增词条并验证后端持久化
      await tablist.getByRole('tab', { name: /吧规词库/ }).click();
      await rulesMain.getByRole('button', { name: '添加吧规' }).click();
      const loreDialog = page.locator('dialog[open]').last();
      await expect(loreDialog).toBeVisible({ timeout: 8_000 });
      await loreDialog.getByPlaceholder('例如：禁止引流').fill('QA实测引流黑词');
      await loreDialog.getByPlaceholder(/写清楚什么算违规/).fill('禁止发布 QA引流测试词 等引流广告');
      const kwInput = loreDialog.locator('input[placeholder*="关键词"], input[aria-label*="关键词"]').first();
      await kwInput.fill('QA引流测试词');
      await kwInput.press('Enter');
      await loreDialog.getByRole('button', { name: '保存' }).click();
      await expect(loreDialog).toBeHidden({ timeout: 8_000 });
      await expect(rulesMain.getByText('QA实测引流黑词')).toBeVisible({ timeout: 8_000 });

      const loreList = await apiGet<Array<{ title: string }>>(page, `${base}/api/rules/lore`);
      expect(loreList.some((l) => l.title === 'QA实测引流黑词')).toBe(true);

      // 文本清洗子页签验证渲染
      await tablist.getByRole('tab', { name: /文本清洗/ }).click();
      await expect(rulesMain.getByRole('button', { name: /新建清洗规则|新增|添加/ }).first()).toBeVisible({
        timeout: 8_000,
      });

      // 桌面端（1440×900）右侧常驻「规则试跑」TestPanel
      const testTextarea = rulesMain.locator('aside textarea').first();
      await expect(testTextarea).toBeVisible({ timeout: 8_000 });
      await testTextarea.fill('低价代练联系 QA引流测试词 薇伩 1-3-8-0-0-1-3-8-0-0-0');
      await rulesMain.locator('aside').getByRole('button', { name: /开始试跑|试跑/ }).first().click();
      await expect(rulesMain.locator('aside').getByText(/清洗后|命中|QA实测引流黑词/).first()).toBeVisible({
        timeout: 10_000,
      });

      // 移动端（390×844）验证顶部「试跑规则」标签切换打开 TestPanel 并执行试跑
      await page.setViewportSize({ width: 390, height: 844 });
      await page.waitForTimeout(300);
      const mobileTestTab = rulesMain.getByRole('tab', { name: /试跑规则/ });
      await expect(mobileTestTab).toBeVisible({ timeout: 8_000 });
      await mobileTestTab.click();
      const mobileTestSection = rulesMain.locator('section').filter({ hasText: '规则试跑' }).last();
      const mobileTextarea = mobileTestSection.locator('textarea').first();
      await expect(mobileTextarea).toBeVisible({ timeout: 8_000 });
      await mobileTextarea.fill('移动端试跑 QA引流测试词');
      await mobileTestSection.getByRole('button', { name: /试跑/ }).click();
      await expect(mobileTestSection.getByText(/清洗后|命中|QA实测引流黑词/).first()).toBeVisible({ timeout: 10_000 });

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:E_rules_desktop_mobile');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── F. SettingsView Moderation Audit & AI Permission Matrix ─────────────
  test('F: 设置中心操作记录审计（含封禁/解封记录与筛选）及 AI 助手权限矩阵切换持久化', async ({
    page,
  }) => {
    test.setTimeout(120_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      // 查询 tb.1.luna 的 user_id 并通过真实后端 API 执行一次封禁 + 解封以产生审计记录
      const lunaCard = await apiGet<{ user_id: number }>(page, `${base}/api/users/${FIXTURE_USER_PORTRAIT}/card`);
      await apiPost(page, `${base}/api/moderation/block`, {
        account_id: null,
        fids: [1001],
        target: FIXTURE_USER_PORTRAIT,
        day: 1,
        reason: 'QA审计日志测试',
        flag_mode: null,
        also_add_loop_ban: null,
        loop_interval_hours: null,
      });
      await apiPost(page, `${base}/api/moderation/unblock`, {
        account_id: null,
        fid: 1001,
        user_id: lunaCard.user_id,
        portrait: FIXTURE_USER_PORTRAIT,
      });

      // 从「吧务工作台 -> 操作记录与保护名单」跳转进入设置中心「操作记录」
      const hubMain = await openModHubViaMine(page);
      await hubMain.getByRole('button', { name: /操作记录与保护名单/ }).click();
      const settingsMain = page.locator('main[aria-label="设置"]');
      await expect(settingsMain).toBeVisible({ timeout: 10_000 });

      const auditApi = await apiGet<Array<{ id: string; action: string; actor: string }>>(
        page,
        `${base}/api/audit-logs?limit=200`,
      );
      expect(auditApi.some((a) => a.action.includes('block'))).toBe(true);
      await expect(settingsMain.locator('li').first()).toBeVisible({ timeout: 8_000 });
      await expect(settingsMain.locator('li').filter({ hasText: /封禁|解封/ }).first()).toBeVisible({ timeout: 8_000 });

      // 按来源筛选下拉框
      const actorSelect = settingsMain.getByLabel('按来源筛选');
      await expect(actorSelect).toBeVisible();
      await actorSelect.selectOption('user');
      await expect(settingsMain.locator('li').first()).toBeVisible();
      await actorSelect.selectOption('');

      // 切到「AI 助手与模型」测试权限矩阵（直接执行 / 需确认 / 禁止）切换并校验持久化
      await openSettingsSection(page, 'AI 助手');
      const permissionGroups = settingsMain.locator('[role="radiogroup"]').filter({ hasText: '直接执行' });
      expect(await permissionGroups.count()).toBeGreaterThanOrEqual(3);

      const targetGroup = permissionGroups.nth(1);
      await targetGroup.getByRole('radio', { name: '禁止' }).click();
      await expect(targetGroup.getByRole('radio', { name: '禁止' })).toHaveAttribute('aria-checked', 'true');
      await expect
        .poll(async () => {
          const cfg = await apiGet<{ permissions: Record<string, string> }>(page, `${base}/api/assistant/config`);
          return Object.values(cfg.permissions).includes('disabled');
        })
        .toBe(true);

      await targetGroup.getByRole('radio', { name: '直接执行' }).click();
      await expect(targetGroup.getByRole('radio', { name: '直接执行' })).toHaveAttribute('aria-checked', 'true');

      // 刷新页面确认持久生效
      await page.reload({ waitUntil: 'domcontentloaded' });
      await expect(page.locator(SELECTORS.activeMain).first()).toBeVisible({ timeout: 10_000 });
      await openSettingsSection(page, 'AI 助手');
      const groupsAfterReload = page.locator('main[aria-label="设置"] [role="radiogroup"]').filter({ hasText: '直接执行' });
      await expect(groupsAfterReload.nth(1).getByRole('radio', { name: '直接执行' })).toHaveAttribute(
        'aria-checked',
        'true',
        { timeout: 8_000 },
      );

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:F_settings_audit_ai');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── H1. Wave 5 Regression: AuditSection Undo/Whitelist + ForumView Delete/Restore + Zero Jargon ──
  test('H1: Wave 5 回归（操作记录撤销封禁与保护名单持久化 / 吧内删帖即时移除与回收站恢复 / 零技术黑话）', async ({
    page,
  }) => {
    test.setTimeout(150_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      // ── A. AuditSection 撤销封禁 & 保护名单增删持久化 (Bug #1) ──
      await apiPost(page, `${base}/api/moderation/block`, {
        account_id: null,
        fids: [1001],
        target: FIXTURE_USER_PORTRAIT,
        day: 3,
        reason: 'Wave5撤销封禁验证',
        flag_mode: null,
        also_add_loop_ban: null,
        loop_interval_hours: null,
      });
      const modBeforeUndo = await apiGet<{
        managed_forum_statuses: Array<{ fid: number; is_blocked: boolean }>;
      }>(page, `${base}/api/users/${FIXTURE_USER_PORTRAIT}/mod-status`);
      expect(modBeforeUndo.managed_forum_statuses.find((s) => s.fid === 1001)?.is_blocked).toBe(true);

      const hubMain = await openModHubViaMine(page);
      await hubMain.getByRole('button', { name: /操作记录与保护名单/ }).click();
      const settingsMain = page.locator('main[aria-label="设置"]');
      await expect(settingsMain).toBeVisible({ timeout: 10_000 });

      // 校验「操作记录 / 保护名单」分段切换
      const segGroup = settingsMain.getByRole('radiogroup', { name: '记录与保护切换' });
      await expect(segGroup.getByRole('radio', { name: '操作记录' })).toBeVisible();
      await expect(segGroup.getByRole('radio', { name: /保护名单/ })).toBeVisible();

      // 在「操作记录」中点击「撤销封禁」并通过自定义确认弹窗确认，验证用户真实解封
      const undoBanBtn = settingsMain.getByRole('button', { name: '撤销封禁' }).first();
      await expect(undoBanBtn).toBeVisible({ timeout: 10_000 });
      await undoBanBtn.click();
      await confirmModal(page, '撤销封禁');

      await expect
        .poll(async () => {
          const st = await apiGet<{
            managed_forum_statuses: Array<{ fid: number; is_blocked: boolean }>;
          }>(page, `${base}/api/users/${FIXTURE_USER_PORTRAIT}/mod-status`);
          return st.managed_forum_statuses.find((s) => s.fid === 1001)?.is_blocked;
        })
        .toBe(false);
      const blocksAfterUndo = await apiGetItems<{ portrait: string }>(
        page,
        `${base}/api/forums/1001/blocks?page=1`,
      );
      expect(blocksAfterUndo.some((b) => b.portrait === FIXTURE_USER_PORTRAIT)).toBe(false);

      // 切换到「保护名单」：加入白名单 -> 刷新重进校验持久化 -> 移出并校验持久化
      await segGroup.getByRole('radio', { name: /保护名单/ }).click();
      const wlInput = settingsMain.getByLabel('添加保护名单用户');
      await expect(wlInput).toBeVisible({ timeout: 8_000 });
      await wlInput.fill('tb.1.dusk');
      await settingsMain.getByRole('button', { name: '加入保护名单' }).click();
      const duskRow = settingsMain.locator('li').filter({ hasText: /暮色|tb\.1\.dusk/ }).first();
      await expect(duskRow).toBeVisible({ timeout: 10_000 });

      // 刷新页面后重新进入「操作记录与保护名单 -> 保护名单」，验证持久化
      await page.reload({ waitUntil: 'domcontentloaded' });
      await expect(page.locator(SELECTORS.activeMain).first()).toBeVisible({ timeout: 10_000 });
      const hubReloaded = await openModHubViaMine(page);
      await hubReloaded.getByRole('button', { name: /操作记录与保护名单/ }).click();
      const settingsReloaded = page.locator('main[aria-label="设置"]');
      await expect(settingsReloaded).toBeVisible({ timeout: 10_000 });
      await settingsReloaded.getByRole('radiogroup', { name: '记录与保护切换' }).getByRole('radio', { name: /保护名单/ }).click();
      const duskRowReloaded = settingsReloaded.locator('li').filter({ hasText: /暮色|tb\.1\.dusk/ }).first();
      await expect(duskRowReloaded).toBeVisible({ timeout: 10_000 });

      // 移出保护名单并校验 UI 与后端
      await duskRowReloaded.getByRole('button', { name: '移出' }).click();
      await confirmModal(page, '移出');
      await expect(settingsReloaded.locator('li').filter({ hasText: /暮色|tb\.1\.dusk/ })).toHaveCount(0, {
        timeout: 8_000,
      });
      await expect
        .poll(async () => {
          const card = await apiGet<{ local_note?: { is_whitelisted?: boolean } | null }>(
            page,
            `${base}/api/users/tb.1.dusk/card`,
          );
          return card.local_note?.is_whitelisted ?? false;
        })
        .toBe(false);

      // ── B. ForumView 三点菜单删帖即时移除 + 刷新后保持移除 + 回收站恢复后重现 (Bug #2) ──
      await navigateToPage(page, 'home');
      const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
      const firstCard = forumMain.locator('article').first();
      const deletedTitle = ((await firstCard.locator('h3 [role="button"]').first().textContent()) ?? '').trim();
      expect(deletedTitle.length).toBeGreaterThan(0);

      await firstCard.getByRole('button', { name: '更多操作' }).click();
      await page.locator('[role="menu"]').first().getByRole('menuitem', { name: /删除整帖/ }).click();
      await confirmModal(page, /删除整帖/);

      // 无需刷新，立即从帖子列表消失
      await expect(forumMain.locator('article').filter({ hasText: deletedTitle })).toHaveCount(0, {
        timeout: 10_000,
      });

      // 移开指针避免重载瞬间的旧缓存行触发悬停预取，然后刷新页面确认仍已移除
      await page.mouse.move(0, 0);
      await page.waitForTimeout(350);
      await page.reload({ waitUntil: 'domcontentloaded' });
      await expect(page.locator(SELECTORS.activeMain).first()).toBeVisible({ timeout: 10_000 });
      const existingForumAfterReload = page.locator(`main[aria-label="${FIXTURE_FORUM_NAME}吧"]`);
      let forumAfterReload = existingForumAfterReload;
      if (!(await existingForumAfterReload.isVisible().catch(() => false))) {
        await navigateToPage(page, 'home');
        forumAfterReload = await openForum(page, FIXTURE_FORUM_NAME);
      }
      await expect(forumAfterReload.locator('article').filter({ hasText: deletedTitle })).toHaveCount(0, {
        timeout: 8_000,
      });

      // 打开「更多管理 -> 回收站」，验证被删主题出现并执行恢复
      const tabGroup = forumAfterReload.getByRole('radiogroup', { name: '贴吧内容' });
      await tabGroup.getByRole('radio', { name: '更多管理' }).click();
      await expect(forumAfterReload.getByRole('radio', { name: '回收站' })).toBeVisible({ timeout: 8_000 });
      const recycleRow = forumAfterReload.locator('li').filter({ hasText: deletedTitle }).first();
      await expect(recycleRow).toBeVisible({ timeout: 10_000 });
      await recycleRow.locator('input[type="checkbox"]').check();
      await forumAfterReload.getByRole('button', { name: /批量恢复/ }).click();
      await confirmModal(page, '确认恢复');
      await expect(forumAfterReload.getByText(/已恢复|恢复完成/).first()).toBeVisible({ timeout: 10_000 });

      // 切回「帖子」页签（必要时触发刷新），验证恢复的主题重新出现
      await tabGroup.getByRole('radio', { name: '帖子' }).click();
      const restoredVisible = await forumAfterReload
        .locator('article')
        .filter({ hasText: deletedTitle })
        .first()
        .isVisible({ timeout: 4_000 })
        .catch(() => false);
      if (!restoredVisible) {
        await page.reload({ waitUntil: 'domcontentloaded' });
        await expect(page.locator(SELECTORS.activeMain).first()).toBeVisible({ timeout: 10_000 });
        const existingForumAfterRestore = page.locator(`main[aria-label="${FIXTURE_FORUM_NAME}吧"]`);
        let forumAfterRestore = existingForumAfterRestore;
        if (!(await existingForumAfterRestore.isVisible().catch(() => false))) {
          await navigateToPage(page, 'home');
          forumAfterRestore = await openForum(page, FIXTURE_FORUM_NAME);
        }
        const postTabAfterReload = forumAfterRestore.getByRole('radiogroup', { name: '贴吧内容' }).getByRole('radio', { name: '帖子' });
        if (await postTabAfterReload.isVisible().catch(() => false)) {
          await postTabAfterReload.click();
        }
        await expect(forumAfterRestore.locator('article').filter({ hasText: deletedTitle }).first()).toBeVisible({
          timeout: 10_000,
        });
      } else {
        await expect(forumAfterReload.locator('article').filter({ hasText: deletedTitle }).first()).toBeVisible({
          timeout: 10_000,
        });
      }

      // ── E. 零技术黑话校验（ForumMoreAdmin & ThreadExportModal，严禁出现 JSON） ──
      const activeForum = page.locator(`main[aria-label="${FIXTURE_FORUM_NAME}吧"]`);
      await activeForum.getByRole('radiogroup', { name: '贴吧内容' }).getByRole('radio', { name: '更多管理' }).click();
      await activeForum.getByRole('radio', { name: '工作量统计' }).click();
      await expect(activeForum.getByRole('button', { name: '导出表格' })).toBeVisible({ timeout: 8_000 });
      await expect(activeForum.getByRole('button', { name: '导出数据文件' })).toBeVisible({ timeout: 8_000 });
      const statsAreaText = (await activeForum.innerText()) ?? '';
      expect(statsAreaText, 'ForumMoreAdmin 工作量统计不得出现技术黑话 JSON').not.toMatch(/\bJSON\b/i);

      await activeForum.getByRole('radiogroup', { name: '贴吧内容' }).getByRole('radio', { name: '帖子' }).click();
      const threadMain = await openThread(page);
      await threadMain.getByRole('button', { name: '更多操作', exact: true }).first().click();
      await page.locator('[role="menu"]').first().getByRole('menuitem', { name: /离线存档 \/ 导出帖子/ }).click();
      const exportModal = page.locator('dialog[open]').filter({ hasText: '导出帖子存档' }).first();
      await expect(exportModal).toBeVisible({ timeout: 8_000 });
      await expect(exportModal.getByRole('radio', { name: '完整数据备份' })).toBeVisible();
      const exportModalText = (await exportModal.innerText()) ?? '';
      expect(exportModalText, 'ThreadExportModal 不得出现技术黑话 JSON').not.toMatch(/\bJSON\b/i);
      await exportModal.getByRole('button', { name: '关闭' }).last().click();
      await expect(exportModal).toBeHidden({ timeout: 8_000 });

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:H1_wave5_audit_delete_jargon');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── H2. Wave 5 Regression: ProfileDrawer Multi-Hop Isolation & ModeratePanel "停循封" ──
  test('H2: Wave 5 回归（个人档案跨人跳转状态隔离 P0-2 + 仅循封中「停循封」语义闭环 P1-2）', async ({
    page,
  }) => {
    test.setTimeout(120_000);
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      const health = attachHealthTracker(page);
      await waitForAppReady(page, base);

      // ── C. ProfileDrawer 跨人跳转状态隔离 (P0-2) ──
      const drawerA = await openTargetProfileFromForum(page);
      const nameA = ((await drawerA.getByRole('heading', { level: 3 }).first().textContent()) ?? '').trim();
      await drawerA.getByRole('button', { name: '管理 / 封禁' }).first().click();
      const modPanelA = drawerA.locator('section.card').filter({ hasText: '管理 / 封禁' }).first();
      await expect(modPanelA).toBeVisible({ timeout: 10_000 });

      // 在用户 A 的管理面板里填写自定义理由、选 30 天、打开自动续封、勾选全部可封的吧
      const selectAllA = modPanelA.getByLabel('选择全部可封的吧');
      if (await selectAllA.isVisible().catch(() => false)) {
        await selectAllA.check();
      }
      await modPanelA.getByRole('button', { name: '30 天', exact: true }).click();
      await modPanelA.getByLabel('封禁理由').fill('用户A专属封禁理由');
      await modPanelA.getByRole('switch', { name: '到期自动续封' }).click();
      await expect(modPanelA.getByLabel('封禁理由')).toHaveValue('用户A专属封禁理由');
      await expect(modPanelA.getByRole('switch', { name: '到期自动续封' })).toHaveAttribute('aria-checked', 'true');

      // 在同一抽屉内跳转到另一位非本人用户 B（优先从「关注」或「粉丝」列表跳；若为空则通过万能直达切换至暮色）
      let jumpedViaList = false;
      for (const tabLabel of ['关注', '粉丝'] as const) {
        await drawerA
          .getByRole('radiogroup', { name: '用户档案页签' })
          .getByRole('radio', { name: tabLabel, exact: true })
          .click();
        const otherPersonBtn = drawerA
          .locator('ul li')
          .filter({ hasNotText: '林间拾光' })
          .locator('button')
          .first();
        if (await otherPersonBtn.isVisible({ timeout: 2_500 }).catch(() => false)) {
          await otherPersonBtn.click();
          jumpedViaList = true;
          break;
        }
      }
      if (!jumpedViaList) {
        await openProfileBySearch(page, '暮色');
      }

      const drawerB = page.locator(SELECTORS.profileDrawer);
      await expect(drawerB).toBeVisible({ timeout: 10_000 });
      await expect
        .poll(async () => ((await drawerB.getByRole('heading', { level: 3 }).first().textContent()) ?? '').trim())
        .not.toBe(nameA);

      // 切到用户 B 的「管理 / 封禁」，断言理由/天数/循封开关/多吧勾选全部干净重置，无用户 A 泄漏
      const manageBtnB = drawerB.getByRole('button', { name: '管理 / 封禁' }).first();
      await expect(manageBtnB).toBeVisible({ timeout: 10_000 });
      await manageBtnB.click();
      const modPanelB = drawerB.locator('section.card').filter({ hasText: '管理 / 封禁' }).first();
      await expect(modPanelB).toBeVisible({ timeout: 10_000 });
      await expect(modPanelB.getByLabel('封禁理由')).toHaveValue('');
      await expect(modPanelB.getByRole('switch', { name: '到期自动续封' })).toHaveAttribute('aria-checked', 'false');
      const selectAllB = modPanelB.getByLabel('选择全部可封的吧');
      if (await selectAllB.isVisible().catch(() => false)) {
        expect(await selectAllB.isChecked(), '跨人跳转后不得泄漏用户 A 的全选贴吧状态').toBe(false);
      }
      await closeProfile(page, 'button');

      // ── D. ModeratePanel 仅「循封中」且未封禁时的「停循封」语义闭环 (P1-2) ──
      await apiPost(page, `${base}/api/loop-bans`, {
        account_id: null,
        fid: 1001,
        target: 'tb.1.dusk',
        day: 3,
        interval_hours: null,
        reason: 'Wave5停循封语义验证',
        total_rounds: null,
        run_immediately: false,
      });

      const duskStatusBefore = await apiGet<{
        managed_forum_statuses: Array<{ fid: number; is_blocked: boolean; loop_ban_task_id: string | null }>;
      }>(page, `${base}/api/users/tb.1.dusk/mod-status`);
      const duskCityBefore = duskStatusBefore.managed_forum_statuses.find((s) => s.fid === 1001);
      expect(duskCityBefore?.is_blocked, 'run_immediately=false 时应处于未封禁态').toBe(false);
      expect(duskCityBefore?.loop_ban_task_id, '应关联活跃的循封任务 ID').toBeTruthy();

      const duskDrawer = await openProfileBySearch(page, '暮色');
      await duskDrawer.getByRole('button', { name: '管理 / 封禁' }).first().click();
      const duskModPanel = duskDrawer.locator('section.card').filter({ hasText: '管理 / 封禁' }).first();
      await expect(duskModPanel).toBeVisible({ timeout: 10_000 });

      const duskCityRow = duskModPanel.locator('li').filter({ hasText: '城市漫游吧' });
      await expect(duskCityRow.getByText('循封中')).toBeVisible({ timeout: 10_000 });
      await expect(duskCityRow.getByText(/封禁中/)).toHaveCount(0);

      const stopLoopBtn = duskCityRow.getByRole('button', { name: '停循封', exact: true });
      await expect(stopLoopBtn).toBeVisible({ timeout: 8_000 });
      await expect(duskCityRow.getByRole('button', { name: '解封', exact: true })).toHaveCount(0);

      await stopLoopBtn.click();
      const stopDialog = page.locator('dialog[open]').last();
      await expect(stopDialog).toBeVisible({ timeout: 8_000 });
      await expect(stopDialog).toContainText('暂停在城市漫游吧的循环封禁');
      await stopDialog.getByRole('button', { name: '暂停循封' }).click();

      await expect(duskCityRow.getByText('正常')).toBeVisible({ timeout: 10_000 });
      await expect(duskCityRow.getByRole('button', { name: '停循封', exact: true })).toHaveCount(0);

      await expect
        .poll(async () => {
          const loops = await apiGet<Array<{ id: string; status: string }>>(page, `${base}/api/loop-bans`);
          return loops.find((l) => l.id === duskCityBefore!.loop_ban_task_id)?.status;
        })
        .toBe('paused');

      await closeProfile(page, 'button');

      await syncNativeDialogCalls(page, health);
      health.assertClean('moderation_e2e:H2_wave5_isolation_stoploop');
    } finally {
      if (srv) await srv.stop();
    }
  });

  // ── G. Moderation Visual Verification Screenshots (/tmp/tp-mod-shots/) ──
  test('G: 采集吧务全套视觉验收截图（desktop-light 1440x900 / mobile-light 390x844 / mobile-dark 390x844）', async ({
    browser,
  }) => {
    test.setTimeout(180_000);
    fs.mkdirSync(SHOTS_DIR, { recursive: true });
    let srv: FreshServerHandle | null = null;
    try {
      srv = await startFreshServer();
      const base = srv.url;
      await seedForScreenshots(base);

      const profiles: Array<{
        tag: 'desktop-light' | 'mobile-light' | 'mobile-dark';
        viewport: { width: number; height: number };
        isMobile: boolean;
        colorScheme: 'light' | 'dark';
      }> = [
        { tag: 'desktop-light', viewport: { width: 1440, height: 900 }, isMobile: false, colorScheme: 'light' },
        { tag: 'mobile-light', viewport: { width: 390, height: 844 }, isMobile: true, colorScheme: 'light' },
        { tag: 'mobile-dark', viewport: { width: 390, height: 844 }, isMobile: true, colorScheme: 'dark' },
      ];

      for (const p of profiles) {
        const ctx = await browser.newContext({
          viewport: p.viewport,
          isMobile: p.isMobile,
          hasTouch: p.isMobile,
          colorScheme: p.colorScheme,
        });
        await ctx.addInitScript((scheme) => {
          window.localStorage.setItem('tp.disclaimer.accepted.v1', '1');
          window.localStorage.setItem('tieba-prime:disclaimer-accepted:v1', '1');
          window.localStorage.setItem('tieba-prime.theme', scheme);
          window.localStorage.setItem('tp.theme', scheme);
        }, p.colorScheme);
        const page = await ctx.newPage();
        try {
          await waitForAppReady(page, base);
          if (p.colorScheme === 'dark') {
            await page.evaluate(() => document.documentElement.classList.add('dark'));
          } else {
            await page.evaluate(() => document.documentElement.classList.remove('dark'));
          }

          const snap = async (name: string) => {
            await page.waitForTimeout(250);
            await page.screenshot({ path: path.join(SHOTS_DIR, `${p.tag}__${name}.png`) });
          };

          // 1. ForumView 5 个吧务管理页签
          const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
          const tabGroup = forumMain.getByRole('radiogroup', { name: '贴吧内容' });
          for (const [label, slug] of [
            ['封禁中', 'forum-banlist'],
            ['申诉', 'forum-appeals'],
            ['日志', 'forum-logs'],
            ['巡检', 'forum-patrol'],
            ['更多管理', 'forum-more-mgmt'],
          ] as const) {
            await tabGroup.getByRole('radio', { name: label }).click();
            await page.waitForTimeout(350);
            await snap(slug);
          }

          // 2. ProfileDrawer: moderate-before / moderate-after / notes / dossier
          await tabGroup.getByRole('radio', { name: '帖子' }).click();
          const drawer = await openTargetProfileFromForum(page);
          await drawer.getByRole('button', { name: '管理 / 封禁' }).first().click();
          await expect(drawer.locator('section.card').filter({ hasText: '管理 / 封禁' }).first()).toBeVisible({
            timeout: 8_000,
          });
          await snap('profile-moderate-before');

          const lunaCard = await apiGet<{ user_id: number }>(page, `${base}/api/users/${FIXTURE_USER_PORTRAIT}/card`);
          await apiPost(page, `${base}/api/moderation/block`, {
            account_id: null,
            fids: [1001],
            target: FIXTURE_USER_PORTRAIT,
            day: 3,
            reason: '截图演示封禁态',
            flag_mode: null,
            also_add_loop_ban: null,
            loop_interval_hours: null,
          });
          await closeProfile(page, 'button');
          const drawer2 = await openTargetProfileFromForum(page);
          await drawer2.getByRole('button', { name: '管理 / 封禁' }).first().click();
          await expect(drawer2.getByText(/封禁中/).first()).toBeVisible({ timeout: 8_000 });
          await snap('profile-moderate-after');

          await apiPost(page, `${base}/api/moderation/unblock`, {
            account_id: null,
            fid: 1001,
            user_id: lunaCard.user_id,
            portrait: FIXTURE_USER_PORTRAIT,
          });

          await drawer2.getByRole('radio', { name: '备注' }).click();
          await page.waitForTimeout(300);
          await snap('profile-notes');

          await drawer2.getByRole('radio', { name: /查成分/ }).click();
          await page.waitForTimeout(600);
          await snap('profile-dossier');
          await closeProfile(page, 'button');

          // 3. ModHubView
          const hubMain = await openModHubViaMine(page);
          await snap('modhub');

          // 4. InboxView
          await hubMain.getByRole('button', { name: /巡检待审/ }).click();
          await expect(page.locator('main[aria-label="待审箱"]')).toBeVisible({ timeout: 8_000 });
          await snap('inbox');

          // 5. BatchView (batch & loop)
          const hubMain2 = await openModHubViaMine(page);
          await hubMain2.getByRole('button', { name: /批量封禁与循封/ }).click();
          const batchMain = page.locator('main[aria-label="批量与循封"]');
          await expect(batchMain).toBeVisible({ timeout: 8_000 });
          await snap('batch-ban');
          await batchMain.getByRole('radio', { name: /循环封禁/ }).click();
          await page.waitForTimeout(250);
          await snap('batch-loop');

          // 6. RulesView (main + mobile TestPanel)
          const hubMain3 = await openModHubViaMine(page);
          await hubMain3.getByRole('button', { name: /吧规与判定规则/ }).click();
          const rulesMain = page.locator('main[aria-label="规则与巡检"]');
          await expect(rulesMain).toBeVisible({ timeout: 8_000 });
          await snap('rules-main');
          if (p.isMobile) {
            const mobileTestTab = rulesMain.getByRole('tab', { name: /试跑规则/ });
            if (await mobileTestTab.isVisible().catch(() => false)) {
              await mobileTestTab.click();
              await page.waitForTimeout(250);
              await snap('rules-mobile-testpanel');
            }
          }

          // 7. SettingsView (audit + ai-permissions)
          const hubMain4 = await openModHubViaMine(page);
          await hubMain4.getByRole('button', { name: /操作记录与保护名单/ }).click();
          await expect(page.locator('main[aria-label="设置"]')).toBeVisible({ timeout: 8_000 });
          await page.waitForTimeout(300);
          await snap('settings-audit');

          await openSettingsSection(page, 'AI 助手');
          await page.waitForTimeout(250);
          const aiPermJump = page.locator('main[aria-label="设置"]').getByRole('button', { name: '助手权限' }).first();
          if (await aiPermJump.isVisible().catch(() => false)) {
            await aiPermJump.click();
            await page.waitForTimeout(300);
          }
          await snap('settings-ai-permissions');
        } finally {
          await ctx.close();
        }
      }
    } finally {
      if (srv) await srv.stop();
    }
  });
});

async function seedForScreenshots(base: string): Promise<void> {
  const cardRes = await fetch(`${base}/api/users/tb.1.dusk/card`).catch(() => null);
  const cardJson = cardRes ? ((await cardRes.json()) as { data?: { user_id?: number } }) : null;
  const uid = cardJson?.data?.user_id ?? 200102;
  await fetch(`${base}/api/moderation/block`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      account_id: null,
      fids: [1001],
      target: 'tb.1.dusk',
      day: 1,
      reason: '截图演示审计',
      flag_mode: null,
      also_add_loop_ban: null,
      loop_interval_hours: null,
    }),
  }).catch(() => {});
  await fetch(`${base}/api/moderation/unblock`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      account_id: null,
      fid: 1001,
      user_id: uid,
      portrait: 'tb.1.dusk',
    }),
  }).catch(() => {});
  await fetch(`${base}/api/patrol/trigger/1001`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: '{}',
  }).catch(() => {});
  await fetch(`${base}/api/loop-bans`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      account_id: null,
      fid: 1001,
      target: 'tb.1.dusk',
      day: 3,
      interval_hours: null,
      reason: '截图演示循封',
      total_rounds: null,
      run_immediately: false,
    }),
  }).catch(() => {});
}
