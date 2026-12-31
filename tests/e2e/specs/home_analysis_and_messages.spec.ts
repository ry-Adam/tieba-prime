import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_FORUM_NAME,
  FIXTURE_USER_NAME,
  SELECTORS,
  isMobileViewport,
  navigateToPage,
  openForum,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

const EXTRA_BANNED_TERMS = [
  '智能识别成分',
  '成分分析',
  'L1/L2',
  'SWR',
  'Sidecar',
  'SillyTavern',
  'TauriTavern',
  'Prompt Manager',
  'Lorebook',
  'World Info',
  'WebContentsView',
  'CDP',
];

async function assertNoBannedTerms(page: import('@playwright/test').Page, label: string): Promise<void> {
  const bodyText = await page.evaluate(() => document.body.innerText || '');
  for (const term of EXTRA_BANNED_TERMS) {
    expect(bodyText, `${label} 不应出现禁用术语 "${term}"`).not.toContain(term);
  }
}

test.describe('首页推荐、历史分析口径与消息中心全链路 UX 验收', () => {
  test('R9-1: 首页推荐流默认加载（零广告）+ 进吧足迹/等级徽标 + 极速一键批签', async ({ page }) => {
    // 本用例会做批量签到，使用独立服务实例
    const server = await startFreshServer();
    try {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, server.url);

    // 默认首屏应为「推荐」流，桌面可见「推荐 | 进吧」双页签
    if (!isMobileViewport(page)) {
      await expect(page.getByTestId('home-tab-recommend')).toHaveAttribute('aria-selected', 'true');
      await expect(page.getByTestId('home-tab-forums')).toBeVisible();
    }

    const feed = page.getByTestId('home-recommend-feed');
    await expect(feed).toBeVisible();
    const cards = feed.getByTestId('feed-card');
    await expect(cards.first()).toBeVisible();

    // 推荐流卡片应包含吧名与标题，且零广告/借贷/直播干扰词
    const feedText = await feed.innerText();
    expect(feedText).not.toMatch(/广告|直播中|小卖部|借贷|分期/);
    await assertNoBannedTerms(page, 'home-recommend');
    await auditDomHealth(page, 'r9:home-recommend');

    // 先逛一个吧产生本地「最近逛的吧」足迹
    await openForum(page, FIXTURE_FORUM_NAME);
    if (isMobileViewport(page)) {
      await page.locator(SELECTORS.mobileBottomNav).getByTestId('nav-item-forums').click();
    } else {
      await page.getByTestId('nav-item-home').click();
      await page.getByTestId('home-tab-forums').click();
    }

    const hub = page.getByTestId('home-frequent-forums');
    await expect(hub).toBeVisible();
    await expect(page.getByText('最近逛的吧').first()).toBeVisible();
    await expect(page.locator('.lv-diamond').first()).toBeVisible();
    await assertNoBannedTerms(page, 'home-forums-hub');

    // 模拟极速一键批签并核验完成态展示
    const forumsRes = await page.request.get(`${server.url}/api/forums`);
    const forumsJson = (await forumsRes.json()) as { data?: Array<{ fid: number; fname: string }> };
    const total = Math.max(1, forumsJson.data?.length ?? 2);
    let signedAll = false;
    await page.route('**/api/sign/forums**', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            account_id: 'fixture',
            total,
            signed_count: signedAll ? total : 0,
            forums: (forumsJson.data ?? []).map((f) => ({
              fid: f.fid,
              fname: f.fname,
              avatar: '',
              user_level: 10,
              user_exp: 1000,
              is_sign_in: signedAll,
              cont_sign_num: 12,
              slogan: '',
            })),
          },
        }),
      });
    });
    await page.route('**/api/sign/summary**', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            total,
            signed: signedAll ? total : 0,
            failed: 0,
            unsigned: signedAll ? 0 : total,
            today_exp: signedAll ? total * 8 : 0,
            running: false,
            last_run_at: signedAll ? new Date().toISOString() : null,
            forums: (forumsJson.data ?? []).map((f) => ({
              fid: f.fid,
              fname: f.fname,
              signed: signedAll,
              level: 10,
              cont_sign_num: 12,
              exp_gained: signedAll ? 8 : 0,
              status: signedAll ? 'signed' : 'unsigned',
              error: null,
            })),
          },
        }),
      });
    });
    await page.route('**/api/sign/all', async (route) => {
      signedAll = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: [
            {
              account_id: 'fixture',
              total,
              signed: total,
              failed: 0,
              skipped: 0,
              already_signed: 0,
              entries: [],
            },
          ],
        }),
      });
    });

    await page.reload();
    await waitForAppReady(page, server.url);
    if (isMobileViewport(page)) {
      await page.locator(SELECTORS.mobileBottomNav).getByTestId('nav-item-forums').click();
    } else {
      await page.getByTestId('home-tab-forums').click();
    }
    const signBtn = page.getByTestId('home-sign-btn');
    await expect(signBtn).toBeVisible();
    await signBtn.click();
    await expect(page.getByTestId('home-sign-done')).toBeVisible();
    await expect(page.getByTestId('home-sign-done')).toContainText(`已签 ${total}/${total}`);

    await page.unroute('**/api/sign/forums**');
    await page.unroute('**/api/sign/summary**');
    await page.unroute('**/api/sign/all');

    // 验证官方同款「最近逛的吧」横向大方标条始终存在，且双指缩放 / Ctrl+滚轮能实时切换 4 档字体并弹出居中提示胶囊
    await expect(page.getByTestId('home-recent-forums')).toBeVisible();
    await page.evaluate(() => {
      window.dispatchEvent(new WheelEvent('wheel', { deltaY: -80, ctrlKey: true, cancelable: true }));
    });
    const hud = page.getByTestId('font-scale-hud');
    await expect(hud).toBeVisible();
    await expect(hud).toContainText(/大号字体|特大号字体/);
    await page.evaluate(() => {
      window.dispatchEvent(new WheelEvent('wheel', { deltaY: 80, ctrlKey: true, cancelable: true }));
      window.dispatchEvent(new WheelEvent('wheel', { deltaY: 80, ctrlKey: true, cancelable: true }));
    });
    await expect(hud).toContainText('小号字体');
    const smPx = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--read-font-size').trim());
    expect(smPx).toBe('13.5px');
    // 恢复标准中号，避免污染后续用例
    await page.evaluate(() => {
      window.dispatchEvent(new WheelEvent('wheel', { deltaY: -80, ctrlKey: true, cancelable: true }));
    });
    await expect(hud).toContainText('中号字体');

    health.assertClean('r9:home-and-forums');
    } finally {
      await server.stop();
    }
  });

  test('R9-2: 移动端 4 格官方底栏与「我的」个人中心（真实昵称/SVIP/四项统计/夜间开关/设置入口）', async ({ browser }) => {
    const context = await browser.newContext({
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
    });
    const page = await context.newPage();
    try {
      const health = attachHealthTracker(page);
      await waitForAppReady(page);

      const bottomNav = page.getByTestId('mobile-bottom-nav');
      await expect(bottomNav.getByRole('button')).toHaveCount(4);
      await expect(bottomNav.getByTestId('nav-item-home')).toBeVisible();
      await expect(bottomNav.getByTestId('nav-item-forums')).toBeVisible();
      await expect(bottomNav.getByTestId('nav-item-messages')).toBeVisible();
      await expect(bottomNav.getByTestId('nav-item-mine')).toBeVisible();

      await bottomNav.getByTestId('nav-item-mine').click();
      const mineMain = page.locator('main[aria-label="我的"]');
      await expect(mineMain).toBeVisible();

      const profileCard = mineMain.getByTestId('mine-profile-card');
      await expect(profileCard).toBeVisible();
      const profileText = await profileCard.innerText();
      expect(profileText).not.toContain('内嵌网页同步账号');
      await expect(mineMain.getByTestId('mine-svip-badge')).toBeVisible();
      await expect(mineMain.getByTestId('mine-stats-bar')).toBeVisible();

      // 我的收藏 / 浏览历史各是独立入口；「收到的赞」已归到「消息 → 点赞」
      await expect(mineMain.getByTestId('mine-open-bookmarks')).toBeVisible();
      await expect(mineMain.getByTestId('mine-open-history')).toBeVisible();
      await expect(mineMain.getByText('收到的赞')).toHaveCount(0);

      // 夜间模式开关
      const darkToggle = mineMain.getByRole('switch', { name: /夜间|深色/ }).first();
      await expect(darkToggle).toBeVisible();
      await darkToggle.click();
      await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
      await darkToggle.click();
      await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');

      // 水平零溢出
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth > window.innerWidth,
      );
      expect(overflow, '移动端「我的」页面不应出现横向溢出').toBe(false);
      await assertNoBannedTerms(page, 'mine-mobile');

      // 进入设置
      await mineMain.getByTestId('mine-open-settings').click();
      await expect(page.locator('main[aria-label="设置"]')).toBeVisible();

      health.assertClean('r9:mine-mobile');
    } finally {
      await context.close();
    }
  });

  test('R9-3: 贴吧吧内限定搜索胶囊 + 本吧历史分析口径（AI 起草 → 试跑 → 中文确认）+ 0账号不可见', async ({
    page,
    browser,
  }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    // 贴吧头部展示成员/贴子统计
    await expect(forumMain.locator('header').first()).toContainText(/关注|贴子/);

    // 点击「本吧历史分析口径」按钮（吧务可见）
    const profileBtn = forumMain.getByRole('button', { name: /本吧历史分析口径|分析口径/ }).first();
    await expect(profileBtn, '吧务在贴吧页应可见「本吧历史分析口径」入口').toBeVisible();
    await profileBtn.click();

    const modal = page.getByRole('dialog').first();
    await expect(modal).toBeVisible();
    await expect(modal).toContainText('本吧历史分析口径');

    // 切到 AI 起草向导 -> 填写自然语言需求 -> 生成草稿 -> 试跑 -> 填入核对 -> 中文确认保存
    await modal.getByRole('button', { name: /让 AI 帮我设计方案/ }).click();
    await modal.locator('textarea').first().fill('关注引流卖课与重复刷屏，保护正常讨论的老吧友。');
    await modal.getByRole('button', { name: /生成分析方案草稿/ }).click();
    await expect(modal.getByText('草稿说明')).toBeVisible({ timeout: 10_000 });

    const testBtn = modal.getByRole('button', { name: /规则初筛试跑/ });
    if (await testBtn.isVisible()) {
      await testBtn.click();
    }
    await modal.getByRole('button', { name: /填入并核对方案/ }).click();
    await modal.getByRole('button', { name: '保存口径' }).click();
    await expect(modal.getByRole('button', { name: '确认保存' })).toBeVisible();
    await modal.getByRole('button', { name: '确认保存' }).click();
    await expect(modal).toBeHidden({ timeout: 10_000 });

    // 验证贴吧搜索按钮带出 [某吧 ×] 限定胶囊并可点击 × 切全站
    const forumSearchBtn = forumMain.getByRole('button', { name: /搜本吧|搜索本吧|搜索/ }).first();
    if (await forumSearchBtn.isVisible()) {
      await forumSearchBtn.click();
    } else {
      await page.keyboard.press('Control+k');
    }
    const scopeChip = page.getByTestId('search-scope-chip');
    if (await scopeChip.isVisible().catch(() => false)) {
      await expect(scopeChip).toContainText(FIXTURE_FORUM_NAME);
      await scopeChip.getByRole('button', { name: /取消贴吧范围限定/ }).click();
      await expect(scopeChip).toBeHidden();
    }
    await assertNoBannedTerms(page, 'forum-and-search');
    health.assertClean('r9:forum-analysis-and-search');

    // 验证 0 账号/非吧务时「本吧历史分析口径」DOM=0
    let emptyServer: FreshServerHandle | null = null;
    try {
      emptyServer = await startFreshServer({ seedEmpty: true });
      const guestCtx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
      const guestPage = await guestCtx.newPage();
      await waitForAppReady(guestPage, emptyServer.url);
      await expect(guestPage.getByRole('button', { name: /本吧历史分析口径/ })).toHaveCount(0);
      await guestCtx.close();
    } finally {
      if (emptyServer) await emptyServer.stop();
    }
  });

  test('R9-4: ProfileDrawer 0ms 预填秒开 + 管理/封禁 + 历史智能分析（规则初筛/深度语义提示）', async ({
    page,
  }) => {
    // 夹具环境未配置 LLM 模型时，点击「深度语义分析」按设计返回 400 model_not_configured 并在卡片内友好引导去设置配置
    const health = attachHealthTracker(page, {
      allowApiStatus: (status, url) =>
        status === 400 && /\/api\/analysis\/users\/[^/]+\/deep/.test(url),
      allowConsoleError: (text) =>
        /status of 400 \(Bad Request\)/.test(text),
    });
    await waitForAppReady(page);

    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    const userBtn = forumMain.getByRole('button', { name: FIXTURE_USER_NAME, exact: true }).first();
    await userBtn.click();

    const drawer = page.locator(SELECTORS.profileDrawer);
    await expect(drawer).toBeVisible();
    // 0ms 预填应立即展示用户昵称（且非 undefined / 资料加载失败）
    await expect(drawer).toContainText(FIXTURE_USER_NAME, { timeout: 3_000 });
    await expect(drawer.getByText('管理 / 封禁').first()).toBeVisible();

    // 切到「查成分」页签
    await drawer.getByRole('radio', { name: /查成分/ }).click();

    const card = drawer.getByTestId('history-analysis-card');
    await expect(card).toBeVisible();
    await expect(card).toContainText(/通用速览|口径速览|深度分析/);

    const deepBtn = card.getByTestId('history-refresh-deep-btn');
    await expect(deepBtn).toBeVisible();
    await deepBtn.click();
    await expect(card).toContainText(/未配置|去设置配置|语义分析|分析依据/, { timeout: 10_000 });

    await assertNoBannedTerms(page, 'profile-analysis');
    health.assertClean('r9:profile-drawer-analysis');
  });

  test('R9-5: 消息中心 4 页签 + 通知点赞/站务 + 私信发送/降级提示 + 防删持久留存徽标', async ({
    page,
  }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const msgMain = await navigateToPage(page, 'messages');
    await expect(msgMain.getByTestId('msg-tab-replies')).toBeVisible();
    await expect(msgMain.getByTestId('msg-tab-mentions')).toBeVisible();
    await expect(msgMain.getByTestId('msg-tab-notices')).toBeVisible();
    await expect(msgMain.getByTestId('msg-tab-private')).toBeVisible();
    await expect(msgMain.locator('[data-pull-refresh]').first()).toBeVisible();

    // 验证「先读回复 → 上游变 [原回复已删除]」本地留存徽标渲染
    await page.route('**/api/messages/replies**', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            items: [
              {
                id: 'r9-preserved-1',
                thread_id: 10001,
                post_id: 30012,
                cid: null,
                forum_id: 1,
                forum_name: FIXTURE_FORUM_NAME,
                title: '原帖标题依然在本地留存',
                content: '这条回复原本的内容被完整保留了',
                quote_content: '引用的楼层原文',
                author_name: '测试回复者',
                author_portrait: 'tb.1.preserved',
                author_avatar: '',
                is_floor: true,
                created_at: Math.floor(Date.now() / 1000) - 300,
                preserved_deleted: true,
                preserved_thread_deleted: true,
                preserved_at: '2026-12-29 12:00',
              },
            ],
            page: 1,
            has_more: false,
            unread: 1,
          },
        }),
      });
    });
    await msgMain.locator('[data-pull-refresh]').first().dispatchEvent('tp:pull-refresh');
    await expect(msgMain.getByTestId('msg-preserved-deleted-badge')).toBeVisible();
    await expect(msgMain.getByTestId('msg-preserved-deleted-badge')).toContainText('原回复已删 · 本地已留存');
    await expect(msgMain.getByTestId('msg-preserved-thread-badge')).toBeVisible();
    await expect(msgMain.getByTestId('msg-preserved-thread-badge')).toContainText('原帖已删 · 本地已留存');
    await expect(msgMain).toContainText('这条回复原本的内容被完整保留了');
    await page.unroute('**/api/messages/replies**');

    // 验证「通知」页签：点赞提醒 + mo/q/pmc 站务入口 + 吧主通知
    await msgMain.getByTestId('msg-tab-notices').click();
    await expect(msgMain.getByTestId('msg-tab-notices')).toHaveAttribute('aria-selected', 'true');
    await expect(msgMain).toContainText(/赞|站务|系统/);
    await assertNoBannedTerms(page, 'messages-notices');

    // 验证「私信」页签：pm-contact-item + 发送与 degraded 诚实降级提示
    await msgMain.getByTestId('msg-tab-private').click();
    const contacts = msgMain.getByTestId('pm-contact-item');
    await expect(contacts.first()).toBeVisible();
    await contacts.first().click();

    await page.route('**/api/messages/private/send', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            sent: false,
            degraded: true,
            reason: '当前网页端私信通道暂受限，请前往贴吧网页/App 继续发送。',
            fallback_url: 'https://tieba.baidu.com/im/pcmsg',
          },
        }),
      });
    });

    const box = msgMain.locator('textarea').first();
    await expect(box).toBeVisible();
    await box.fill('Round 9 降级提示测试消息');
    await msgMain.getByRole('button', { name: '发送' }).click();
    await expect(msgMain).toContainText(/暂受限|前往贴吧/);
    await page.unroute('**/api/messages/private/send');

    await assertNoBannedTerms(page, 'messages-private');
    await auditDomHealth(page, 'r9:messages-full');
    health.assertClean('r9:messages-4tabs');
  });
});
