import type { Locator, Page } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_FORUM_NAME,
  FIXTURE_THREAD_TITLE,
  SELECTORS,
  openForum,
  openThread,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

/** 本轮原生体验改造的端到端断言（手机视口） */
test.describe('移动端原生体验', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

  let server: FreshServerHandle;

  test.beforeAll(async () => {
    server = await startFreshServer();
  });

  test.afterAll(async () => {
    await server?.stop();
  });

  const bottomNav = (page: Page, key: 'home' | 'forums' | 'messages' | 'mine'): Locator =>
    page.locator(SELECTORS.mobileBottomNav).getByTestId(`nav-item-${key}`);

  async function openMine(page: Page): Promise<Locator> {
    await bottomNav(page, 'mine').click();
    const mine = page.locator('main[aria-label="我的"]');
    await expect(mine).toBeVisible();
    await expect(mine.getByTestId('mine-profile-card')).toBeVisible();
    return mine;
  }

  test('首页「推荐 | 热点」切换、热点话题页、卡片直接点赞', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, server.url);

    await expect(page.getByTestId('home-tab-recommend')).toHaveAttribute('aria-selected', 'true');
    const card = page.getByTestId('home-recommend-feed').getByTestId('feed-card').first();
    const agree = card.getByTestId('feed-card-actions').getByRole('button', { name: /^(取消)?点赞$/ });
    await expect(agree).toHaveAttribute('aria-pressed', 'false');
    const before = Number((await agree.innerText()).trim());
    expect(Number.isFinite(before), '首张卡片应展示具体点赞数').toBe(true);
    await agree.click();
    await expect(agree).toHaveAttribute('aria-pressed', 'true');
    await expect(agree).toHaveText(String(before + 1));
    // 点赞不应顺带打开帖子
    await expect(page.locator('article[data-pid]')).toHaveCount(0);

    await page.getByTestId('home-tab-hot').click();
    await expect(page.getByTestId('home-tab-hot')).toHaveAttribute('aria-selected', 'true');
    const topic = page.getByTestId('hot-topic-item').first();
    await expect(topic).toBeVisible();
    await topic.click();
    const topicView = page.getByTestId('hot-topic-view');
    await expect(topicView).toBeVisible();
    await expect(topicView.getByRole('heading', { level: 1 })).toContainText('#');
    await auditDomHealth(page, 'r10:hot-topic');
    await page.getByTestId('topic-back-btn').click();
    await expect(page.getByTestId('hot-topic-item').first()).toBeVisible();

    health.assertClean('r10:home');
  });

  test('帖子页：干净筛选条、Lv 胶囊、楼中楼浮层、点楼层原生回复', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, server.url);
    await openForum(page, FIXTURE_FORUM_NAME);
    const thread = await openThread(page);

    const filterBar = thread.getByRole('tablist', { name: '回复筛选' }).locator('..');
    await expect(filterBar).toBeVisible();
    expect(await filterBar.innerText()).not.toMatch(/🔍|···|⋯/);
    await expect(filterBar.getByRole('button', { name: /搜索|更多/ })).toHaveCount(0);

    const pill = thread.locator('.lv-diamond:visible').first();
    await expect(pill).toBeVisible();
    const shape = await pill.evaluate((el) => {
      const style = getComputedStyle(el);
      const rect = el.getBoundingClientRect();
      return {
        prefix: getComputedStyle(el, '::before').content,
        radius: parseFloat(style.borderTopLeftRadius),
        transform: style.transform,
        width: rect.width,
        height: rect.height,
      };
    });
    expect(shape.prefix).toContain('Lv.');
    expect(shape.radius).toBeGreaterThan(0);
    expect(shape.transform).toBe('none');
    expect(shape.width, '等级胶囊应是横向的').toBeGreaterThan(shape.height);

    await thread.getByTestId('post-open-comments').first().click();
    const sheet = page.getByTestId('floor-comments-sheet');
    await expect(sheet).toBeVisible();
    await auditDomHealth(page, 'r10:floor-sheet');
    await sheet.getByRole('button', { name: '关闭' }).first().click();
    await expect(sheet).toBeHidden();

    await thread.locator('article[data-pid] .text-read').first().click();
    const composer = page.getByTestId('reply-composer-sheet');
    await expect(composer).toBeVisible();
    await expect(composer.getByTestId('reply-composer-textarea')).toBeVisible();
    await composer.getByRole('button', { name: '关闭' }).first().click();
    await expect(composer).toBeHidden();

    health.assertClean('r10:thread');
  });

  test('全屏搜索页 4 个分页：综合 / 吧 / 贴 / 人', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, server.url);

    await page.getByTestId('mobile-search-btn').click();
    const search = page.locator('main[aria-label="搜索"]');
    await expect(search).toBeVisible();
    const input = search.getByLabel('搜索关键词');
    await input.fill('城市');
    await input.press('Enter');

    const tabs = search.getByRole('tablist', { name: '搜索结果分类' }).getByRole('tab');
    await expect(tabs).toHaveText([/^综合/, /^吧/, /^贴/, /^人/]);
    for (const id of ['all', 'forums', 'posts', 'users']) {
      const tab = search.getByTestId(`search-tab-${id}`);
      await tab.click();
      await expect(tab).toHaveAttribute('aria-selected', 'true');
      await auditDomHealth(page, `r10:search-${id}`);
    }

    health.assertClean('r10:search');
  });

  test('「我的」各入口进独立页，自己的主页没有「管理 / 封禁」', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, server.url);

    let mine = await openMine(page);
    await expect(mine.getByText('收到的赞')).toHaveCount(0);
    // 吧务能力只留一个「吧务工作台」入口，不再平铺三行
    for (const name of [/^(待审箱|巡检待审)/, /^(规则与巡检|吧规与判定)/, /^批量/]) {
      await expect(mine.getByRole('button', { name })).toHaveCount(0);
    }

    for (const [testId, title] of [
      ['mine-open-bookmarks', '我的收藏'],
      ['mine-open-history', '浏览历史'],
      ['mine-open-modhub', '吧务工作台'],
    ] as const) {
      await mine.getByTestId(testId).click();
      await expect(page.locator(`main[aria-label="${title}"]`)).toBeVisible();
      await page.getByTestId('mobile-back-btn').filter({ visible: true }).first().click();
      mine = page.locator('main[aria-label="我的"]');
      await expect(mine).toBeVisible();
    }

    const profile = page.locator(SELECTORS.profileDrawer);
    for (const [stat, tabName] of [
      [/关注$/, '关注'],
      [/粉丝$/, '粉丝'],
      [/贴子$/, '贴子'],
    ] as const) {
      await mine.getByTestId('mine-stats-bar').getByRole('button', { name: stat }).click();
      await expect(profile).toBeVisible();
      await expect(
        profile.getByRole('radiogroup', { name: '用户档案页签' }).getByRole('radio', { name: tabName, exact: true }),
      ).toHaveAttribute('aria-checked', 'true');
      expect(Math.round((await profile.boundingBox())?.width ?? 0), '手机端个人主页应全屏').toBe(390);
      await expect(profile.getByRole('button', { name: '管理 / 封禁' })).toHaveCount(0);
      await expect(profile.getByRole('radio', { name: '管理 / 封禁' })).toHaveCount(0);
      await profile.getByRole('button', { name: '关闭档案' }).first().click();
      await expect(profile).toBeHidden();
    }

    health.assertClean('r10:mine');
  });

  test('浏览历史记录刚看过的帖子', async ({ page, request }) => {
    const health = attachHealthTracker(page);
    // 先清空历史，确保看到的记录来自本次浏览
    await request.delete(`${server.url}/api/history`);
    await waitForAppReady(page, server.url);

    let mine = await openMine(page);
    await mine.getByTestId('mine-open-history').click();
    const history = page.locator('main[aria-label="浏览历史"]');
    await expect(history).toBeVisible();
    await expect(history.getByText(FIXTURE_THREAD_TITLE)).toHaveCount(0);

    await openForum(page, FIXTURE_FORUM_NAME);
    await openThread(page, FIXTURE_THREAD_TITLE);
    await page.getByTestId('mobile-back-btn').filter({ visible: true }).first().click();

    mine = await openMine(page);
    await mine.getByTestId('mine-open-history').click();
    await expect(history.getByText(FIXTURE_THREAD_TITLE).first()).toBeVisible();

    health.assertClean('r10:history');
  });

  test('消息「通知」总览与各分类详情', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, server.url);
    await bottomNav(page, 'messages').click();
    const messages = page.locator('main[aria-label="消息"]');
    await expect(messages.getByTestId('msg-tab-notices')).toHaveAttribute('aria-selected', 'true');
    await expect(messages.getByTestId('msg-tab-private')).toBeVisible();

    for (const [key, label] of [
      ['agree', '点赞'],
      ['replies', '回复'],
      ['mentions', '@我的'],
      ['fans', '粉丝'],
      ['bazhu', '吧主通知'],
    ] as const) {
      const row = messages.getByTestId(`msg-tab-${key}`);
      await expect(row).toContainText(label);
      await row.click();
      await expect(messages.getByRole('heading', { name: label, exact: true })).toBeVisible();
      await auditDomHealth(page, `r10:messages-${key}`);
      await messages.getByTestId('msg-back-btn').click();
    }

    health.assertClean('r10:messages');
  });
});
