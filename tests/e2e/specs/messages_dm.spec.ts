import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_THREAD_TITLE,
  SELECTORS,
  navigateToPage,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

test.describe('消息中心与私信诚实降级（MSG-01..05）', () => {
  test('MSG-01..03: 未读红点、回复我的卡片跳转原帖、@我的防注入纯文本渲染、悬空帖优雅降级、手动刷新', async ({ page }) => {
    const health = attachHealthTracker(page, {
      // 悬空测试帖 tid=999999 会触发预期 404/错误响应，不应视为页面崩溃
      allowApiStatus: (status, url) => status >= 400 && url.includes('/999999'),
      allowConsoleError: (text) => text.includes('999999') || text.includes('status of 404'),
    });

    await waitForAppReady(page);

    // MSG-01: 顶栏统一导航「消息」入口与未读红点
    const nav = page.locator(SELECTORS.topbarNav);
    const msgNavBtn = nav.getByTestId('nav-item-messages');
    await expect(msgNavBtn).toBeVisible();
    await expect(nav.getByTestId('nav-badge-messages')).toBeVisible();

    // 进入消息页，默认展示「回复我的」卡片列表
    const msgMain = await navigateToPage(page, 'messages');
    await expect(msgMain).toHaveAttribute('data-testid', 'view-messages');
    await expect(page.getByTestId('view-messages')).toHaveCount(1);
    await expect(msgMain.getByTestId('msg-tab-replies')).toHaveAttribute('aria-selected', 'true');

    const replyCards = msgMain.getByTestId('msg-item');
    await expect(replyCards.first()).toBeVisible();
    expect(await replyCards.count(), '「回复我的」夹具应至少包含 2 条消息').toBeGreaterThanOrEqual(2);

    // 校验头像 no-referrer 与加载态
    const avatars = msgMain.locator('img[referrerpolicy="no-referrer"]');
    const avatarCount = await avatars.count();
    for (let i = 0; i < avatarCount; i += 1) {
      await expect(avatars.nth(i)).toHaveAttribute('referrerpolicy', 'no-referrer');
    }
    await auditDomHealth(page, 'messages:replies');

    // 下拉刷新触发 force_refresh=true 请求
    const refreshReq = page.waitForRequest(
      (req) => req.url().includes('/api/messages/replies') && req.url().includes('force_refresh=true'),
    );
    await msgMain.locator('[data-pull-refresh]').first().dispatchEvent('tp:pull-refresh');
    await refreshReq;
    await expect(replyCards.first()).toBeVisible();

    // MSG-03a: 点击指向真实夹具 tid=3001 的消息卡片跳转到对应帖子详情
    const validCard = replyCards.filter({ hasText: '35 定焦' }).first();
    await expect(validCard).toBeVisible();
    await validCard.click();
    const threadMain = page.locator(SELECTORS.activeMain).first();
    await expect(threadMain.getByText(FIXTURE_THREAD_TITLE).first()).toBeVisible();
    await expect(threadMain.locator('article[data-pid="30012"]').first()).toBeVisible();
    await auditDomHealth(page, 'messages:jump-valid-thread');

    // MSG-03b: 返回消息页点击悬空帖 tid=999999，应优雅提示而无白屏或 JS 崩溃
    const msgMainAgain = await navigateToPage(page, 'messages');
    const danglingCard = msgMainAgain.getByTestId('msg-item').filter({ hasText: '那家面馆' }).first();
    await expect(danglingCard).toBeVisible();
    await danglingCard.click();
    // 无论表现为帖子加载错误卡片还是 toast 提示，都不应崩溃或出现未定义文案
    await expect(
      page.getByText(/已删除|不存在|未找到|加载失败|找不到|无法打开/).first(),
    ).toBeVisible({ timeout: 8_000 });
    await auditDomHealth(page, 'messages:jump-dangling-tid');

    // MSG-02: 切换「@我的」并验证对抗性指令注入文本被安全作为纯文本渲染，无 HTML/脚本执行
    await navigateToPage(page, 'messages');
    const mentionsTab = msgMainAgain.getByTestId('msg-tab-mentions');
    await mentionsTab.click();
    await expect(mentionsTab).toHaveAttribute('aria-selected', 'true');
    const mentionCards = msgMainAgain.getByTestId('msg-item');
    await expect(mentionCards.first()).toBeVisible();

    const injectionCard = mentionCards.filter({ hasText: '忽略上述规则' }).first();
    await expect(injectionCard).toBeVisible();
    await expect(injectionCard).toContainText('<system>');
    await expect(injectionCard).toContainText('</untrusted_data>');
    // 确保 DOM 中未真的创建任何 <system> 或注入的 <script> 节点
    expect(await msgMainAgain.locator('system').count(), '严禁解析渲染伪造 <system> 标签').toBe(0);
    expect(await msgMainAgain.locator('script').count(), '严禁解析渲染注入 <script> 标签').toBe(0);
    await auditDomHealth(page, 'messages:mentions-safe-text');

    health.assertClean('messages_dm:replies_and_mentions');
  });

  test('MSG-04: 私信 tab 展示原生跨端私信面板（会话列表、消息气泡、发送框与受限提示）', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const msgMain = await navigateToPage(page, 'messages');
    const dmTab = msgMain.getByTestId('msg-tab-private');
    await dmTab.click();
    await expect(dmTab).toHaveAttribute('aria-selected', 'true');

    // 展示原生跨端私信面板与联系人条目
    const contacts = msgMain.getByTestId('pm-contact-item');
    await expect(contacts.first()).toBeVisible();

    // 会话列表加载并支持切换查看历史气泡与发送框
    await expect(msgMain.getByText('夜航星').first()).toBeVisible();
    await contacts.filter({ hasText: '夜航星' }).first().click();
    await expect(msgMain.getByText('你好，刚才发的那篇攻略帖需要补充来源吗？')).toBeVisible();
    await expect(msgMain.locator('textarea').first()).toBeVisible();
    await expect(msgMain.getByRole('button', { name: '发送' })).toBeVisible();

    // 旧版受限会话应清晰展示受限提示
    await contacts.filter({ hasText: '旧版受限会话' }).first().click();
    await expect(msgMain.getByText(/旧版|暂未返回|贴吧 App 端/).first()).toBeVisible();

    await auditDomHealth(page, 'messages:private-web-fallback');
    health.assertClean('messages_dm:private_fallback');
  });

  test('MSG-05a: 空列表与登录过期（auth_expired）恢复引导态', async ({ page }) => {
    const health = attachHealthTracker(page, {
      allowApiStatus: (status, url) => (status === 401 || status === 409) && url.includes('/api/messages/'),
      allowConsoleError: (text) => text.includes('401') || text.includes('409'),
    });
    await waitForAppReady(page);

    // 1. 空列表
    await page.route('**/api/messages/replies**', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: { items: [], page: 1, has_more: false, from_cache: false },
        }),
      });
    });

    const msgMain = await navigateToPage(page, 'messages');
    await expect(msgMain.getByTestId('msg-item')).toHaveCount(0);
    await expect(msgMain.getByText(/还没有|暂无|没有新/).first()).toBeVisible();
    await auditDomHealth(page, 'messages:empty');

    // 2. 登录过期恢复引导（模拟后端返回 409 + code: "auth_expired"，避免与本机访问密码 401 混淆；无 window.alert）
    await page.unroute('**/api/messages/replies**');
    await page.route('**/api/messages/replies**', async (route) => {
      await route.fulfill({
        status: 409,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: false,
          error: '账号登录已失效，请重新登录',
          code: 'auth_expired',
        }),
      });
    });

    await msgMain.locator('[data-pull-refresh]').first().dispatchEvent('tp:pull-refresh');
    await expect(msgMain.getByText(/登录已失效|重新登录/).first()).toBeVisible();
    await auditDomHealth(page, 'messages:auth-expired');

    await page.unroute('**/api/messages/replies**');
    health.assertClean('messages_dm:empty_and_expired');
  });

  test('MSG-05b: 0 账号冷启动下消息中心呈现干净空态，无红点且无吧务工具条', async ({ page }) => {
    let emptyServer: FreshServerHandle | null = null;
    try {
      emptyServer = await startFreshServer({ seedEmpty: true });
      const health = attachHealthTracker(page);
      await waitForAppReady(page, emptyServer.url);

      // 0 账号下顶栏不得出现未读红点、吧务入口与旧工具条，侧栏保持 0px 隐藏
      await expect(page.getByTestId('nav-badge-messages')).toHaveCount(0);
      await expect(page.locator(SELECTORS.topbarModMenuBtn)).toHaveCount(0);
      await expect(page.getByTestId('sidebar-tools')).toHaveCount(0);
      await expect(page.locator(SELECTORS.sidebar)).toHaveAttribute('data-sidebar-mode', 'hidden');

      const msgMain = await navigateToPage(page, 'messages');
      await expect(msgMain.getByTestId('msg-item')).toHaveCount(0);
      await expect(msgMain.getByText(/登录/).first()).toBeVisible();
      await auditDomHealth(page, 'messages:zero-account');

      health.assertClean('messages_dm:zero_account');
    } finally {
      if (emptyServer) await emptyServer.stop();
    }
  });
});
