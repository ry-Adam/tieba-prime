import { expect, test, type BrowserContext, type CDPSession, type Page, type Route } from '@playwright/test';
import {
  acceptDisclaimer,
  closeAssistant,
  closeProfile,
  FIXTURE_FORUM_NAME,
  FIXTURE_THREAD_TITLE,
  navigateToPage,
  openAssistant,
  openProfileBySearch,
  SELECTORS,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';

interface Deferred<T = void> {
  promise: Promise<T>;
  resolve: (value: T | PromiseLike<T>) => void;
}

function createDeferred<T = void>(): Deferred<T> {
  let resolve!: (value: T | PromiseLike<T>) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

function envelope<T>(data: T): string {
  return JSON.stringify({ ok: true, data });
}

function makeAuthor(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    portrait: 'tb.1.chaos',
    user_id: 900001,
    tieba_uid: 900001,
    user_name: 'chaos_user',
    nick_name: '韧性测试员',
    avatar_url: '',
    level: 7,
    ip_location: '北京',
    is_bawu: false,
    local_note: null,
    ...overrides,
  };
}

function makeThreadSummary(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  const now = Math.floor(Date.now() / 1000);
  return {
    tid: 990001,
    fid: 1001,
    fname: '城市漫游',
    title: '默认测试帖子',
    snippet: '默认摘要',
    author: makeAuthor(),
    reply_num: 12,
    view_num: 128,
    agree_num: 5,
    create_time: now - 3600,
    last_time: now - 60,
    is_top: false,
    is_good: false,
    is_ad: false,
    images: [],
    badges: [],
    display_mode: 'normal',
    ...overrides,
  };
}

function makePost(floor: number, overrides: Record<string, unknown> = {}): Record<string, unknown> {
  const now = Math.floor(Date.now() / 1000);
  return {
    pid: 880000 + floor,
    tid: 3001,
    fid: 1001,
    floor,
    author: makeAuthor({ portrait: `tb.1.floor${floor}`, nick_name: `测试楼层${floor}` }),
    content: `第 ${floor} 楼正常内容`,
    images: [],
    videos: [],
    create_time: now - (300 - floor) * 10,
    agree_num: 0,
    sub_comment_num: 0,
    comments: [],
    is_thread_author: floor === 1,
    badges: [],
    display_mode: 'normal',
    ...overrides,
  };
}

async function readCdpMetrics(cdp: CDPSession): Promise<{ nodes: number; jsEventListeners: number }> {
  await cdp.send('HeapProfiler.collectGarbage');
  await cdp.send('HeapProfiler.collectGarbage');
  const { metrics } = await cdp.send('Performance.getMetrics');
  const find = (name: string) => metrics.find((m) => m.name === name)?.value ?? 0;
  return {
    nodes: Math.round(find('Nodes')),
    jsEventListeners: Math.round(find('JSEventListeners')),
  };
}

function trackPageErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on('pageerror', (err) => {
    errors.push(err.stack || err.message || String(err));
  });
  return errors;
}

async function dispatchImeKey(
  page: Page,
  selector: string,
  eventType: 'keydown',
  init: { key: string; code?: string; keyCode: number; isComposing?: boolean; ctrlKey?: boolean; metaKey?: boolean },
): Promise<{ defaultPrevented: boolean }> {
  return page.locator(selector).evaluate(
    (el, payload) => {
      const ev = new KeyboardEvent(payload.type, {
        key: payload.init.key,
        code: payload.init.code ?? (payload.init.key === 'Enter' ? 'Enter' : ''),
        bubbles: true,
        cancelable: true,
        composed: true,
        ctrlKey: payload.init.ctrlKey ?? false,
        metaKey: payload.init.metaKey ?? false,
      });
      Object.defineProperty(ev, 'keyCode', { get: () => payload.init.keyCode });
      Object.defineProperty(ev, 'which', { get: () => payload.init.keyCode });
      Object.defineProperty(ev, 'isComposing', { get: () => Boolean(payload.init.isComposing) });
      el.dispatchEvent(ev);
      return { defaultPrevented: ev.defaultPrevented };
    },
    { type: eventType, init },
  );
}

async function dispatchComposition(
  page: Page,
  selector: string,
  type: 'compositionstart' | 'compositionupdate' | 'compositionend',
  data: string,
): Promise<void> {
  await page.locator(selector).evaluate(
    (el, payload) => {
      const ev = new CompositionEvent(payload.type, {
        data: payload.data,
        bubbles: true,
        cancelable: true,
      });
      el.dispatchEvent(ev);
    },
    { type, data },
  );
}

async function waitForDialogClose(page: Page, selector: string): Promise<void> {
  await expect(page.locator(selector)).toBeHidden();
}

/** On mobile, inactive tabs use `invisible pointer-events-none` + `aria-hidden="true"` instead of `.hidden`. */
const ACTIVE_MAIN = 'main:not(.hidden):not([aria-hidden="true"])';

async function openThreadViaHomeOrForum(page: Page, forumName: string, threadTitle: string): Promise<void> {
  const forumsTab = page.getByTestId('home-tab-forums').first();
  if (await forumsTab.isVisible().catch(() => false)) {
    await forumsTab.click();
    await expect(page.locator(SELECTORS.homeFrequentForums).first()).toBeVisible();
  }
  const main = page.locator(SELECTORS.activeMain).first();
  await main.getByRole('button', { name: new RegExp(forumName) }).first().click();
  const forumMain = page.locator(`main[aria-label="${forumName}吧"]`);
  await expect(forumMain).toBeVisible();
  const target = forumMain.locator('article h3 [role="button"]', { hasText: threadTitle }).first();
  await expect(target).toBeVisible();
  await target.click();
  await expect(page.locator(SELECTORS.activeMain).locator('[data-testid="thread-title"]').first()).toBeVisible();
}

async function openForumFromHome(page: Page, forumName: string): Promise<void> {
  await navigateToPage(page, 'home');
  const forumsTab = page.getByTestId('home-tab-forums').first();
  if (await forumsTab.isVisible().catch(() => false)) {
    await forumsTab.click();
    await expect(page.locator(SELECTORS.homeFrequentForums).first()).toBeVisible();
  }
  const main = page.locator(SELECTORS.activeMain).first();
  await main.getByRole('button', { name: new RegExp(forumName) }).first().click();
}

async function openSearchView(page: Page): Promise<void> {
  const mobileBtn = page.getByTestId('mobile-search-btn');
  const desktopBtn = page.getByTestId('topbar-full-search-btn');
  if (await mobileBtn.isVisible().catch(() => false)) {
    await mobileBtn.click();
  } else {
    await desktopBtn.click();
  }
  await expect(page.locator('input[aria-label="搜索关键词"]')).toBeVisible();
}

async function createIsolatedContext(
  browser: import('@playwright/test').Browser,
  baseURL: string,
  options: Parameters<import('@playwright/test').Browser['newContext']>[0] = {},
): Promise<{ context: BrowserContext; page: Page; errors: string[] }> {
  const context = await browser.newContext({ baseURL, ...options });
  await acceptDisclaimer(context);
  const page = await context.newPage();
  const errors = trackPageErrors(page);
  return { context, page, errors };
}

test.describe('Chaos & Resilience Suite', () => {
  let server: FreshServerHandle;

  test.beforeAll(async () => {
    server = await startFreshServer();
  });

  test.afterAll(async () => {
    if (server) await server.stop();
  });

  test('1. Deterministic out-of-order network races (forum, search, thread, optimistic agree)', async ({ browser }) => {
    test.setTimeout(45_000);
    const { context, page, errors } = await createIsolatedContext(browser, server.url, {
      viewport: { width: 1440, height: 900 },
    });

    try {
      // --- Race A: Forum switch (Forum A delayed, Forum B resolves first, Forum A released late) ---
      const forumAReqSeen = createDeferred<void>();
      const releaseForumA = createDeferred<void>();
      const forumBResolved = createDeferred<void>();

      await page.route('**/api/forums/1001/threads*', async (route: Route) => {
        forumAReqSeen.resolve();
        await releaseForumA.promise;
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: envelope({
            items: [
              makeThreadSummary({
                tid: 9101,
                fid: 1001,
                fname: '城市漫游',
                title: 'STALE_FORUM_A_MARKER',
              }),
            ],
            has_more: false,
            next_page: 2,
          }),
        });
      });

      await page.route('**/api/forums/1002/threads*', async (route: Route) => {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: envelope({
            items: [
              makeThreadSummary({
                tid: 9201,
                fid: 1002,
                fname: '胶片日记',
                title: 'FRESH_FORUM_B_MARKER',
              }),
            ],
            has_more: false,
            next_page: 2,
          }),
        });
        forumBResolved.resolve();
      });

      await waitForAppReady(page, '/');
      await openForumFromHome(page, '城市漫游');
      await forumAReqSeen.promise;

      // Switch immediately to Forum B while Forum A is still held in flight
      await page.locator(SELECTORS.topbarNav).getByTestId('nav-item-home').first().click();
      const forumsTab = page.getByTestId('home-tab-forums').first();
      await forumsTab.click();
      await page.locator(SELECTORS.activeMain).first().getByRole('button', { name: /胶片日记/ }).first().click();

      await forumBResolved.promise;
      const activeMain = page.locator(SELECTORS.activeMain).first();
      await expect(activeMain.getByRole('heading', { name: /胶片日记吧/ }).first()).toBeVisible();
      await expect(activeMain.getByText('FRESH_FORUM_B_MARKER')).toBeVisible();

      // Now release stale Forum A response and verify zero cross-forum overwrite
      releaseForumA.resolve();
      await page.waitForTimeout(150);
      await expect(activeMain.getByRole('heading', { name: /胶片日记吧/ }).first()).toBeVisible();
      await expect(activeMain.getByText('FRESH_FORUM_B_MARKER')).toBeVisible();
      await expect(activeMain.getByText('STALE_FORUM_A_MARKER')).toHaveCount(0);

      await page.unroute('**/api/forums/1001/threads*');
      await page.unroute('**/api/forums/1002/threads*');

      // --- Race B: Search race ("老街" held, "夜景" resolves first, "老街" released late) ---
      const oldStreetSeen = createDeferred<void>();
      const releaseOldStreet = createDeferred<void>();
      const nightResolved = createDeferred<void>();

      const handleSearchRoute = async (route: Route) => {
        const url = new URL(route.request().url());
        const q = url.searchParams.get('q') ?? url.searchParams.get('word') ?? url.searchParams.get('query') ?? '';
        const isThreads = url.pathname === '/api/search/threads';
        const isPosts = url.pathname === '/api/search/posts';
        const isForums = url.pathname === '/api/search/forums';

        if (q.includes('老街')) {
          oldStreetSeen.resolve();
          await releaseOldStreet.promise;
          if (isThreads) {
            return route.fulfill({
              status: 200,
              contentType: 'application/json',
              body: envelope({
                items: [
                  {
                    tid: 7101,
                    fid: 1001,
                    fname: '城市漫游',
                    title: 'STALE_SEARCH_OLD_STREET_MARKER',
                    snippet: 'stale snippet',
                    author_name: '陈旧作者',
                    author_portrait: 'tb.1.stale',
                    reply_num: 1,
                    created_at: Math.floor(Date.now() / 1000),
                  },
                ],
                has_more: false,
                page: 1,
              }),
            });
          }
          if (isPosts) {
            return route.fulfill({
              status: 200,
              contentType: 'application/json',
              body: envelope({
                items: [
                  {
                    tid: 7101,
                    pid: 71011,
                    cid: null,
                    fid: 1001,
                    fname: '城市漫游',
                    title: 'STALE_SEARCH_OLD_STREET_MARKER',
                    content: 'stale post',
                    author_name: '陈旧作者',
                    author_portrait: 'tb.1.stale',
                    is_floor: true,
                    is_reply: false,
                    create_time: Math.floor(Date.now() / 1000),
                  },
                ],
                has_more: false,
                page: 1,
              }),
            });
          }
          if (isForums) {
            return route.fulfill({
              status: 200,
              contentType: 'application/json',
              body: envelope({ items: [], has_more: false }),
            });
          }
          return route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: envelope({ items: [] }),
          });
        }

        if (q.includes('夜景')) {
          if (isThreads) {
            await route.fulfill({
              status: 200,
              contentType: 'application/json',
              body: envelope({
                items: [
                  {
                    tid: 7201,
                    fid: 1001,
                    fname: '城市漫游',
                    title: 'FRESH_SEARCH_NIGHT_MARKER',
                    snippet: 'fresh snippet',
                    author_name: '最新作者',
                    author_portrait: 'tb.1.fresh',
                    reply_num: 9,
                    created_at: Math.floor(Date.now() / 1000),
                  },
                ],
                has_more: false,
                page: 1,
              }),
            });
            nightResolved.resolve();
            return;
          }
          if (isPosts) {
            return route.fulfill({
              status: 200,
              contentType: 'application/json',
              body: envelope({
                items: [
                  {
                    tid: 7201,
                    pid: 72011,
                    cid: null,
                    fid: 1001,
                    fname: '城市漫游',
                    title: 'FRESH_SEARCH_NIGHT_MARKER',
                    content: 'fresh post',
                    author_name: '最新作者',
                    author_portrait: 'tb.1.fresh',
                    is_floor: true,
                    is_reply: false,
                    create_time: Math.floor(Date.now() / 1000),
                  },
                ],
                has_more: false,
                page: 1,
              }),
            });
          }
          if (isForums) {
            return route.fulfill({
              status: 200,
              contentType: 'application/json',
              body: envelope({ items: [], has_more: false }),
            });
          }
          return route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: envelope({ items: [] }),
          });
        }

        return route.continue();
      };

      await page.route('**/api/search/**', handleSearchRoute);
      await page.route('**/api/users/search*', handleSearchRoute);

      await openSearchView(page);
      const searchInput = page.locator('input[aria-label="搜索关键词"]');
      await searchInput.fill('老街');
      await searchInput.press('Enter');
      await oldStreetSeen.promise;

      // Immediately submit second query while first is still held
      await searchInput.fill('夜景');
      await searchInput.press('Enter');
      await nightResolved.promise;

      const searchMain = page.locator(SELECTORS.activeMain).first();
      await expect(searchMain.getByText('FRESH_SEARCH_NIGHT_MARKER').first()).toBeVisible();

      // Release stale "老街" responses late and confirm ZERO overwrite
      releaseOldStreet.resolve();
      await page.waitForTimeout(150);
      await expect(searchMain.getByText('FRESH_SEARCH_NIGHT_MARKER').first()).toBeVisible();
      await expect(searchMain.getByText('STALE_SEARCH_OLD_STREET_MARKER')).toHaveCount(0);

      await page.unroute('**/api/search/**');
      await page.unroute('**/api/users/search*');

      // --- Race C: Thread switch race (Thread A delayed -> Thread B resolves first -> A released late) ---
      const threadASeen = createDeferred<void>();
      const releaseThreadA = createDeferred<void>();
      const threadBResolved = createDeferred<void>();

      await page.route('**/api/threads/3001?*', async (route: Route) => {
        threadASeen.resolve();
        await releaseThreadA.promise;
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: envelope({
            thread: makeThreadSummary({ tid: 3001, fid: 1001, fname: '城市漫游', title: 'STALE_THREAD_A_MARKER' }),
            posts: [makePost(1, { tid: 3001, content: 'stale thread A body' })],
            video: null,
            page: 1,
            total_pages: 1,
            has_more: false,
          }),
        });
      });

      await page.route('**/api/threads/3011?*', async (route: Route) => {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: envelope({
            thread: makeThreadSummary({ tid: 3011, fid: 1002, fname: '胶片日记', title: 'FRESH_THREAD_B_MARKER' }),
            posts: [makePost(1, { tid: 3011, fid: 1002, content: 'fresh thread B body' })],
            video: null,
            page: 1,
            total_pages: 1,
            has_more: false,
          }),
        });
        threadBResolved.resolve();
      });

      await page.evaluate(() => {
        window.dispatchEvent(
          new CustomEvent('tiebaprime:deep-link', {
            detail: { deepLink: 'tiebaprime://open?kind=thread&tid=3001&fid=1001' },
          }),
        );
      });
      await threadASeen.promise;

      await page.evaluate(() => {
        window.dispatchEvent(
          new CustomEvent('tiebaprime:deep-link', {
            detail: { deepLink: 'tiebaprime://open?kind=thread&tid=3011&fid=1002' },
          }),
        );
      });
      await threadBResolved.promise;

      const threadMain = page.locator(SELECTORS.activeMain).first();
      await expect(threadMain.getByTestId('thread-title')).toContainText('FRESH_THREAD_B_MARKER');
      releaseThreadA.resolve();
      await page.waitForTimeout(150);
      await expect(threadMain.getByTestId('thread-title')).toContainText('FRESH_THREAD_B_MARKER');
      await expect(threadMain.getByText('STALE_THREAD_A_MARKER')).toHaveCount(0);

      // --- Race D: Optimistic agree colliding with HTTP 500 -> graceful rollback + error toast ---
      const agreeSeen = createDeferred<void>();
      const releaseAgree = createDeferred<void>();
      await page.route('**/api/threads/3011/agree', async (route: Route) => {
        agreeSeen.resolve();
        await releaseAgree.promise;
        await route.fulfill({
          status: 500,
          contentType: 'application/json',
          body: JSON.stringify({ ok: false, error: '服务端临时错误', code: 'internal_error' }),
        });
      });

      const agreeBtn = threadMain.getByTestId('op-agree-btn');
      const beforePressed = await agreeBtn.getAttribute('aria-pressed');
      const beforeLabel = (await agreeBtn.textContent())?.trim() ?? '';
      await agreeBtn.click();
      await agreeSeen.promise;

      // Optimistic flip should be visible while request is in flight
      await expect(agreeBtn).toHaveAttribute('aria-pressed', beforePressed === 'true' ? 'false' : 'true');

      // Fail with 500 -> must roll back cleanly and surface error feedback
      releaseAgree.resolve();
      await expect(agreeBtn).toHaveAttribute('aria-pressed', beforePressed ?? 'false');
      await expect(agreeBtn).toHaveText(new RegExp(beforeLabel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));
      await expect(page.getByText(/点赞失败|服务端临时错误/).first()).toBeVisible();

      expect(errors, `Uncaught pageerror(s): ${errors.join('\n')}`).toEqual([]);
    } finally {
      await context.close();
    }
  });

  test('2. Chinese IME 3-quirk sequence guard on mobile inputs (Chrome/Gboard + Safari/Sogou)', async ({ browser }) => {
    test.setTimeout(40_000);
    const { context, page, errors } = await createIsolatedContext(browser, server.url, {
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
    });

    const findings: string[] = [];

    try {
      await waitForAppReady(page, '/');

      // --- Target A: SearchBarHeader ---
      let searchRequests = 0;
      await page.route('**/api/search/**', async (route: Route) => {
        searchRequests += 1;
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: envelope({ items: [], has_more: false, page: 1 }),
        });
      });
      await page.route('**/api/users/search*', async (route: Route) => {
        await route.fulfill({ status: 200, contentType: 'application/json', body: envelope({ items: [] }) });
      });

      await openSearchView(page);
      const searchSelector = 'input[aria-label="搜索关键词"]';
      const searchInput = page.locator(searchSelector);
      await searchInput.fill('老街夜景');

      // Quirk A: Chrome/Gboard compositionstart -> Enter (keyCode 229, isComposing: true)
      searchRequests = 0;
      await dispatchComposition(page, searchSelector, 'compositionstart', '');
      const quirkA = await dispatchImeKey(page, searchSelector, 'keydown', {
        key: 'Enter',
        keyCode: 229,
        isComposing: true,
      });
      await page.waitForTimeout(80);
      expect(quirkA.defaultPrevented, 'SearchBarHeader Quirk A must preventDefault').toBe(true);
      expect(searchRequests, 'SearchBarHeader Quirk A must NOT submit search').toBe(0);

      // Quirk C: Android Gboard Unidentified (keyCode 229)
      const quirkC = await dispatchImeKey(page, searchSelector, 'keydown', {
        key: 'Unidentified',
        keyCode: 229,
        isComposing: false,
      });
      await page.waitForTimeout(60);
      expect(quirkC.defaultPrevented, 'SearchBarHeader Quirk C must not submit').toBe(false);
      expect(searchRequests, 'SearchBarHeader Quirk C must NOT submit search').toBe(0);

      // Quirk B: Safari / Sogou classic bug — compositionend followed within < 15ms by Enter (keyCode 13, isComposing: false)
      await dispatchComposition(page, searchSelector, 'compositionupdate', '老街夜景');
      await dispatchComposition(page, searchSelector, 'compositionend', '老街夜景');
      const quirkB = await dispatchImeKey(page, searchSelector, 'keydown', {
        key: 'Enter',
        keyCode: 13,
        isComposing: false,
      });
      await page.waitForTimeout(120);
      if (!quirkB.defaultPrevented || searchRequests > 0) {
        findings.push(
          `[SearchBarHeader Quirk B - Safari/Sogou] Post-compositionend Enter (<15ms) was NOT guarded (defaultPrevented=${quirkB.defaultPrevented}, searchRequests=${searchRequests})`,
        );
      }

      // After > 120ms settle, normal Enter DOES submit cleanly
      searchRequests = 0;
      await page.waitForTimeout(150);
      await searchInput.press('Enter');
      await expect.poll(() => searchRequests, { timeout: 3000 }).toBeGreaterThan(0);

      await page.unroute('**/api/search/**');
      await page.unroute('**/api/users/search*');

      // --- Target B: CommandPalette ---
      await page.keyboard.press('Control+k');
      const paletteInputSel = SELECTORS.paletteInput;
      await expect(page.locator(paletteInputSel)).toBeVisible();
      await page.locator(paletteInputSel).fill('城市漫游');

      // Quirk A
      await dispatchComposition(page, paletteInputSel, 'compositionstart', '');
      await dispatchImeKey(page, paletteInputSel, 'keydown', {
        key: 'Enter',
        keyCode: 229,
        isComposing: true,
      });
      await page.waitForTimeout(60);
      await expect(page.locator(SELECTORS.paletteDialog), 'CommandPalette Quirk A must stay open').toBeVisible();

      // Quirk C
      await dispatchImeKey(page, paletteInputSel, 'keydown', {
        key: 'Unidentified',
        keyCode: 229,
        isComposing: false,
      });
      await page.waitForTimeout(60);
      await expect(page.locator(SELECTORS.paletteDialog), 'CommandPalette Quirk C must stay open').toBeVisible();

      // Quirk B: compositionend -> <15ms Enter (keyCode 13, isComposing: false)
      await dispatchComposition(page, paletteInputSel, 'compositionupdate', '城市漫游');
      await dispatchComposition(page, paletteInputSel, 'compositionend', '城市漫游');
      const palQuirkB = await dispatchImeKey(page, paletteInputSel, 'keydown', {
        key: 'Enter',
        keyCode: 13,
        isComposing: false,
      });
      await page.waitForTimeout(120);
      const palClosedEarly = !(await page.locator(SELECTORS.paletteDialog).isVisible().catch(() => false));
      if (!palQuirkB.defaultPrevented || palClosedEarly) {
        findings.push(
          `[CommandPalette Quirk B - Safari/Sogou] Post-compositionend Enter (<15ms) prematurely closed/submitted palette (defaultPrevented=${palQuirkB.defaultPrevented}, closedEarly=${palClosedEarly})`,
        );
      }

      // If still open, verify normal Enter after settle submits cleanly
      if (!palClosedEarly) {
        await page.waitForTimeout(150);
        await page.locator(paletteInputSel).press('Enter');
        await waitForDialogClose(page, SELECTORS.paletteDialog);
      }

      // --- Target C: AssistantComposer ---
      let assistantPosts = 0;
      await page.route('**/api/assistant/**', async (route: Route) => {
        if (route.request().method() === 'POST') assistantPosts += 1;
        await route.continue();
      });
      const drawer = await openAssistant(page);
      const composerSel = 'aside textarea';
      const composer = drawer.locator('textarea').first();
      if (await composer.isVisible().catch(() => false)) {
        const disabled = await composer.isDisabled().catch(() => true);
        if (!disabled) {
          await composer.fill('你好助手');
          // Quirk A
          await dispatchComposition(page, composerSel, 'compositionstart', '');
          await dispatchImeKey(page, composerSel, 'keydown', {
            key: 'Enter',
            keyCode: 229,
            isComposing: true,
          });
          await page.waitForTimeout(60);
          expect(assistantPosts, 'AssistantComposer Quirk A must NOT send').toBe(0);

          // Quirk C
          await dispatchImeKey(page, composerSel, 'keydown', {
            key: 'Unidentified',
            keyCode: 229,
            isComposing: false,
          });
          await page.waitForTimeout(60);
          expect(assistantPosts, 'AssistantComposer Quirk C must NOT send').toBe(0);

          // Quirk B
          await dispatchComposition(page, composerSel, 'compositionupdate', '你好助手');
          await dispatchComposition(page, composerSel, 'compositionend', '你好助手');
          const asstQuirkB = await dispatchImeKey(page, composerSel, 'keydown', {
            key: 'Enter',
            keyCode: 13,
            isComposing: false,
          });
          await page.waitForTimeout(100);
          if (asstQuirkB.defaultPrevented || assistantPosts > 0) {
            findings.push(
              `[AssistantComposer Quirk B - Safari/Sogou] Post-compositionend Enter (<15ms) triggered submit (defaultPrevented=${asstQuirkB.defaultPrevented}, assistantPosts=${assistantPosts})`,
            );
          }
        } else {
          console.log('[IME] AssistantComposer textarea disabled (no model configured in fixture mode)');
        }
      } else {
        console.log('[IME] AssistantComposer textarea not visible (no model configured in fixture mode)');
      }
      await closeAssistant(page, 'button');

      // --- Target D: ReplyComposerSheet (uses Ctrl/Meta+Enter) ---
      await page.evaluate(() => {
        window.dispatchEvent(
          new CustomEvent('tiebaprime:deep-link', {
            detail: { deepLink: 'tiebaprime://open?kind=thread&tid=3001&fid=1001' },
          }),
        );
      });
      await expect(page.locator(SELECTORS.activeMain).getByTestId('thread-title')).toBeVisible();
      const quickReply = page.getByTestId('thread-quick-reply-bar').getByRole('button', { name: /写一条回复/ });
      if (await quickReply.isVisible().catch(() => false)) {
        await quickReply.click();
        const replySheet = page.getByTestId('reply-composer-sheet');
        await expect(replySheet).toBeVisible();
        const replySel = '[data-testid="reply-composer-textarea"]';
        await page.locator(replySel).fill('测试回复');
        let replyPosts = 0;
        await page.route('**/api/threads/3001/reply', async (route: Route) => {
          replyPosts += 1;
          await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: envelope({ ok: true, pid: 99999, message: 'ok' }),
          });
        });
        await dispatchComposition(page, replySel, 'compositionstart', '');
        await dispatchImeKey(page, replySel, 'keydown', {
          key: 'Enter',
          keyCode: 229,
          isComposing: true,
          ctrlKey: true,
        });
        await page.waitForTimeout(60);
        expect(replyPosts, 'ReplyComposerSheet Quirk A must NOT submit').toBe(0);

        await dispatchImeKey(page, replySel, 'keydown', {
          key: 'Unidentified',
          keyCode: 229,
          isComposing: false,
        });
        await page.waitForTimeout(60);
        expect(replyPosts, 'ReplyComposerSheet Quirk C must NOT submit').toBe(0);

        await dispatchComposition(page, replySel, 'compositionupdate', '测试回复');
        await dispatchComposition(page, replySel, 'compositionend', '测试回复');
        const replyQuirkB = await dispatchImeKey(page, replySel, 'keydown', {
          key: 'Enter',
          keyCode: 13,
          isComposing: false,
          ctrlKey: true,
        });
        await page.waitForTimeout(100);
        if (replyQuirkB.defaultPrevented || replyPosts > 0) {
          findings.push(
            `[ReplyComposerSheet Quirk B - Safari/Sogou] Post-compositionend Ctrl+Enter (<15ms) triggered submit (defaultPrevented=${replyQuirkB.defaultPrevented}, replyPosts=${replyPosts})`,
          );
        }
        await page.unroute('**/api/threads/3001/reply');
        if (await replySheet.isVisible().catch(() => false)) {
          await replySheet.getByRole('button', { name: '关闭' }).click();
        }
      }

      expect(errors, `Uncaught pageerror(s): ${errors.join('\n')}`).toEqual([]);
      expect(
        findings,
        `Safari/Sogou post-composition Enter (Quirk B) NOT guarded:\n${findings.join('\n')}`,
      ).toEqual([]);
    } finally {
      await context.close();
    }
  });

  test('3. Accelerated 23-cycle soak: CDP listener, DOM node, scroll-lock & scroll-bleed leak gate', async ({
    browser,
  }) => {
    test.setTimeout(120_000);
    const { context, page, errors } = await createIsolatedContext(browser, server.url, {
      viewport: { width: 1440, height: 900 },
    });

    const cdp = await context.newCDPSession(page);
    await cdp.send('Performance.enable');
    await cdp.send('HeapProfiler.enable');

    const runCycle = async (includeProfileAndSettings: boolean) => {
      await navigateToPage(page, 'home');
      await openThreadViaHomeOrForum(page, FIXTURE_FORUM_NAME, FIXTURE_THREAD_TITLE);

      // Open and close FloorCommentsSheet if present
      const commentsBtn = page.locator(SELECTORS.activeMain).locator('[data-testid="post-open-comments"]').first();
      if (await commentsBtn.isVisible().catch(() => false)) {
        await commentsBtn.click();
        const sheet = page.getByTestId('floor-comments-sheet');
        await expect(sheet).toBeVisible();
        await sheet.getByRole('button', { name: '关闭' }).click();
        await expect(sheet).toBeHidden();
      }

      if (includeProfileAndSettings) {
        await openProfileBySearch(page);
        await closeProfile(page, 'button');
      }

      await openAssistant(page);
      await closeAssistant(page, 'button');

      if (includeProfileAndSettings) {
        await navigateToPage(page, 'settings');
      }

      await navigateToPage(page, 'home');
    };

    try {
      await waitForAppReady(page, '/');

      // Warm up 3 full cycles
      for (let i = 0; i < 3; i += 1) {
        await runCycle(true);
      }

      const baseline = await readCdpMetrics(cdp);

      // Run 20 measured full cycles
      for (let i = 0; i < 20; i += 1) {
        await runCycle(true);
      }

      const final = await readCdpMetrics(cdp);

      // Log exact telemetry so CI/caller can inspect raw numbers
      console.log(
        `[CDP SOAK] baseline={nodes:${baseline.nodes}, listeners:${baseline.jsEventListeners}} final={nodes:${final.nodes}, listeners:${final.jsEventListeners}} delta={nodes:${final.nodes - baseline.nodes}, listeners:${final.jsEventListeners - baseline.jsEventListeners}}`,
      );

      // Overflow scroll-lock check (note: app.css intentionally sets body { overflow: hidden } for the app-shell SPA;
      // detect leaked inline scroll locks and dangling open <dialog> elements instead)
      const overflowState = await page.evaluate(() => ({
        htmlInlineOverflow: document.documentElement.style.overflow,
        bodyInlineOverflow: document.body.style.overflow,
        openDialogs: document.querySelectorAll('dialog[open]').length,
      }));
      expect(overflowState.htmlInlineOverflow, 'html inline overflow must not be stuck hidden').not.toBe('hidden');
      expect(overflowState.bodyInlineOverflow, 'body inline overflow must not be stuck hidden').not.toBe('hidden');
      expect(overflowState.openDialogs, 'no <dialog open> modal may remain leaked after soak').toBe(0);

      // Scroll-bleed check inside FloorCommentsSheet over a scrolled ThreadView
      await openThreadViaHomeOrForum(page, FIXTURE_FORUM_NAME, FIXTURE_THREAD_TITLE);
      const threadScrollerHandle = await page.evaluate(() => {
        const main = document.querySelector('main:not(.hidden)');
        if (!main) return false;
        const scroller = (main.querySelector('.scroll-y') as HTMLElement | null) ?? (main as HTMLElement);
        // Ensure scroll range exists
        if (scroller.scrollHeight <= scroller.clientHeight + 250) {
          const spacer = document.createElement('div');
          spacer.dataset.chaosSpacer = '1';
          spacer.style.height = '1200px';
          scroller.appendChild(spacer);
        }
        scroller.scrollTop = 260;
        return scroller.scrollTop >= 200;
      });
      expect(threadScrollerHandle, 'ThreadView must be scrollable for scroll-bleed check').toBe(true);
      const commentsBtn = page.locator(SELECTORS.activeMain).locator('[data-testid="post-open-comments"]').first();
      let beforeScrollTop = 0;
      if (await commentsBtn.isVisible().catch(() => false)) {
        await commentsBtn.click();
        const sheet = page.getByTestId('floor-comments-sheet');
        await expect(sheet).toBeVisible();
        // Capture background scrollTop AFTER Playwright's click() auto-scrollIntoViewIfNeeded
        // opens the sheet, so we strictly measure scroll-bleed caused by wheeling inside the sheet.
        beforeScrollTop = await page.evaluate(() => {
          const main = document.querySelector('main:not(.hidden):not([aria-hidden="true"])')!;
          const scroller = (main.querySelector('.scroll-y') as HTMLElement | null) ?? (main as HTMLElement);
          return scroller.scrollTop;
        });
        await sheet.evaluate((el) => {
          const inner = el.querySelector('.overflow-y-auto') as HTMLElement | null;
          if (inner) {
            inner.scrollTop = inner.scrollHeight + 500;
            inner.dispatchEvent(new WheelEvent('wheel', { deltaY: 600, bubbles: true, cancelable: true }));
          }
        });
        const box = await sheet.boundingBox();
        if (box) {
          await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
          await page.mouse.wheel(0, 800);
          await page.mouse.wheel(0, 800);
        }
        await page.waitForTimeout(80);
        await sheet.getByRole('button', { name: '关闭' }).click();
        await expect(sheet).toBeHidden();
      } else {
        await openProfileBySearch(page);
        beforeScrollTop = await page.evaluate(() => {
          const main = document.querySelector('main:not(.hidden):not([aria-hidden="true"])')!;
          const scroller = (main.querySelector('.scroll-y') as HTMLElement | null) ?? (main as HTMLElement);
          return scroller.scrollTop;
        });
        const drawer = page.locator(SELECTORS.profileDrawer);
        const box = await drawer.boundingBox();
        if (box) {
          await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
          await page.mouse.wheel(0, 800);
          await page.mouse.wheel(0, 800);
        }
        await closeProfile(page, 'button');
      }

      const afterScrollTop = await page.evaluate(() => {
        const main = document.querySelector('main:not(.hidden)')!;
        const scroller = (main.querySelector('.scroll-y') as HTMLElement | null) ?? (main as HTMLElement);
        main.querySelector('[data-chaos-spacer="1"]')?.remove();
        return scroller.scrollTop;
      });
      expect(
        Math.abs(afterScrollTop - beforeScrollTop),
        `Background thread scroll jumped from ${beforeScrollTop} to ${afterScrollTop}`,
      ).toBeLessThanOrEqual(4);

      expect(errors, `Uncaught pageerror(s): ${errors.join('\n')}`).toEqual([]);

      // Strict CDP leak bounds
      expect(
        final.jsEventListeners,
        `JSEventListeners leaked: baseline=${baseline.jsEventListeners}, final=${final.jsEventListeners} (+${final.jsEventListeners - baseline.jsEventListeners})`,
      ).toBeLessThanOrEqual(baseline.jsEventListeners + 150);
      expect(
        final.jsEventListeners,
        `JSEventListeners doubled: baseline=${baseline.jsEventListeners}, final=${final.jsEventListeners}`,
      ).toBeLessThanOrEqual(Math.max(100, baseline.jsEventListeners * 2));
      expect(
        final.nodes,
        `DOM Nodes pileup: baseline=${baseline.nodes}, final=${final.nodes} (+${final.nodes - baseline.nodes})`,
      ).toBeLessThanOrEqual(baseline.nodes + 1200);
    } finally {
      await cdp.detach().catch(() => {});
      await context.close();
    }
  });

  test('4. Adversarial real-Tieba dirty data & protocol-drift resilience (360x640)', async ({ browser }) => {
    test.setTimeout(35_000);
    const { context, page, errors } = await createIsolatedContext(browser, server.url, {
      viewport: { width: 360, height: 640 },
      isMobile: true,
      hasTouch: true,
    });

    const zalgo = '异常标题' + '\u0300\u0301\u0302\u0303\u0304\u0305\u0306\u0307\u0308\u0309'.repeat(4);
    const bidi = '\u202Eabc_rtl_override\u202C';
    const longUnbroken = `https://example.invalid/${'A'.repeat(250)}`;
    const xssImg = '<img src=x onerror="window.__tpXss=1">';
    const xssScript = '<script>window.__tpXss=2</script>';
    const brokenImgUrl = 'http://127.0.0.1:9/chaos-broken-image.png';

    const dirtyTitle = `${zalgo} ${bidi} ${xssImg} ${xssScript}`;
    const dirtyContent = [
      zalgo,
      bidi,
      longUnbroken,
      xssImg,
      xssScript,
      '末尾正常中文校验词',
    ].join('\n');

    const floors: Array<Record<string, unknown>> = [];
    for (let floor = 1; floor <= 200; floor += 1) {
      if (floor === 1) {
        floors.push(
          makePost(1, {
            content: dirtyContent,
            images: [{ thumb_url: brokenImgUrl, origin_url: brokenImgUrl, width: 800, height: 600 }],
          }),
        );
      } else if (floor === 2) {
        // Protocol-drift probe: author is null & optional fields missing/null
        floors.push({
          pid: 880002,
          tid: 3001,
          fid: 1001,
          floor: 2,
          author: null,
          content: `协议漂移空作者楼层 ${bidi} ${xssImg}`,
          images: [{ thumb_url: brokenImgUrl, origin_url: brokenImgUrl, width: null, height: null }],
          videos: [],
          create_time: null,
          agree_num: 0,
          sub_comment_num: 0,
          comments: [],
          is_thread_author: false,
          badges: [],
          display_mode: 'normal',
        });
      } else if (floor === 3) {
        floors.push(
          makePost(3, {
            author: makeAuthor({ nick_name: '', user_name: '', ip_location: '', avatar_url: brokenImgUrl }),
            content: `${longUnbroken} ${zalgo}`,
            badges: [],
          }),
        );
      } else {
        floors.push(makePost(floor, { content: `压测楼层 #${floor} ${floor % 25 === 0 ? longUnbroken : ''}` }));
      }
    }

    try {
      await page.route('**/api/forums/1001/threads*', async (route: Route) => {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: envelope({
            items: [
              makeThreadSummary({
                tid: 3001,
                fid: 1001,
                fname: '城市漫游',
                title: dirtyTitle,
                snippet: dirtyContent,
                reply_num: 199,
                images: [{ thumb_url: brokenImgUrl, origin_url: brokenImgUrl, width: 400, height: 300 }],
              }),
            ],
            has_more: false,
            next_page: 2,
          }),
        });
      });

      await page.route('**/api/threads/3001?*', async (route: Route) => {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: envelope({
            thread: makeThreadSummary({
              tid: 3001,
              fid: 1001,
              fname: '城市漫游',
              title: dirtyTitle,
              snippet: dirtyContent,
              reply_num: 199,
              images: [{ thumb_url: brokenImgUrl, origin_url: brokenImgUrl, width: 400, height: 300 }],
            }),
            posts: floors,
            video: null,
            page: 1,
            total_pages: 1,
            has_more: false,
          }),
        });
      });

      await waitForAppReady(page, '/');

      // Enter dirty forum first
      await page.locator(SELECTORS.mobileBottomNav).getByTestId('nav-item-forums').click();
      await page.locator(ACTIVE_MAIN).getByRole('button', { name: /城市漫游/ }).first().click();
      const forumMain = page.locator('main[aria-label="城市漫游吧"]');
      await expect(forumMain.locator('article').first()).toBeVisible();

      // Check zero XSS & zero horizontal overflow on ForumView at 360x640
      const forumAudit = await page.evaluate(() => ({
        xss: (window as unknown as { __tpXss?: unknown }).__tpXss,
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
      }));
      expect(forumAudit.xss, 'ForumView executed injected XSS payload').toBeUndefined();
      expect(forumAudit.scrollWidth, 'ForumView horizontal blowout at 360x640').toBeLessThanOrEqual(361);

      // Open dirty 200-floor thread
      await forumMain.locator('article h3 [role="button"]').first().click();
      const threadMain = page.locator(ACTIVE_MAIN).first();
      await expect(threadMain.locator('h1').first()).toBeVisible();
      // Give broken images & Svelte mount time to settle
      await page.waitForTimeout(300);

      const threadAudit = await page.evaluate(() => ({
        xss: (window as unknown as { __tpXss?: unknown }).__tpXss,
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
        floorCount: document.querySelectorAll('main:not(.hidden):not([aria-hidden="true"]) article[data-pid]').length,
        hasThreadTitleTestId: Boolean(
          document.querySelector('main:not(.hidden):not([aria-hidden="true"]) [data-testid="thread-title"]'),
        ),
      }));
      console.log(`[DIRTY DATA] forum=${JSON.stringify(forumAudit)} thread=${JSON.stringify(threadAudit)} pageerrors=${errors.length}`);

      expect(threadAudit.xss, 'ThreadView executed injected XSS payload').toBeUndefined();
      expect(threadAudit.scrollWidth, `ThreadView horizontal blowout at 360x640: scrollWidth=${threadAudit.scrollWidth}`).toBeLessThanOrEqual(361);
      expect(errors, `Uncaught pageerror(s) on dirty payload / author:null:\n${errors.join('\n')}`).toEqual([]);
      expect(threadAudit.hasThreadTitleTestId, 'ThreadView should render [data-testid="thread-title"]').toBe(true);
      expect(threadAudit.floorCount, 'Expected rendered floors in dirty 200-floor thread').toBeGreaterThanOrEqual(20);
    } finally {
      await context.close();
    }
  });

  test('5. Mobile interruptions: visibilitychange, offline/online, 503->200 retry & deep-link event', async ({
    browser,
  }) => {
    test.setTimeout(35_000);
    const { context, page, errors } = await createIsolatedContext(browser, server.url, {
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
    });

    try {
      await waitForAppReady(page, '/');

      // 1. visibilitychange hidden -> visible
      await page.evaluate(() => {
        const desc = Object.getOwnPropertyDescriptor(Document.prototype, 'visibilityState');
        Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' });
        document.dispatchEvent(new Event('visibilitychange'));
        Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'visible' });
        document.dispatchEvent(new Event('visibilitychange'));
        if (desc) Object.defineProperty(document, 'visibilityState', desc);
        else delete (document as unknown as Record<string, unknown>).visibilityState;
      });

      // 2. offline -> online transition
      await context.setOffline(true);
      await page.evaluate(() => window.dispatchEvent(new Event('offline')));
      await page.waitForTimeout(80);
      await context.setOffline(false);
      await page.evaluate(() => window.dispatchEvent(new Event('online')));
      await page.waitForTimeout(120);

      // 3. Transient HTTP 503 on forum feed -> retry -> HTTP 200 recovery
      let attempt = 0;
      await page.route('**/api/forums/1002/threads*', async (route: Route) => {
        attempt += 1;
        if (attempt === 1) {
          await route.fulfill({
            status: 503,
            contentType: 'application/json',
            body: JSON.stringify({ ok: false, error: '服务繁忙，请稍后重试', code: 'service_unavailable' }),
          });
          return;
        }
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: envelope({
            items: [
              makeThreadSummary({
                tid: 9301,
                fid: 1002,
                fname: '胶片日记',
                title: 'RECOVERED_AFTER_503_MARKER',
              }),
            ],
            has_more: false,
            next_page: 2,
          }),
        });
      });

      await page.locator(SELECTORS.mobileBottomNav).getByTestId('nav-item-forums').click();
      await page.locator(ACTIVE_MAIN).getByRole('button', { name: /胶片日记/ }).first().click();

      const forumMain = page.locator('main[aria-label="胶片日记吧"]');
      const recovered = forumMain.getByText('RECOVERED_AFTER_503_MARKER');
      const errorText = forumMain.getByText(/服务繁忙|稍后重试/).first();
      await expect(recovered.or(errorText)).toBeVisible();
      if (!(await recovered.isVisible().catch(() => false))) {
        const retryBtn = forumMain.getByRole('button', { name: /重试/ }).first();
        await expect(retryBtn).toBeVisible();
        await retryBtn.click();
        await expect(recovered).toBeVisible();
      }
      expect(attempt, '503 recovery must issue a second fetch (auto-retry or manual retry)').toBeGreaterThanOrEqual(2);
      await page.unroute('**/api/forums/1002/threads*');

      // 4. tiebaprime:deep-link custom event routing
      await page.evaluate(() => {
        window.dispatchEvent(
          new CustomEvent('tiebaprime:deep-link', {
            detail: { deepLink: 'tiebaprime://open?kind=thread&tid=3001&fid=1001' },
          }),
        );
      });
      await expect(page.locator(ACTIVE_MAIN).getByTestId('thread-title')).toContainText(FIXTURE_THREAD_TITLE);

      // 5. Malformed deep-link event must not throw
      await page.evaluate(() => {
        window.dispatchEvent(new CustomEvent('tiebaprime:deep-link', { detail: { deepLink: 'not a valid ::: url' } }));
        window.dispatchEvent(new CustomEvent('tiebaprime:deep-link', { detail: {} }));
      });
      await page.waitForTimeout(80);

      expect(errors, `Uncaught pageerror(s) during mobile interruptions:\n${errors.join('\n')}`).toEqual([]);
    } finally {
      await context.close();
    }
  });
});
