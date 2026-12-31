import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_BAWU_UID,
  FIXTURE_FORUM_NAME,
  FIXTURE_TARGET_UID,
  FIXTURE_USER_NAME,
  FIXTURE_USER_PORTRAIT,
  closeAssistant,
  closeProfile,
  navigateToPage,
  openAssistant,
  openForum,
  openProfileBySearch,
  openSettingsSection,
  openThread,
  waitForAppReady,
  waitForDossierReady,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

test.describe('核心业务端到端工作流验证', () => {
  test('用户档案足迹与「查发帖」：跨吧分布、24 小时作息与发帖回放', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const drawer = await openProfileBySearch(page, FIXTURE_USER_NAME);
    await waitForDossierReady(drawer);

    // 验证足迹核心区块已渲染出真实 fixture 内容（SVG 图表与文字统计）
    await expect(drawer.getByRole('img', { name: /活跃热力图|12 周/ }).or(drawer.locator('svg')).first()).toBeVisible();
    await expect(drawer.getByText('24 小时作息')).toBeVisible();
    await expect(drawer.getByText(/全吧汇总|发言/).first()).toBeVisible();

    // 验证「查发帖」可切换并展示结果
    const probeBtn = drawer.getByRole('button', { name: /查发帖/ }).first();
    if (await probeBtn.isVisible()) {
      await probeBtn.click();
      await expect(drawer.getByText(/暂无|找到|条|发帖/).first()).toBeVisible();
    }

    await auditDomHealth(page, 'workflow:dossier-and-probe');
    await closeProfile(page);
    health.assertClean('workflow:dossier');
  });

  test('帖子浏览：展开楼中楼与灯箱看图闭环', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    await openForum(page, FIXTURE_FORUM_NAME);
    const threadMain = await openThread(page);
    await expect(threadMain.locator('article[data-pid]').first()).toBeVisible();

    // 尝试点击首楼图片打开灯箱并按 Esc 关闭
    const firstImgBtn = threadMain.locator('article[data-pid] button:has(img)').first();
    if (await firstImgBtn.isVisible()) {
      await firstImgBtn.click();
      const lightbox = page.locator('dialog[aria-label="看图"]');
      if (await lightbox.isVisible()) {
        await auditDomHealth(page, 'workflow:thread-lightbox');
        await page.keyboard.press('Escape');
        await expect(lightbox).toBeHidden();
      }
    }

    await auditDomHealth(page, 'workflow:thread-browse');
    health.assertClean('workflow:thread_browse');
  });

  test('个人档案原位管理：1/3/10/30/90 天封禁 -> 备注与白名单 -> 解封闭环', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const drawer = await openProfileBySearch(page, FIXTURE_USER_NAME);
    // 个人主页默认进入「贴子」分页
    await expect(
      drawer.getByRole('radiogroup', { name: '用户档案页签' }).getByRole('radio', { name: '贴子', exact: true }),
    ).toHaveAttribute('aria-checked', 'true');
    await waitForDossierReady(drawer);

    // 点操作区的「管理 / 封禁」
    await drawer.getByRole('button', { name: '管理 / 封禁' }).click();

    // 验证 5 档封禁天数全部存在
    for (const daysLabel of ['1 天', '3 天', '10 天', '30 天', '90 天']) {
      await expect(drawer.getByRole('button', { name: daysLabel, exact: true })).toBeVisible();
    }

    // 选中 90 天并勾选管辖吧（城市漫游）执行封禁
    await drawer.getByRole('button', { name: '90 天', exact: true }).click();
    const forumCheckbox = drawer.getByRole('checkbox', { name: new RegExp(FIXTURE_FORUM_NAME) }).first();
    if (await forumCheckbox.isVisible() && !(await forumCheckbox.isChecked())) {
      await forumCheckbox.check();
    }
    const reasonInput = drawer.getByPlaceholder(/封禁原因|理由/).first();
    if (await reasonInput.isVisible()) {
      await reasonInput.fill('E2E 自动化验证 90 天封禁闭环');
    }

    const executeBanBtn = drawer.getByRole('button', { name: /封禁 \d+ 天|执行封禁/ }).first();
    await expect(executeBanBtn).toBeEnabled();
    await executeBanBtn.click();

    await expect(drawer.getByText(/已封禁|解封/).first()).toBeVisible({ timeout: 8_000 });

    // 验证解封确认模态（严禁 window.confirm）并完成回滚（只认本次封禁的那个吧）
    const unblockBtn = drawer
      .locator('li', { hasText: FIXTURE_FORUM_NAME })
      .getByRole('button', { name: '解封' })
      .first();
    await expect(unblockBtn).toBeVisible();
    await unblockBtn.click();
    const confirmDialog = page.locator('dialog[open]').last();
    await expect(confirmDialog).toBeVisible();
    await confirmDialog.getByRole('button', { name: '解封' }).click();
    await expect(page.getByText(/已在.*解封/).first()).toBeVisible();
    await expect(unblockBtn).toBeHidden();

    await auditDomHealth(page, 'workflow:profile-moderation');
    await closeProfile(page);
    health.assertClean('workflow:moderation');
  });

  test('批量与循封：混合输入解析并校验吧务保护与待封禁名单', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const batchMain = await navigateToPage(page, 'batch');
    const textarea = batchMain.locator('textarea').first();
    await expect(textarea).toBeVisible();

    await textarea.fill([
      FIXTURE_BAWU_UID,
      FIXTURE_TARGET_UID,
      `https://tieba.baidu.com/home/main?id=${FIXTURE_USER_PORTRAIT}`,
    ].join('\n'));

    await batchMain.getByRole('button', { name: '识别名单' }).click();

    await expect(batchMain.getByText(/可封禁 \d+ 人/)).toBeVisible();
    await expect(batchMain.getByText(/已保护吧务 \d+ 人/)).toBeVisible();
    await expect(batchMain.getByText('小纸船').first()).toBeVisible();
    await expect(batchMain.getByText(FIXTURE_USER_NAME).first()).toBeVisible();

    await auditDomHealth(page, 'workflow:batch-parse');
    health.assertClean('workflow:batch');
  });

  test('规则与巡检：日常极简视图、词库包开关、教 AI 起草与高级编辑规则试跑', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const rulesMain = await navigateToPage(page, 'rules');

    // 1. 极简日常主页面可见：策略包 + 黑话与语境词库包 + 基础操作按钮 + 高级编辑入口
    await expect(rulesMain.getByTestId('daily-patrol-panel')).toBeVisible();
    const packsSection = rulesMain.getByTestId('knowledge-packs-section');
    await expect(packsSection).toBeVisible();
    const firstPackSwitch = packsSection.locator('button[role="switch"]').first();
    await expect(firstPackSwitch).toBeVisible();
    const beforeChecked = await firstPackSwitch.getAttribute('aria-checked');
    await firstPackSwitch.click();
    await expect(firstPackSwitch).toHaveAttribute('aria-checked', beforeChecked === 'true' ? 'false' : 'true');
    // 恢复原状态
    await firstPackSwitch.click();
    await expect(firstPackSwitch).toHaveAttribute('aria-checked', beforeChecked ?? 'true');

    // 2. 「教 AI 一句」弹窗可打开并生成词条草稿（绝不静默写库）
    await rulesMain.getByTestId('open-teach-modal-btn').click();
    const teachModal = page.getByTestId('teach-knowledge-modal');
    await expect(teachModal).toBeVisible();
    await teachModal.getByTestId('teach-instruction-input').fill('在本吧说「出大米」是正常闲置交易，不要误判为引流');
    await teachModal.getByTestId('teach-generate-btn').click();
    await expect(teachModal.getByTestId('teach-drafts-list')).toBeVisible({ timeout: 10_000 });
    await page.locator('dialog').last().getByRole('button', { name: '取消' }).click();
    await expect(teachModal).toBeHidden();

    // 3. 点击「高级编辑」进入独立高级编辑页面并运行规则试跑预览
    await rulesMain.getByTestId('open-rules-advanced').click();
    const advView = page.getByTestId('rules-advanced-view');
    await expect(advView).toBeVisible();
    const testPanel = advView.locator('section[aria-label="规则试跑与效果预览"]');
    await expect(testPanel).toBeVisible();

    const sampleInput = testPanel.getByRole('textbox', { name: '待试跑的内容' });
    await sampleInput.fill('兼职带路，日结，加群领资料');

    const modelCheckbox = testPanel.getByRole('checkbox', { name: '让模型真的判断一次' });
    if (await modelCheckbox.isChecked()) await modelCheckbox.uncheck();

    await testPanel.getByRole('button', { name: /试跑/ }).click();

    const statusBox = testPanel.locator('[role="status"]');
    await expect(statusBox).toBeVisible();
    await expect(statusBox.getByText(/用时 .* 秒/)).toBeVisible();
    await expect(statusBox.getByText('快速筛选')).toBeVisible();
    await expect(statusBox.getByText('命中吧规', { exact: true })).toBeVisible();
    await expect(statusBox.getByText('清洗后')).toBeVisible();
    await expect(statusBox.getByText(/不处置|待审|删除|正常显示|淡化|折叠|隐藏|高亮|封禁/).first()).toBeVisible();

    // 4. 返回日常视图
    await advView.getByTestId('rules-advanced-back').click();
    await expect(page.getByTestId('daily-patrol-panel')).toBeVisible();

    await auditDomHealth(page, 'workflow:rules-preview');
    health.assertClean('workflow:rules');
  });

  test('AI 助手操作确认卡（取消 + 确认双分支）与只读模式锁定写工具', async ({ page }) => {
    const health = attachHealthTracker(page);
    let confirmedCalls = 0;
    let cancelledCalls = 0;

    await page.route('**/api/models/providers', async (route) => {
      if (route.request().method() !== 'GET') return route.fallback();
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: [
            {
              id: 'e2e-mock-provider',
              name: '本地测试模型',
              protocol: 'open_ai_compat',
              base_url: 'http://127.0.0.1:11434/v1',
              model_name: 'mock-model',
              has_api_key: false,
              api_key_masked: '',
              extra_headers: {},
              max_tokens: 1024,
              temperature: 0.2,
              timeout_secs: 30,
              enabled: true,
              updated_at: new Date().toISOString(),
            },
          ],
        }),
      });
    });
    await page.route('**/api/assistant/chat/stream', async (route) => {
      const token = `tok-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
      const card = {
        token,
        action_name: 'block_user',
        domain: 'moderation_write',
        title: '封禁 小纸船 1 天',
        summary: '在「城市漫游吧」执行封禁 1 天',
        payload: { target_name: '小纸船', forum_name: '城市漫游', days: 1, reason: 'E2E 确认卡测试' },
        status: 'pending',
        expires_at: new Date(Date.now() + 5 * 60_000).toISOString(),
      };
      const body = [
        `event: content_delta\ndata: ${JSON.stringify({ type: 'content_delta', delta: '已生成操作建议，请确认后执行。' })}\n\n`,
        `event: confirm_card\ndata: ${JSON.stringify({ type: 'confirm_card', card })}\n\n`,
        `event: done\ndata: ${JSON.stringify({ type: 'done', session_id: 'fixture-session-confirm' })}\n\n`,
      ].join('');
      await route.fulfill({
        status: 200,
        contentType: 'text/event-stream; charset=utf-8',
        body,
      });
    });

    await page.route('**/api/assistant/confirm/**', async (route) => {
      const bodyJson = route.request().postDataJSON() as {
        approve?: boolean;
        approved?: boolean;
        confirm?: boolean;
      } | null;
      const confirmed = (bodyJson?.approve ?? bodyJson?.approved ?? bodyJson?.confirm) === true;
      if (confirmed) confirmedCalls += 1;
      else cancelledCalls += 1;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            approved: confirmed,
            executed: confirmed,
            card: {
              token: 'mock',
              action_name: 'block_user',
              domain: 'moderation_write',
              title: '封禁 小纸船 1 天',
              summary: '在「城市漫游吧」执行封禁 1 天',
              payload: { target_name: '小纸船', days: 1 },
              status: confirmed ? 'confirmed' : 'cancelled',
              expires_at: new Date(Date.now() + 5 * 60_000).toISOString(),
            },
          },
        }),
      });
    });

    await waitForAppReady(page);
    const assistant = await openAssistant(page);
    const input = assistant.getByRole('textbox', { name: '问助手' });

    // 分支 A：取消操作确认卡（不发送后端 confirm）
    await input.fill('请帮我封禁小纸船 1 天');
    await assistant.getByRole('button', { name: '发送' }).click();
    const cancelBtn = assistant.getByRole('button', { name: '取消' }).first();
    await expect(cancelBtn).toBeVisible();
    await cancelBtn.click();
    await expect(assistant.getByText(/已取消/).first()).toBeVisible();
    expect(confirmedCalls).toBe(0);
    expect(cancelledCalls).toBe(1);

    // 分支 B：确认执行操作确认卡（调用 /api/assistant/confirm/{token}）
    await input.fill('再次请求封禁小纸船 1 天');
    await assistant.getByRole('button', { name: '发送' }).click();
    const confirmBtn = assistant.getByRole('button', { name: '确认执行' }).or(
      assistant.getByRole('button', { name: /^确认/ }),
    ).first();
    await expect(confirmBtn).toBeVisible();
    await confirmBtn.click();
    await expect(assistant.getByText(/已执行|已完成|已确认/).first()).toBeVisible();
    expect(confirmedCalls).toBe(1);

    await closeAssistant(page);

    // 验证只读模式锁：开启后助手抽屉出现只读标识，恢复后关闭
    const settingsMain = await openSettingsSection(page, 'AI 助手');
    const readOnlySwitch = settingsMain.getByRole('switch', { name: '只读模式' });
    await expect(readOnlySwitch).toBeVisible();
    const wasReadOnly = (await readOnlySwitch.getAttribute('aria-checked')) === 'true';

    if (!wasReadOnly) {
      await readOnlySwitch.click();
      await expect(readOnlySwitch).toHaveAttribute('aria-checked', 'true');
      // 写权限组（如吧务处置）的直接执行/需确认应被禁用或锁定提示可见
      const roDrawer = await openAssistant(page);
      await expect(roDrawer.getByText('只读模式')).toBeVisible();
      await closeAssistant(page);

      // 还原开关
      await readOnlySwitch.click();
      await expect(readOnlySwitch).toHaveAttribute('aria-checked', 'false');
    }

    await page.unroute('**/api/models/providers');
    await page.unroute('**/api/assistant/chat/stream');
    await page.unroute('**/api/assistant/confirm/**');
    await auditDomHealth(page, 'workflow:assistant-confirm-and-readonly');
    health.assertClean('workflow:assistant_confirm_readonly');
  });

  test('设置中心主题持久化：深色 / 跟随系统 切换并在刷新后保留', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const settingsMain = await openSettingsSection(page, '外观与连接');
    const themeGroup = settingsMain.getByRole('radiogroup', { name: /主题|外观/ }).first();
    await expect(themeGroup).toBeVisible();

    // 切换深色主题
    await themeGroup.getByRole('radio', { name: /深色/ }).click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
    await page.reload();
    await expect(page.locator('main:not(.hidden)').first()).toBeVisible();
    await expect(page.locator('[data-testid="topbar-nav"]')).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');

    // 切换跟随系统（system）并在 dark 媒体模拟下确认自动生效
    await page.emulateMedia({ colorScheme: 'light' });
    await openSettingsSection(page, '外观与连接');
    const themeGroupAfter = page.locator('main:not(.hidden)').getByRole('radiogroup', { name: /主题|外观/ }).first();
    await themeGroupAfter.getByRole('radio', { name: /跟随系统/ }).click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
    const stored = await page.evaluate(() => window.localStorage.getItem('tp.theme'));
    expect(stored).toBe('system');

    await auditDomHealth(page, 'workflow:theme-persistence');
    health.assertClean('workflow:theme_persistence');
  });
});
