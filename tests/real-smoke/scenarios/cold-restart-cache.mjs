/**
 * Scenario 2: `cold_restart_0ms_cache`
 *
 * Warms real data across Home (推荐 + 热点) -> 进吧 -> 消息 (sub-tabs incl. 私信)
 * -> 收藏 -> 浏览历史, asserts SWR keys exist in `localStorage`, then performs a
 * TRUE kill-and-reopen cold restart (closing the Playwright `page` while keeping
 * `BrowserContext` so `localStorage` survives, and opening a brand-new `page`).
 *
 * Uses a fast MutationObserver spy before switching tabs to assert:
 *   1. Cached items appear within `< 250ms` of entering each view;
 *   2. ZERO skeleton flash on views that had cached items before the restart.
 */

import {
  SKELETON_SELECTORS,
  attachPageGuardAndListeners,
  politeWait,
} from './helpers.mjs';

const SWR_PREFIX = 'tieba_prime_swr_v2:';
const SWR_LAST_SCOPE_KEY = 'tieba_prime_swr_last_scope';
const CACHE_RENDER_BUDGET_MS = 250;

async function countVisibleItems(page, viewId) {
  return page.evaluate((vid) => {
    const main = document.querySelector('main:not([aria-hidden="true"])');
    if (!main) return 0;
    const isVis = (el) => {
      if (!(el instanceof HTMLElement)) return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    };
    if (vid === 'hot') {
      return [...main.querySelectorAll('[data-testid="hot-topic-item"]')].filter(isVis).length;
    }
    if (vid === 'forums') {
      return [...main.querySelectorAll('[data-testid="home-forums-grid"] button')].filter(isVis).length;
    }
    if (vid === 'messages') {
      const pm = [...main.querySelectorAll('[data-testid="pm-contact-item"]')].filter(isVis).length;
      const rows = [...main.querySelectorAll('article, li, button.w-full')].filter((el) => {
        if (!isVis(el)) return false;
        const txt = (el.textContent || '').trim();
        return txt.length > 4 && !/^(暂无|没有更多|加载中)/.test(txt);
      }).length;
      return Math.max(pm, rows);
    }
    // bookmarks / history
    const items = [...main.querySelectorAll('article, a, li, button')].filter((el) => {
      if (!isVis(el)) return false;
      if (el.closest('header, nav, [role="tablist"]')) return false;
      const cls = String(el.className || '');
      if (el.tagName === 'BUTTON' && cls.includes('btn')) return false;
      const txt = (el.textContent || '').trim();
      if (txt.length < 4) return false;
      if (/^(暂无|清空搜索|去登录|重试)/.test(txt)) return false;
      return el.getBoundingClientRect().height >= 36;
    });
    return items.length;
  }, viewId);
}

async function openMineSubpage(page, testid, { tapRootTab, activeMain, tracker }) {
  await tapRootTab(page, 'mine');
  await politeWait(page, 260, 360);
  const btn = activeMain(page).locator(`[data-testid="${testid}"]`).first();
  if (!(await btn.isVisible().catch(() => false))) return false;
  await btn.tap().catch(() => btn.click());
  tracker.markControl(`mine:${testid}`);
  return true;
}

export async function runColdRestartCache({
  browserContext,
  page: initialPage,
  appOrigin,
  apiBase,
  tracker,
  tapRootTab,
  activeMain,
  dismissDialogs,
  blockedRequests,
  consoleErrors,
  pageErrors,
  apiErrors,
  setViewport,
}) {
  const scenario = 'cold_restart_0ms_cache';
  let page = initialPage;

  // Phase 1: Warm real views
  await dismissDialogs(page);
  await setViewport(page, 360, 800);

  const warmedCounts = {};

  // Home Recommend
  await tapRootTab(page, 'home');
  tracker.markView('HomeView');
  const recTab = page.locator('[data-testid="home-tab-recommend"]').first();
  if (await recTab.isVisible().catch(() => false)) {
    await recTab.tap().catch(() => recTab.click());
    tracker.markControl('home:home-tab-recommend');
  }
  await politeWait(page, 900, 1300);
  warmedCounts.recommend = await activeMain(page).locator('[data-testid="feed-card"], article').count();

  // Home Hot
  const hotTab = page.locator('[data-testid="home-tab-hot"]').first();
  if (await hotTab.isVisible().catch(() => false)) {
    await hotTab.tap().catch(() => hotTab.click());
    tracker.markControl('home:home-tab-hot');
    await politeWait(page, 900, 1300);
  }
  warmedCounts.hot = await countVisibleItems(page, 'hot');

  // Forums hub
  await tapRootTab(page, 'forums');
  tracker.markView('ForumsHubView');
  await politeWait(page, 900, 1300);
  warmedCounts.forums = await countVisibleItems(page, 'forums');

  // Messages + sub-tabs incl. private messages
  await tapRootTab(page, 'messages');
  tracker.markView('MessagesView');
  await politeWait(page, 900, 1200);
  let msgWarmMax = await countVisibleItems(page, 'messages');
  const msgCats = await page.locator('[data-testid^="msg-cat-"]').all();
  for (const cat of msgCats.slice(0, 6)) {
    if (await cat.isVisible().catch(() => false)) {
      const testid = await cat.getAttribute('data-testid').catch(() => null);
      await cat.tap().catch(() => cat.click());
      if (testid) tracker.markControl(`messages:${testid}`);
      await politeWait(page, 400, 600);
      const c = await countVisibleItems(page, 'messages');
      if (c > msgWarmMax) msgWarmMax = c;
      // Mobile messages may enter detail pane; go back to sidebar list
      const backBtn = page.locator('[data-testid="mobile-back-btn"], button[aria-label="返回"]').first();
      if (await backBtn.isVisible().catch(() => false)) {
        await backBtn.tap().catch(() => backBtn.click());
        await politeWait(page, 260, 360);
      }
    }
  }
  warmedCounts.messages = msgWarmMax;

  // Bookmarks
  tracker.markView('BookmarksView');
  if (await openMineSubpage(page, 'mine-open-bookmarks', { tapRootTab, activeMain, tracker })) {
    await politeWait(page, 900, 1300);
    warmedCounts.bookmarks = await countVisibleItems(page, 'bookmarks');
  } else {
    warmedCounts.bookmarks = 0;
  }

  // History
  tracker.markView('HistoryView');
  if (await openMineSubpage(page, 'mine-open-history', { tapRootTab, activeMain, tracker })) {
    await politeWait(page, 900, 1300);
    warmedCounts.history = await countVisibleItems(page, 'history');
  } else {
    warmedCounts.history = 0;
  }

  // Allow debounced SWR localStorage persist to flush
  await page.waitForTimeout(700);

  const swrStorage = await page.evaluate(
    ({ prefix, lastScopeKey }) => {
      const keys = [];
      let totalBytes = 0;
      for (let i = 0; i < localStorage.length; i += 1) {
        const k = localStorage.key(i);
        if (k && (k.startsWith(prefix) || k === lastScopeKey)) {
          const val = localStorage.getItem(k) || '';
          keys.push({ key: k, bytes: val.length });
          totalBytes += val.length;
        }
      }
      return { keys, totalBytes, lastScope: localStorage.getItem(lastScopeKey) };
    },
    { prefix: SWR_PREFIX, lastScopeKey: SWR_LAST_SCOPE_KEY },
  );

  tracker.setScenarioMeta(scenario, { warmedCounts, swrStorage });
  tracker.recordAssertion({
    scenario,
    id: 'swr_localstorage_persisted',
    status: swrStorage.keys.length > 0 && swrStorage.totalBytes > 0 ? 'PASS' : 'FAIL',
    source: 'real',
    view: 'HomeView',
    detail: `keys=${swrStorage.keys.length}, bytes=${swrStorage.totalBytes}, lastScope=${swrStorage.lastScope ?? 'none'}, warmed=${JSON.stringify(warmedCounts)}`,
    metrics: { warmedCounts, swrKeyCount: swrStorage.keys.length, swrBytes: swrStorage.totalBytes },
  });

  // Phase 2: TRUE kill-and-reopen cold restart (close page, keep BrowserContext)
  await page.close();
  page = await browserContext.newPage();
  page.setDefaultTimeout(9000);

  await attachPageGuardAndListeners(page, {
    apiBase,
    blockedRequests,
    consoleErrors,
    pageErrors,
    apiErrors,
    tracker,
  });

  await page.goto(`${appOrigin}/`, { waitUntil: 'domcontentloaded' });
  await page.waitForTimeout(600);
  const agreeBtn = page.locator('button:has-text("已知悉并同意继续")').first();
  if (await agreeBtn.isVisible().catch(() => false)) {
    await agreeBtn.tap().catch(() => agreeBtn.click());
    await page.waitForTimeout(400);
  }
  await page.waitForSelector('main:not([aria-hidden="true"])', { timeout: 10000 }).catch(() => {});

  // Install fast MutationObserver / skeleton spy before switching tabs
  await page.evaluate((selectors) => {
    window.__tpSkeletonSpy = {
      activeView: null,
      startedAt: 0,
      firstItemAt: null,
      skeletonHits: [],
      observer: null,
      start(viewId) {
        this.stop();
        this.activeView = viewId;
        this.startedAt = performance.now();
        this.firstItemAt = null;
        this.skeletonHits = [];
        const selectorStr = selectors.join(', ');
        const scan = () => {
          const main = document.querySelector('main:not([aria-hidden="true"])');
          if (!main) return;
          const now = performance.now();
          const els = main.querySelectorAll(selectorStr);
          for (const el of els) {
            if (!(el instanceof HTMLElement)) continue;
            const r = el.getBoundingClientRect();
            if (r.width === 0 || r.height === 0) continue;
            const sig = el.getAttribute('data-testid') || el.className?.toString().slice(0, 60) || el.tagName;
            this.skeletonHits.push({ ms: Math.round(now - this.startedAt), sig });
            if (this.skeletonHits.length >= 20) break;
          }
          if (this.firstItemAt === null) {
            let count = 0;
            if (this.activeView === 'hot') {
              count = main.querySelectorAll('[data-testid="hot-topic-item"]').length;
            } else if (this.activeView === 'forums') {
              count = main.querySelectorAll('[data-testid="home-forums-grid"] button').length;
            } else if (this.activeView === 'messages') {
              count =
                main.querySelectorAll('[data-testid="pm-contact-item"]').length +
                main.querySelectorAll('[data-testid^="msg-cat-"]').length;
            } else {
              count = [...main.querySelectorAll('article, a, li, button')].filter((el) => {
                if (el.closest('header, nav, [role="tablist"]')) return false;
                const txt = (el.textContent || '').trim();
                if (txt.length < 4 || /^(暂无|清空搜索|去登录|重试)/.test(txt)) return false;
                const r = el.getBoundingClientRect();
                return r.width > 0 && r.height >= 36;
              }).length;
            }
            if (count > 0) this.firstItemAt = Math.round(now - this.startedAt);
          }
        };
        this.observer = new MutationObserver(() => scan());
        this.observer.observe(document.body, { childList: true, subtree: true, attributes: true });
        requestAnimationFrame(() => scan());
      },
      stop() {
        if (this.observer) {
          this.observer.disconnect();
          this.observer = null;
        }
        return {
          view: this.activeView,
          firstItemMs: this.firstItemAt,
          skeletonHits: this.skeletonHits,
        };
      },
    };
  }, SKELETON_SELECTORS);

  const checkColdView = async (viewId, label, enterFn, warmedCount) => {
    if (!warmedCount || warmedCount <= 0) {
      tracker.recordAssertion({
        scenario,
        id: `cold_${viewId}`,
        status: 'SKIP',
        source: 'real',
        view: label,
        detail: `No cached items observed before restart (warmed=${warmedCount})`,
      });
      return;
    }

    await page.evaluate((vid) => window.__tpSkeletonSpy?.start(vid), viewId);
    await enterFn();
    await page.waitForTimeout(320);
    const spy = await page.evaluate(() => window.__tpSkeletonSpy?.stop() ?? null);
    const skeletonCount = spy?.skeletonHits?.length ?? 0;
    const firstItemMs = spy?.firstItemMs ?? null;
    tracker.addSkeletonFlashes(skeletonCount);

    const reasons = [];
    if (firstItemMs === null) {
      reasons.push(`no items rendered within 320ms (warmed=${warmedCount})`);
    } else if (firstItemMs > CACHE_RENDER_BUDGET_MS) {
      reasons.push(`firstItemMs=${firstItemMs}ms > ${CACHE_RENDER_BUDGET_MS}ms budget`);
    }
    if (skeletonCount > 0) {
      reasons.push(`SKELETON_FLASH(${skeletonCount}: ${spy.skeletonHits[0]?.sig || 'unknown'})`);
    }

    tracker.recordAssertion({
      scenario,
      id: `cold_${viewId}`,
      status: reasons.length > 0 ? 'FAIL' : 'PASS',
      source: 'real',
      view: label,
      detail:
        reasons.length > 0
          ? reasons.join('; ')
          : `firstItemMs=${firstItemMs}ms (<${CACHE_RENDER_BUDGET_MS}ms), skeletonFlashes=0 (warmed=${warmedCount})`,
      metrics: { firstItemMs, skeletonCount, warmedCount },
    });
  };

  // Check in exact order requested: 消息, 热点, 收藏, 浏览历史, 进吧
  await checkColdView(
    'messages',
    'MessagesView',
    async () => {
      const btn = page.locator('[data-testid="nav-item-messages"]').first();
      await btn.tap().catch(() => btn.click());
    },
    warmedCounts.messages,
  );

  await checkColdView(
    'hot',
    'HomeView',
    async () => {
      const homeBtn = page.locator('[data-testid="nav-item-home"]').first();
      await homeBtn.tap().catch(() => homeBtn.click());
      const hot = page.locator('[data-testid="home-tab-hot"]').first();
      await hot.waitFor({ state: 'visible', timeout: 3000 }).catch(() => {});
      await hot.tap().catch(() => hot.click());
    },
    warmedCounts.hot,
  );

  await checkColdView(
    'bookmarks',
    'BookmarksView',
    async () => {
      const mineBtn = page.locator('[data-testid="nav-item-mine"]').first();
      await mineBtn.tap().catch(() => mineBtn.click());
      const bmBtn = page.locator('[data-testid="mine-open-bookmarks"]').first();
      await bmBtn.waitFor({ state: 'visible', timeout: 3000 }).catch(() => {});
      await bmBtn.tap().catch(() => bmBtn.click());
    },
    warmedCounts.bookmarks,
  );

  await checkColdView(
    'history',
    'HistoryView',
    async () => {
      const mineBtn = page.locator('[data-testid="nav-item-mine"]').first();
      await mineBtn.tap().catch(() => mineBtn.click());
      const histBtn = page.locator('[data-testid="mine-open-history"]').first();
      await histBtn.waitFor({ state: 'visible', timeout: 3000 }).catch(() => {});
      await histBtn.tap().catch(() => histBtn.click());
    },
    warmedCounts.history,
  );

  await checkColdView(
    'forums',
    'ForumsHubView',
    async () => {
      const fBtn = page.locator('[data-testid="nav-item-forums"]').first();
      await fBtn.tap().catch(() => fBtn.click());
    },
    warmedCounts.forums,
  );

  // Check cold restart page reloaded cleanly
  tracker.recordAssertion({
    scenario,
    id: 'cold_restart_page_alive',
    status: 'PASS',
    source: 'real',
    view: 'ForumsHubView',
    detail: 'Closed original page and reopened fresh page on same BrowserContext successfully',
  });

  return { page };
}
