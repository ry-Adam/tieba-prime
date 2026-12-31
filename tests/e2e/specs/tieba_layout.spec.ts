import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_FORUM_NAME,
  SELECTORS,
  closeSidebarDrawer,
  navigateToPage,
  openForum,
  openSettingsSection,
  openSidebarDrawer,
  openThread,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

test.describe('贴吧原生布局与核心回归契约', () => {
  test('R4-01: 0px 默认隐藏侧栏、快捷键（Ctrl+B / [ / 输入框屏蔽 / Escape 焦回）、固定侧栏与 1024px 自动降级', async ({ page }) => {
    const health = attachHealthTracker(page);
    await page.setViewportSize({ width: 1440, height: 900 });
    await waitForAppReady(page);

    const sidebar = page.locator(SELECTORS.sidebar);
    const toggleBtn = page.locator(SELECTORS.sidebarToggle);
    const activeMain = page.locator(SELECTORS.activeMain).first();

    // 1. 冷启动默认隐藏（0px 布局宽度），<main> 贴合左边缘铺满 1440px
    await expect(sidebar).toHaveAttribute('data-sidebar-mode', 'hidden');
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');
    expect(await sidebar.boundingBox()).toBeNull();
    const mainBox = await activeMain.boundingBox();
    expect(mainBox?.x ?? 999).toBe(0);
    expect(mainBox?.width ?? 0).toBeGreaterThanOrEqual(1438);
    await expect(toggleBtn).toHaveAttribute('aria-expanded', 'false');

    // 2. 点击 sidebar-toggle 展开抽屉 → 点击遮罩关闭
    await toggleBtn.click();
    await expect(toggleBtn).toHaveAttribute('aria-expanded', 'true');
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'open');
    await expect(sidebar).toHaveAttribute('data-sidebar-mode', 'drawer');
    await page.locator(SELECTORS.sidebarBackdrop).click();
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');
    await expect(sidebar).toHaveAttribute('data-sidebar-mode', 'hidden');

    // 3. Ctrl+B 切换展开/收起
    await page.keyboard.press('Control+b');
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'open');
    await page.keyboard.press('Control+b');
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');

    // 4. '[' 在非输入焦点下可切换；在 <input>/<textarea> 聚焦时必须被忽略
    await page.keyboard.press('[');
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'open');

    // 按 Escape 关闭悬浮抽屉并把焦点归还 sidebar-toggle
    await page.keyboard.press('Escape');
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');
    await expect(toggleBtn).toBeFocused();

    // 打开设置页或搜索栏输入 '['，确认不触发侧栏开关
    const rulesMain = await navigateToPage(page, 'rules');
    const inputEl = rulesMain.locator('textarea, input[type="text"]').first();
    await expect(inputEl).toBeVisible();
    await inputEl.click();
    await inputEl.press('[');
    await expect(sidebar).toHaveAttribute('data-sidebar-state', 'closed');

    // 5. 宽屏（1440×900）下「固定侧栏」→ docked 态跨刷新持久化 → 1024×768 自动降级回 hidden
    await openSidebarDrawer(page);
    const pinBtn = sidebar.getByRole('button', { name: '固定侧栏' });
    await expect(pinBtn).toBeVisible();
    await pinBtn.click();
    await expect(sidebar).toHaveAttribute('data-sidebar-mode', 'docked');
    const dockedBox = await sidebar.boundingBox();
    expect(dockedBox?.width ?? 0).toBeGreaterThanOrEqual(220);

    await page.reload();
    await expect(page.locator(SELECTORS.topbarNav)).toBeVisible();
    await expect(page.locator(SELECTORS.sidebar)).toHaveAttribute('data-sidebar-mode', 'docked');

    await page.setViewportSize({ width: 1024, height: 768 });
    await expect(page.locator(SELECTORS.sidebar)).toHaveAttribute('data-sidebar-mode', 'hidden');
    expect(await page.locator(SELECTORS.sidebar).boundingBox()).toBeNull();

    // 恢复默认隐藏态，保持环境整洁
    await page.setViewportSize({ width: 1440, height: 900 });
    const unpinBtn = page.locator(SELECTORS.sidebar).getByRole('button', { name: '取消固定侧栏' });
    if (await unpinBtn.isVisible()) await unpinBtn.click();
    await expect(page.locator(SELECTORS.sidebar)).toHaveAttribute('data-sidebar-mode', 'hidden');

    await auditDomHealth(page, 'round4:sidebar-shortcuts');
    health.assertClean('round4:sidebar_shortcuts');
  });

  test('R4-02: 侧栏保持 0px 隐藏态时 8 大核心视图 100% 可达', async ({ page }) => {
    const health = attachHealthTracker(page);
    await page.setViewportSize({ width: 1440, height: 900 });
    await waitForAppReady(page);

    const sidebar = page.locator(SELECTORS.sidebar);
    const expectHidden = async (step: string) => {
      await expect(sidebar, `[${step}] 侧栏应保持 0px 隐藏`).toHaveAttribute('data-sidebar-mode', 'hidden');
    };

    // 1. view-home
    await expect(page.getByTestId('view-home')).toBeVisible();
    await expect(page.locator(SELECTORS.homeRecommendFeed)).toBeVisible();
    await expectHidden('view-home');

    // 2. view-forum
    await openForum(page, FIXTURE_FORUM_NAME);
    await expect(page.getByTestId('view-forum')).toBeVisible();
    await expectHidden('view-forum');

    // 3. view-thread
    await openThread(page);
    await expect(page.getByTestId('view-thread')).toBeVisible();
    await expectHidden('view-thread');

    // 4. view-messages
    await navigateToPage(page, 'messages');
    await expect(page.getByTestId('view-messages')).toBeVisible();
    await expectHidden('view-messages');

    // 5. view-inbox
    await navigateToPage(page, 'inbox');
    await expect(page.getByTestId('view-inbox')).toBeVisible();
    await expectHidden('view-inbox');

    // 6. view-rules
    await navigateToPage(page, 'rules');
    await expect(page.getByTestId('view-rules')).toBeVisible();
    await expectHidden('view-rules');

    // 7. view-batch
    await navigateToPage(page, 'batch');
    await expect(page.getByTestId('view-batch')).toBeVisible();
    await expectHidden('view-batch');

    // 8. view-settings
    await navigateToPage(page, 'settings');
    await expect(page.getByTestId('view-settings')).toBeVisible();
    await expectHidden('view-settings');

    await auditDomHealth(page, 'round4:all-8-views-0px');
    health.assertClean('round4:all_8_views');
  });

  test('R4-03: 0 账号与非吧务账号完全隐藏吧务入口（topbar-mod-menu-btn 与「收起吧务入口」）', async ({ page }) => {
    let emptyServer: FreshServerHandle | null = null;
    try {
      // 1) 0 账号冷启动隔离
      emptyServer = await startFreshServer({ seedEmpty: true });
      const health0 = attachHealthTracker(page);
      await waitForAppReady(page, emptyServer.url);

      await expect(page.locator(SELECTORS.topbarModMenuBtn)).toHaveCount(0);
      const topbar0Text = await page.locator(SELECTORS.topbarNav).innerText();
      const home0Text = await page.locator(SELECTORS.activeMain).first().innerText();
      for (const word of ['待审箱', '规则与巡检', '批量与循封', '循封', '吧务']) {
        expect(topbar0Text, `0 账号顶栏不应出现「${word}」`).not.toContain(word);
        expect(home0Text, `0 账号首页不应出现「${word}」`).not.toContain(word);
      }

      const settings0 = await openSettingsSection(page, '外观与连接');
      await expect(settings0.getByText('收起吧务入口')).toHaveCount(0);
      await auditDomHealth(page, 'round4:zero-account-isolation');
      health0.assertClean('round4:zero_account_isolation');
    } finally {
      if (emptyServer) await emptyServer.stop();
    }

    // 2) 非吧务普通账号隔离（通过将所有账号/贴吧响应置为无吧务权限验证客户端裁剪）
    const healthNonMod = attachHealthTracker(page);
    await page.route('**/api/forums', async (route) => {
      const upstream = await route.fetch();
      const json = (await upstream.json()) as {
        ok: boolean;
        data?: Array<{ bawu_role?: string; mod_check_status?: string }>;
      };
      if (json.ok && Array.isArray(json.data)) {
        json.data = json.data.map((f) => ({
          ...f,
          bawu_role: 'none',
          mod_check_status: 'verified',
        }));
      }
      await route.fulfill({ response: upstream, body: JSON.stringify(json) });
    });

    await waitForAppReady(page);
    await expect(page.locator(SELECTORS.topbarModMenuBtn)).toHaveCount(0);
    const nonModTopbar = await page.locator(SELECTORS.topbarNav).innerText();
    const nonModHome = await page.locator(SELECTORS.activeMain).first().innerText();
    for (const word of ['待审箱', '规则与巡检', '批量与循封', '循封']) {
      expect(nonModTopbar, `非吧务顶栏不应出现「${word}」`).not.toContain(word);
      expect(nonModHome, `非吧务首页不应出现「${word}」`).not.toContain(word);
    }

    const nonModSettings = await openSettingsSection(page, '外观与连接');
    await expect(nonModSettings.getByText('收起吧务入口')).toHaveCount(0);
    await auditDomHealth(page, 'round4:non-mod-isolation');

    await page.unroute('**/api/forums');
    healthNonMod.assertClean('round4:non_mod_isolation');
  });

  test('R4-04 (Q2-01..06): 3 档灵敏度预设、20 帖只读回放差异对比与核验弹窗中文标签', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    // 监测回放期间不得触发任何贴吧写操作
    const modWriteCalls: string[] = [];
    page.on('request', (req) => {
      if (
        req.method() === 'POST' &&
        /\/api\/moderation\/(block|unblock|delete|loop-ban)/.test(req.url())
      ) {
        modWriteCalls.push(`${req.method()} ${req.url()}`);
      }
    });

    const rulesMain = await navigateToPage(page, 'rules');

    // 1. 切换「贴吧巡检」场景（若当前未在巡检态）
    const patrolScopeRadio = rulesMain.getByRole('radio', { name: /吧务巡检|贴吧巡检|巡检/ }).first();
    if (await patrolScopeRadio.isVisible()) {
      await patrolScopeRadio.click();
    }

    // 2. 灵敏度三档切换（稳妥 / 均衡 / 严格）
    const presetsGroup = rulesMain.getByTestId('sensitivity-presets');
    if (await presetsGroup.isVisible()) {
      for (const tier of ['conservative', 'balanced', 'strict'] as const) {
        const opt = presetsGroup.getByTestId(`sensitivity-opt-${tier}`);
        await opt.click();
        await expect(opt).toHaveAttribute('aria-checked', 'true');
      }
    } else {
      // 若方案未开启智能复核，先展开编辑区勾选或直接报告断言
      await expect(presetsGroup, '启用智能复核的策略方案应展示三档灵敏度预设').toBeVisible();
    }

    // 3. 触发近期 20 帖回放差异对比
    const replayBtn = rulesMain.getByTestId('rules-replay-btn');
    await expect(replayBtn).toBeVisible();
    const replayPromise = page.waitForResponse(
      (res) => res.url().includes('/api/rules/replay') && res.request().method() === 'POST',
    );
    await replayBtn.click();
    const replayRes = await replayPromise;
    expect(replayRes.status(), '规则回放接口应返回 2xx').toBeLessThan(300);

    const summary = rulesMain.getByTestId('replay-summary');
    const diffList = rulesMain.getByTestId('replay-diff-list');
    await expect(summary).toBeVisible();
    await expect(diffList).toBeVisible();

    const diffItems = diffList.locator('[data-testid="replay-diff-item"]');
    const itemCount = await diffItems.count();
    expect(itemCount).toBeGreaterThan(0);
    expect(itemCount).toBeLessThanOrEqual(20);

    // 过滤「仅看变化」按钮可切换且不报错
    const filterBtn = rulesMain.getByTestId('replay-filter-changed');
    await expect(filterBtn).toBeVisible();
    const beforePressed = await filterBtn.getAttribute('aria-pressed');
    await filterBtn.click();
    const afterPressed = await filterBtn.getAttribute('aria-pressed');
    expect(afterPressed).not.toBe(beforePressed);

    await auditDomHealth(page, 'round4:q2-replay-diff');
    expect(modWriteCalls, '回放对比严禁触发真实删封写接口').toEqual([]);

    // 4. 在贴吧列表打开 InspectItemModal 验证 R3-UX-02 中文「主题帖」标签与 R3P-07 可编辑确认表单
    await navigateToPage(page, 'home');
    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    const moreBtn = forumMain.locator('article').first().getByRole('button', { name: '更多操作' }).first();
    await moreBtn.click();
    await page.getByRole('menuitem', { name: '用规则验一下' }).click();

    const modal = page.getByTestId('inspect-item-modal');
    await expect(modal).toBeVisible();
    const modalText = await modal.innerText();
    expect(modalText).toContain('主题帖');
    expect(modalText).not.toMatch(/类型：\s*(thread|post|comment)\b/);

    const teachBtn = modal.getByTestId('inspect-teach-btn');
    if (await teachBtn.isVisible()) {
      await teachBtn.click();
      const form = modal.getByTestId('inspect-teach-form');
      await expect(form).toBeVisible();
      await expect(form.getByTestId('inspect-teach-confirm-btn')).toBeVisible();
      await auditDomHealth(page, 'round4:inspect-teach-form');
    } else {
      await auditDomHealth(page, 'round4:inspect-modal');
    }

    await page.keyboard.press('Escape');
    await expect(modal).toBeHidden();

    // 若之前切过侧栏状态确保干净
    await closeSidebarDrawer(page, 'backdrop');
    health.assertClean('round4:q2_replay_and_inspect');
  });

  test('R4-05 (M-02): 跨页定位楼层 API（locate_pid=302165 → 第 3 页）与 UI 楼层/楼中楼高亮', async ({
    page,
    request,
  }) => {
    const health = attachHealthTracker(page);

    // 1. 直接验证后端 API locate_pid=302165 返回 page=3 且含 pid=302165 & cid=3021651
    const apiRes = await request.get('/api/threads/3021?locate_pid=302165');
    expect(apiRes.status()).toBe(200);
    const body = (await apiRes.json()) as {
      ok: boolean;
      data: {
        page: number;
        total_pages: number;
        posts: Array<{ pid: number; floor: number; comments: Array<{ cid: number }> }>;
      };
    };
    expect(body.ok).toBe(true);
    expect(body.data.page).toBe(3);
    const targetPostData = body.data.posts.find((p) => p.pid === 302165);
    expect(targetPostData, '第 3 页应包含 pid=302165').toBeTruthy();
    expect(
      targetPostData?.comments.some((c) => c.cid === 3021651),
      'pid=302165 应包含楼中楼 cid=3021651',
    ).toBe(true);

    // 2. 通过 workspace 深链在 UI 中直接打开 tid=3021, pid=302165, cid=3021651
    await page.addInitScript(() => {
      const ws = {
        tabs: [
          { id: 't-home', title: '逛贴', kind: 'home' },
          {
            id: 't-deep-3021',
            title: '跨页定位测试帖',
            kind: 'thread',
            tid: 3021,
            pid: 302165,
            cid: 3021651,
            jump: Date.now(),
          },
        ],
        left: 't-deep-3021',
      };
      window.localStorage.setItem('tp.workspace', JSON.stringify(ws));
    });

    await page.goto('/');
    const threadView = page.getByTestId('view-thread');
    await expect(threadView).toBeVisible();

    const targetPost = threadView.locator('article[data-pid="302165"]');
    await expect(targetPost).toBeVisible({ timeout: 10_000 });
    await expect(targetPost).toHaveClass(/bg-accent-soft/);

    // 确认页码显示处于第 3 页
    await expect(threadView).toContainText(/3\s*\/\s*3|第\s*3\s*页/);

    // 确认目标楼中楼已自动展开并高亮
    const targetComment = targetPost.locator('[data-cid="3021651"]');
    await expect(targetComment).toBeVisible();
    await expect(targetComment).toHaveClass(/bg-accent-soft/);

    await auditDomHealth(page, 'round4:m02-deeplink-page3');
    health.assertClean('round4:m02_deeplink');
  });

  test('R4-06: 静态资源 404（非 200 HTML 回退）与入口 index.html Cache-Control: no-cache 校验', async ({
    request,
  }) => {
    // 1. 不存在的构建产物 JS 必须返回 HTTP 404，严禁 SPA fallback 返回 200 HTML
    const missingAssetRes = await request.get('/assets/nonexistent-round4-test.js');
    expect(
      missingAssetRes.status(),
      '缺失的 /assets/*.js 必须返回真实 HTTP 404（防止白屏 MIME 错误）',
    ).toBe(404);

    // 2. 入口页面 / 必须返回 200 且 Cache-Control 含 no-cache
    const indexRes = await request.get('/');
    expect(indexRes.status()).toBe(200);
    const cc = (indexRes.headers()['cache-control'] || '').toLowerCase();
    expect(cc, `入口 / 响应头 Cache-Control 应包含 no-cache，实际为: "${cc}"`).toContain('no-cache');
  });
});
