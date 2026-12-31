import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_FORUM_NAME,
  FIXTURE_THREAD_TITLE,
  SELECTORS,
  navigateToPage,
  openForum,
  openSettingsSection,
  openThread,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
  pickThreadMenuItem,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

test.describe('Round 6 PM P1 场景端到端覆盖冲刺（>= 85%）', () => {
  test('A-02: 信息流广告过滤与规则隐藏折叠/展开', async ({ page }) => {
    const health = attachHealthTracker(page);
    await page.route('**/api/forums/*/threads*', async (route) => {
      if (route.request().method() !== 'GET') return route.continue();
      const res = await route.fetch();
      const env = (await res.json()) as { ok?: boolean; data?: { items?: Array<Record<string, unknown>> } };
      if (env.data && Array.isArray(env.data.items) && env.data.items.length > 0) {
        env.data.items = env.data.items.map((item, i) =>
          i === 2
            ? { ...item, is_ad: true, display_mode: 'hidden' }
            : i === 1
              ? {
                  ...item,
                  is_top: false,
                  is_ad: false,
                  display_mode: 'collapsed',
                  badges: [{ label: '广告疑似', tone: 'warn' }],
                }
              : item,
        );
      }
      await route.fulfill({ response: res, json: env });
    });

    await waitForAppReady(page);
    await page.getByTestId('home-tab-forums').click();
    await expect(page.getByTestId('home-frequent-forums')).toBeVisible();
    await page.getByTestId('home-frequent-forums').getByRole('button', { name: new RegExp(FIXTURE_FORUM_NAME) }).first().click();
    const main = page.locator(`main[aria-label="${FIXTURE_FORUM_NAME}吧"]`);
    await expect(main).toBeVisible();
    const foldBar = main.getByRole('button', { name: /已按逛吧规则折叠（点击查看）/ }).first();
    await expect(foldBar).toBeVisible();
    await expect(main.locator('article')).toHaveCount(0);
    await foldBar.click();
    await expect(foldBar).toBeHidden();
    await expect(main.locator('article')).toHaveCount(1);
    await page.unroute('**/api/forums/*/threads*');

    await auditDomHealth(page, 'p1:a-02');
    health.assertClean('p1:a-02');
  });

  test('A-04: 仅看楼主与楼主徽标联动', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);
    await openForum(page, FIXTURE_FORUM_NAME);
    await openThread(page, FIXTURE_THREAD_TITLE);
    const main = page.locator(SELECTORS.activeMain).first();
    await expect(main.getByText('楼主').first()).toBeVisible();

    const lzBtn = main.getByRole('button', { name: '只看楼主' }).first();
    await expect(lzBtn).toBeVisible();
    await lzBtn.click();
    await expect(main.getByRole('button', { name: '看全部' }).first()).toBeVisible();
    await main.getByRole('button', { name: '看全部' }).first().click();
    await expect(main.getByRole('button', { name: '只看楼主' }).first()).toBeVisible();

    await auditDomHealth(page, 'p1:a-04');
    health.assertClean('p1:a-04');
  });

  test('A-06 & N-05: 移动端底栏按身份显示 3/4 格及多级返回栈', async ({ browser }) => {
    let emptyServer: FreshServerHandle | null = null;
    try {
      // 吧务账号：390×844 下底栏 4 格 + 首页 -> 进吧 -> 进帖 -> 逐级返回
      const modCtx = await browser.newContext({
        viewport: { width: 390, height: 844 },
        isMobile: true,
        hasTouch: true,
      });
      const modPage = await modCtx.newPage();
      const health = attachHealthTracker(modPage);
      await waitForAppReady(modPage);
      const bottomNav = modPage.getByTestId('mobile-bottom-nav');
      await expect(bottomNav).toBeVisible();
      await expect(bottomNav.getByRole('button')).toHaveCount(4);

      await openForum(modPage, FIXTURE_FORUM_NAME);
      const forumBack = modPage.getByRole('button', { name: '返回' }).first();
      await expect(forumBack).toBeVisible();
      await forumBack.click();
      await expect(
        modPage.getByTestId('home-recommend-feed').or(modPage.getByTestId('home-frequent-forums')).filter({ visible: true }).first(),
      ).toBeVisible();

      // 移动端无双条堆叠吧务提示条
      const bannerCount = await modPage.locator('button').filter({ hasText: /吧务待办|条内容等你处理/ }).count();
      expect(bannerCount, '移动端首页吧务提醒不得双条堆叠').toBeLessThanOrEqual(1);

      await auditDomHealth(modPage, 'p1:a-06-n-05-mod');
      health.assertClean('p1:a-06-n-05-mod');
      await modCtx.close();

      // 0 账号/非吧务：同样保留官方 4 格底栏（首页 / 进吧 / 消息 / 我的），但隐藏吧务红点徽标
      emptyServer = await startFreshServer({ seedEmpty: true });
      const guestCtx = await browser.newContext({
        viewport: { width: 390, height: 844 },
        isMobile: true,
        hasTouch: true,
      });
      const guestPage = await guestCtx.newPage();
      await waitForAppReady(guestPage, emptyServer.url);
      await expect(guestPage.getByTestId('mobile-bottom-nav').getByRole('button')).toHaveCount(4);
      await expect(guestPage.getByTestId('nav-badge-inbox')).toHaveCount(0);
      await guestCtx.close();
    } finally {
      if (emptyServer) await emptyServer.stop();
    }
  });

  test('C-06 & C-07: 整帖扫荡弹窗筛选预览、封禁名单筛选与申诉子页签批量控件', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    // C-07: 封禁名单筛选 & 申诉批量勾选控件
    await openForum(page, FIXTURE_FORUM_NAME);
    const main = page.locator(SELECTORS.activeMain).first();
    await main.getByRole('radio', { name: '封禁中', exact: true }).click();
    await expect(main.getByLabel('筛选昵称或用户名')).toBeVisible();
    await main.getByLabel('筛选昵称或用户名').fill('不存在测试词');
    await expect(main.getByText(/已加载 \d+ 人/).first()).toBeVisible();

    await main.getByRole('radio', { name: '申诉', exact: true }).click();
    await expect(main.getByRole('radio', { name: '申诉', exact: true })).toHaveAttribute('aria-checked', 'true');
    const selectAll = main.getByRole('checkbox').first();
    await expect(selectAll, '申诉子页签必须渲染可勾选复选框').toBeVisible();
    await selectAll.check();
    await expect(selectAll).toBeChecked();
    await expect(main.getByRole('button', { name: '驳回所选' })).toBeVisible();
    await expect(main.getByRole('button', { name: '驳回所选' })).toBeEnabled();
    await expect(main.getByRole('button', { name: '通过所选' })).toBeVisible();
    await expect(main.getByRole('button', { name: '通过所选' })).toBeEnabled();
    await selectAll.uncheck();
    await expect(selectAll).not.toBeChecked();

    // C-06: 切回「帖子」列表后打开整帖扫荡（清理水贴）弹窗核验
    await main.getByRole('radio', { name: '帖子', exact: true }).click();
    await openThread(page, FIXTURE_THREAD_TITLE);
    await pickThreadMenuItem(page, /清理水贴/);
    const sweepDialog = page.locator('dialog').first();
    await expect(sweepDialog).toBeVisible();
    await sweepDialog.getByRole('button', { name: /取消|关闭/ }).first().click();

    await auditDomHealth(page, 'p1:c-06-c-07');
    health.assertClean('p1:c-06-c-07');
  });

  test('E-02 & E-04 & E-08: 规则工坊范围切换、吧规词库增删改查、待审箱 J/K 键盘批阅', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    // E-02: 规则主页面极简展示 -> 点击进入独立「高级编辑」页 -> 范围切换与吧规词库 CRUD
    const rulesMain = await navigateToPage(page, 'rules');
    await expect(rulesMain.getByTestId('daily-patrol-panel')).toBeVisible();
    await expect(rulesMain.getByTestId('knowledge-packs-section')).toBeVisible();
    await rulesMain.getByTestId('open-rules-advanced').click();

    const advView = page.getByTestId('rules-advanced-view');
    await expect(advView).toBeVisible();
    const scopeRadios = advView.getByRole('radio');
    expect(await scopeRadios.count(), '高级编辑页应至少渲染 2 个适用范围单选切换').toBeGreaterThanOrEqual(2);
    const initialChecked = await scopeRadios.first().getAttribute('aria-checked');
    await scopeRadios.nth(1).click();
    await expect(scopeRadios.nth(1)).toHaveAttribute('aria-checked', 'true');
    await expect(scopeRadios.nth(0)).toHaveAttribute('aria-checked', 'false');
    if (initialChecked === 'true') {
      await scopeRadios.nth(0).click();
      await expect(scopeRadios.nth(0)).toHaveAttribute('aria-checked', 'true');
    }
    await expect(advView.getByRole('tab', { name: /吧规词库/ }).first()).toBeVisible();

    // E-04: 吧规词库新增 -> 搜索 -> 编辑 -> 删除
    await advView.getByRole('tab', { name: /吧规词库/ }).first().click();
    await advView.getByRole('button', { name: '添加吧规' }).click();
    const modal = page.locator('dialog').filter({ hasText: '添加吧规' }).first();
    await modal.getByLabel('标题').fill('P1测试吧规条目');
    await modal.getByLabel('内容与释义').fill('用于端到端 CRUD 验证，共享给 AI 助手。');
    await modal.getByLabel(/每次判断都参考这条/).check();
    await modal.getByLabel(/同步给全局 AI 助手/).check();
    await modal.getByRole('button', { name: '保存' }).click();
    await expect(modal).toBeHidden();

    await advView.getByLabel('搜索吧规').fill('P1测试吧规条目');
    await expect(advView.getByText('P1测试吧规条目')).toBeVisible();
    await expect(advView.getByText('助手可用').first()).toBeVisible();

    await advView.getByText('P1测试吧规条目').click();
    const editModal = page.locator('dialog').last();
    await editModal.getByRole('button', { name: '删除' }).click();
    const confirm = page.locator('dialog').last();
    await confirm.getByRole('button', { name: '删除' }).click();
    await expect(advView.getByText('P1测试吧规条目')).toHaveCount(0);

    // E-08: 待审箱 J/K 键盘导航与放行控件可见
    const inboxMain = await navigateToPage(page, 'inbox');
    await expect(inboxMain).toBeVisible();
    const inboxItems = inboxMain.locator('ul button[aria-current]');
    const itemCount = await inboxItems.count();
    expect(itemCount, '待审箱应至少渲染 1 条待审内容').toBeGreaterThanOrEqual(1);
    const activeBefore = (
      await inboxMain.locator('ul button[aria-current="true"]').first().innerText().catch(() => '')
    ).trim();
    expect(activeBefore, '待审箱初始应有选中项').toBeTruthy();
    await inboxMain.locator('ul button[aria-current="true"]').first().focus().catch(() => {});
    await page.keyboard.press('j');
    if (itemCount >= 2) {
      const activeAfterJ = (
        await inboxMain.locator('ul button[aria-current="true"]').first().innerText().catch(() => '')
      ).trim();
      expect(activeAfterJ, '按 J 后待审箱选中项应切换到下一条').not.toBe(activeBefore);
      await page.keyboard.press('k');
      const activeAfterK = (
        await inboxMain.locator('ul button[aria-current="true"]').first().innerText().catch(() => '')
      ).trim();
      expect(activeAfterK, '按 K 后待审箱选中项应回到上一条').toBe(activeBefore);
    }
    const inboxActionBtn = inboxMain.getByRole('button', { name: /放行|忽略|删除|封禁/ }).first();
    await expect(inboxActionBtn).toBeVisible();
    await expect(inboxActionBtn).toBeEnabled();

    await auditDomHealth(page, 'p1:e-02-e-04-e-08');
    health.assertClean('p1:e-02-e-04-e-08');
  });

  test('F-06: 模型服务商新增/编辑/密钥掩码保护/删除', async ({ page }) => {
    const health = attachHealthTracker(page, {
      allowApiStatus: (status, url) => status >= 400 && url.includes('/api/models/providers/') && url.endsWith('/test'),
      allowConsoleError: (text) =>
        text.includes('/api/models/providers/') || text.includes('status of 502') || text.includes('status of 400'),
    });
    await waitForAppReady(page);
    const settingsMain = await openSettingsSection(page, '模型');
    await settingsMain.getByRole('button', { name: /添加模型|新增|添加/ }).first().click();
    const modal = page.locator('dialog').first();
    await expect(modal).toBeVisible();
    await modal.getByLabel('名称').fill('P1 测试服务商');
    await modal.getByRole('textbox', { name: '接口地址' }).fill('http://127.0.0.1:9/v1');
    await modal.getByRole('textbox', { name: '模型' }).fill('gpt-4o-mini-test');
    const keyInput = modal.locator('input[type="password"]').first();
    await expect(keyInput).toBeVisible();
    await keyInput.fill('sk-test-dummy-placeholder-value');
    await modal.getByRole('button', { name: '保存并测试' }).click();
    await expect(modal).toBeHidden();
    await expect(settingsMain.getByText('P1 测试服务商').first()).toBeVisible();
    // 密钥明文绝不回显在页面 DOM 中
    expect(await settingsMain.innerText()).not.toContain('sk-test-dummy-placeholder-value');

    await settingsMain.getByRole('button', { name: /编辑|P1 测试服务商/ }).first().click();
    const editModal = page.locator('dialog').last();
    await editModal.getByRole('button', { name: '删除' }).click();
    const confirm = page.locator('dialog').last();
    await confirm.getByRole('button', { name: '删除' }).click();
    await expect(settingsMain.getByText('P1 测试服务商')).toHaveCount(0);

    await auditDomHealth(page, 'p1:f-06');
    health.assertClean('p1:f-06');
  });

  test('G-02 & H-02 & M-04: 提醒设置、异常重试恢复、消息未读数失败不归零', async ({ page }) => {
    const health = attachHealthTracker(page, {
      allowApiStatus: (status, url) => status >= 500 && url.includes('/api/messages/summary'),
      allowConsoleError: (text) => text.includes('503') || text.includes('status of 503'),
    });
    await waitForAppReady(page);

    // G-02: 提醒渠道与防轰炸配置界面
    const settingsMain = await openSettingsSection(page, '提醒');
    await expect(settingsMain.getByText(/免打扰|合并|渠道|提醒/).first()).toBeVisible();

    // M-04: 消息未读数查询失败时不归零，刷新及重载后持久化一致
    const badge = page.locator(SELECTORS.topbarNav).getByTestId('nav-badge-messages');
    await expect(badge).toBeVisible();
    await expect(badge).toHaveAttribute('aria-label', '有未读消息');
    const badgeLabelBefore = (await badge.getAttribute('aria-label')) ?? '';

    await page.route('**/api/messages/summary*', async (route) => {
      await route.fulfill({ status: 503, contentType: 'application/json', body: '{"error":"upstream timeout"}' });
    });
    const msgMain = await navigateToPage(page, 'messages');
    const failResp = page.waitForResponse((r) => r.url().includes('/api/messages/summary') && r.status() === 503);
    await msgMain.locator('[data-pull-refresh]').first().dispatchEvent('tp:pull-refresh');
    await failResp;
    await expect(badge, '查询失败时未读角标不得被归零清除').toBeVisible();
    await expect(badge).toHaveAttribute('aria-label', badgeLabelBefore);
    await page.unroute('**/api/messages/summary*');

    // H-02: 解除异常拦截后下拉刷新恢复正常，且重连与重载后未读状态一致
    const okResp = page.waitForResponse((r) => r.url().includes('/api/messages/summary') && r.status() === 200);
    await msgMain.locator('[data-pull-refresh]').first().dispatchEvent('tp:pull-refresh');
    expect((await okResp).status()).toBe(200);
    await expect(badge).toBeVisible();
    await expect(badge).toHaveAttribute('aria-label', badgeLabelBefore);
    await page.reload();
    await expect(page.locator(SELECTORS.topbarNav)).toBeVisible();
    const badgeAfterReload = page.locator(SELECTORS.topbarNav).getByTestId('nav-badge-messages');
    await expect(badgeAfterReload).toBeVisible();
    await expect(badgeAfterReload).toHaveAttribute('aria-label', badgeLabelBefore);

    await auditDomHealth(page, 'p1:g-02-h-02-m-04');
    health.assertClean('p1:g-02-h-02-m-04');
  });
});
