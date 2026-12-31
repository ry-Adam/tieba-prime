/**
 * Scenario 5: `sign_bar_and_dossier`
 *
 * A. Completed Sign-Bar One-Time Suppression (`ForumsHubContent` + `tp.signDoneSeen.<accountKey>`):
 *    - Strictly read-only: NEVER triggers a real sign write!
 *    - If live account is unfinished (`signed < total`): asserts real unfinished bar renders,
 *      then runs an explicit `source: "synthetic_probe"` read-only route-intercept check on
 *      `/api/sign/status` & `/api/sign/forums` (restoring storage/routes afterward) to prove
 *      the completed banner shows once, writes `tp.signDoneSeen.<accountKey>`, hides on
 *      tab leave+revisit, and auto-hides within `<= 10_000ms`.
 *    - If live account already finished (`signed === total`): asserts the real path directly.
 *
 * B. Read-Only User Dossier Check:
 *    - Opens a real author profile drawer (`ProfileDrawer`) read-only and asserts 0 HTTP 5xx,
 *      zero horizontal overflow, and graceful rendering of hidden-history / degraded notices.
 */

import {
  apiRequestJson,
  politeWait,
} from './helpers.mjs';

const SIGN_DONE_STORAGE_PREFIX = 'tp.signDoneSeen.';
const MAX_HIDE_TIMEOUT_MS = 10_000;

export async function runSignBarAndDossier({
  page,
  apiBase,
  localToken,
  tracker,
  tapRootTab,
  activeMain,
  dismissDialogs,
  closeDrawer,
}) {
  const scenario = 'sign_bar_and_dossier';
  tracker.markView('ForumsHubView');
  tracker.markView('ProfileDrawer');
  await dismissDialogs(page);
  await closeDrawer(page);

  // ------------------------------------------------------------------
  // A. Sign-Bar One-Time Suppression (STRICTLY READ-ONLY)
  // ------------------------------------------------------------------
  const signStatusRes = await apiRequestJson(apiBase, localToken, '/api/sign/status');
  const signForumsRes = await apiRequestJson(apiBase, localToken, '/api/sign/forums');
  const statuses = Array.isArray(signStatusRes.json?.data) ? signStatusRes.json.data : [];
  const primaryStatus = statuses[0] || null;
  const totalForums = Number(primaryStatus?.total_forums ?? signForumsRes.json?.data?.forums?.length ?? 0);
  const signedCount =
    Number(primaryStatus?.signed_count ?? 0) + Number(primaryStatus?.already_signed_count ?? 0);
  const failedCount = Number(primaryStatus?.failed_count ?? 0);
  const liveAllDone = totalForums > 0 && failedCount === 0 && signedCount >= totalForums;

  tracker.setScenarioMeta(scenario, { totalForums, signedCount, failedCount, liveAllDone });

  await tapRootTab(page, 'forums');
  await politeWait(page, 600, 900);

  const progressTextLoc = activeMain(page).locator('[data-testid="home-sign-progress-text"]').first();
  const barVisibleLive = await progressTextLoc.isVisible().catch(() => false);
  const barTextLive = barVisibleLive ? (await progressTextLoc.textContent().catch(() => ''))?.trim() : '';

  if (liveAllDone) {
    // Live account already finished today -> verify real suppression path
    const keysBefore = await page.evaluate(
      (prefix) =>
        Object.keys(localStorage)
          .filter((k) => k.startsWith(prefix))
          .map((k) => ({ key: k, val: localStorage.getItem(k) })),
      SIGN_DONE_STORAGE_PREFIX,
    );
    await tapRootTab(page, 'home');
    await politeWait(page, 300, 400);
    await tapRootTab(page, 'forums');
    await politeWait(page, 400, 600);
    const barTextRevisit = (await progressTextLoc.isVisible().catch(() => false))
      ? (await progressTextLoc.textContent().catch(() => ''))?.trim()
      : '';
    const stillShowingDone = barTextRevisit.includes('今日已全部签到');
    tracker.recordAssertion({
      scenario,
      id: 'sign_done_suppression_real',
      status: !stillShowingDone ? 'PASS' : 'FAIL',
      source: 'real',
      view: 'ForumsHubView',
      controls: ['forums:home-sign-progress-text'],
      detail: `liveAllDone=true (${signedCount}/${totalForums}), keys=${keysBefore.length}, revisitText="${barTextRevisit || '(hidden)'}"`,
    });
  } else {
    // Live account unfinished -> verify sign UI matches ForumsHubContent rules:
    //   - signed === 0 && failed === 0: progress bar stays hidden, 一键签到 pill button is shown
    //   - signed > 0 || failed > 0: progress bar (home-sign-progress-text) is visible
    const signBtnLoc = activeMain(page).locator('[data-testid="home-sign-btn"]').first();
    const signBtnVisible = await signBtnLoc.isVisible().catch(() => false);
    const signBtnText = signBtnVisible ? (await signBtnLoc.textContent().catch(() => ''))?.trim().replace(/\s+/g, ' ') : '';
    const expectProgressBar = signedCount > 0 || failedCount > 0;
    const okLive =
      totalForums === 0
        ? true
        : expectProgressBar
          ? barVisibleLive
          : signBtnVisible && !barVisibleLive;
    tracker.recordAssertion({
      scenario,
      id: 'sign_bar_unfinished_visible',
      status: totalForums === 0 ? 'SKIP' : okLive ? 'PASS' : 'FAIL',
      source: 'real',
      view: 'ForumsHubView',
      controls: expectProgressBar ? ['forums:home-sign-progress-text'] : ['forums:home-sign-btn'],
      detail:
        totalForums === 0
          ? 'No forums in sign snapshot for this account'
          : expectProgressBar
            ? barVisibleLive
              ? `In-progress bar visible: "${barTextLive}" (${signedCount}/${totalForums}, failed=${failedCount})`
              : `Expected progress bar for ${signedCount}/${totalForums} (failed=${failedCount}), but not visible`
            : okLive
              ? `Idle 0/${totalForums}: 一键签到 pill visible ("${signBtnText}") and 0% progress bar cleanly hidden`
              : `Idle 0/${totalForums}: signBtnVisible=${signBtnVisible} ("${signBtnText}"), progressBarVisible=${barVisibleLive} ("${barTextLive}")`,
    });

    // Run isolated read-only synthetic_probe route-intercept check for completed banner suppression
    const backupKeys = await page.evaluate((prefix) => {
      const out = {};
      for (let i = 0; i < localStorage.length; i += 1) {
        const k = localStorage.key(i);
        if (k && k.startsWith(prefix)) out[k] = localStorage.getItem(k);
      }
      return out;
    }, SIGN_DONE_STORAGE_PREFIX);

    const statusPattern = `${apiBase}/api/sign/status*`;
    const forumsPattern = `${apiBase}/api/sign/forums*`;
    const synthTotal = Math.max(2, totalForums || 2);
    const synthAccId = primaryStatus?.account_id || 'synthetic-probe-acc';
    const synthForums = (signForumsRes.json?.data?.forums?.slice(0, synthTotal) || [
      {
        fid: 101,
        fname: '测试吧A',
        avatar: '',
        user_level: 5,
        user_exp: 100,
        need_exp: 200,
        cont_sign_num: 1,
        user_level_name: 'Lv5',
        is_sign_in: true,
      },
      {
        fid: 102,
        fname: '测试吧B',
        avatar: '',
        user_level: 4,
        user_exp: 80,
        need_exp: 160,
        cont_sign_num: 1,
        user_level_name: 'Lv4',
        is_sign_in: true,
      },
    ]).map((f) => ({ ...f, is_sign_in: true }));

    const sHandler = (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: [
            {
              account_id: synthAccId,
              account_label: primaryStatus?.account_label || 'probe',
              nick_name: primaryStatus?.nick_name || 'probe',
              sign_date_cst: primaryStatus?.sign_date_cst || new Date().toISOString().slice(0, 10),
              total_forums: synthForums.length,
              signed_count: synthForums.length,
              already_signed_count: 0,
              failed_count: 0,
              pending_count: 0,
              stopped_reason: null,
              config: primaryStatus?.config || { enabled: false },
            },
          ],
        }),
      });
    const fHandler = (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            can_use: true,
            msign_step_num: 0,
            svip_is_sign: false,
            today_exp: 0,
            forums: synthForums,
          },
        }),
      });

    try {
      // Clear any previous signDoneSeen keys temporarily for the isolated probe
      await page.evaluate((prefix) => {
        for (const k of Object.keys(localStorage)) {
          if (k.startsWith(prefix)) localStorage.removeItem(k);
        }
      }, SIGN_DONE_STORAGE_PREFIX);

      await page.route(statusPattern, sHandler);
      await page.route(forumsPattern, fHandler);

      // Fresh reload so ForumsHubContent initializes from synthetic all-signed response
      await page.reload({ waitUntil: 'domcontentloaded' });
      await politeWait(page, 600, 900);
      await tapRootTab(page, 'forums');
      await politeWait(page, 350, 500);

      const shownOnce = await progressTextLoc.isVisible().catch(() => false);
      const shownText = shownOnce ? (await progressTextLoc.textContent().catch(() => ''))?.trim() : '';

      // Leave tab and revisit -> dispose/leave must mark seen & hide banner
      await tapRootTab(page, 'home');
      await politeWait(page, 280, 380);

      const writtenKeys = await page.evaluate(
        (prefix) => Object.keys(localStorage).filter((k) => k.startsWith(prefix)),
        SIGN_DONE_STORAGE_PREFIX,
      );

      await tapRootTab(page, 'forums');
      await politeWait(page, 400, 600);
      const textAfterRevisit = (await progressTextLoc.isVisible().catch(() => false))
        ? (await progressTextLoc.textContent().catch(() => ''))?.trim()
        : '';
      const hiddenOnRevisit = !textAfterRevisit.includes('今日已全部签到');

      // Also verify auto-hide timeout <= 10_000ms on a fresh un-seen state
      await page.evaluate((prefix) => {
        for (const k of Object.keys(localStorage)) {
          if (k.startsWith(prefix)) localStorage.removeItem(k);
        }
      }, SIGN_DONE_STORAGE_PREFIX);
      await page.reload({ waitUntil: 'domcontentloaded' });
      await politeWait(page, 500, 700);
      await tapRootTab(page, 'forums');
      const startMs = Date.now();
      let autoHidMs = null;
      while (Date.now() - startMs <= MAX_HIDE_TIMEOUT_MS + 1000) {
        const txt = (await progressTextLoc.isVisible().catch(() => false))
          ? (await progressTextLoc.textContent().catch(() => ''))?.trim()
          : '';
        if (!txt.includes('今日已全部签到')) {
          autoHidMs = Date.now() - startMs;
          break;
        }
        await page.waitForTimeout(400);
      }

      const errs = [];
      if (!shownOnce || !shownText.includes('今日已全部签到')) {
        errs.push(`completed banner did not show once (text="${shownText}")`);
      }
      if (writtenKeys.length === 0) {
        errs.push('tp.signDoneSeen.<accountKey> not written to localStorage');
      }
      if (!hiddenOnRevisit) {
        errs.push(`banner still visible after tab leave+revisit ("${textAfterRevisit}")`);
      }
      if (autoHidMs === null || autoHidMs > MAX_HIDE_TIMEOUT_MS) {
        errs.push(`auto-hide timeout exceeded ${MAX_HIDE_TIMEOUT_MS}ms (autoHidMs=${autoHidMs})`);
      }

      tracker.recordAssertion({
        scenario,
        id: 'sign_done_suppression_probe',
        status: errs.length > 0 ? 'FAIL' : 'PASS',
        source: 'synthetic_probe',
        view: 'ForumsHubView',
        controls: ['forums:home-sign-progress-text'],
        detail:
          errs.length > 0
            ? errs.join('; ')
            : `shownOnce="${shownText}", wroteKeys=${writtenKeys.join(',')}, hiddenOnRevisit=true, autoHidMs=${autoHidMs}ms (<=${MAX_HIDE_TIMEOUT_MS}ms)`,
        metrics: { shownOnce, writtenKeys, hiddenOnRevisit, autoHidMs },
      });
    } finally {
      await page.unroute(statusPattern, sHandler).catch(() => {});
      await page.unroute(forumsPattern, fHandler).catch(() => {});
      // Restore original localStorage keys
      await page.evaluate(
        ({ prefix, backup }) => {
          for (const k of Object.keys(localStorage)) {
            if (k.startsWith(prefix)) localStorage.removeItem(k);
          }
          for (const [k, v] of Object.entries(backup)) {
            if (v !== null) localStorage.setItem(k, v);
          }
        },
        { prefix: SIGN_DONE_STORAGE_PREFIX, backup: backupKeys },
      );
      await page.reload({ waitUntil: 'domcontentloaded' });
      await politeWait(page, 600, 900);
    }
  }

  // ------------------------------------------------------------------
  // B. Read-Only User Dossier Check
  // ------------------------------------------------------------------
  await tapRootTab(page, 'home');
  await politeWait(page, 600, 900);

  const start5xx = tracker.httpStats.status5xx.length;
  const authorTrigger = activeMain(page)
    .locator('[data-testid="feed-card"] button[aria-label*="主页"], [data-testid="feed-card"] button:has(img)')
    .first();

  if (!(await authorTrigger.isVisible({ timeout: 4000 }).catch(() => false))) {
    tracker.recordAssertion({
      scenario,
      id: 'user_dossier_readonly',
      status: 'SKIP',
      source: 'real',
      view: 'ProfileDrawer',
      detail: 'No author avatar/profile trigger found on home feed',
    });
    return;
  }

  await authorTrigger.tap().catch(() => authorTrigger.click());
  tracker.markControl('profile:open-dossier');
  await politeWait(page, 1000, 1500);

  const drawerMetrics = await page.evaluate(() => {
    const aside = document.querySelector('aside:not([aria-hidden="true"])');
    const stats = document.querySelector('[data-testid="profile-stats"]');
    const hiddenNotice = document.querySelector('[data-testid="profile-hidden-notice"]');
    const recoveredNotice = document.querySelector('[data-testid="profile-recovered-notice"]');
    const tab = document.querySelector('[data-testid^="profile-tab-"]');
    const target = aside || stats?.closest('div');
    if (!target) return { open: false };
    return {
      open: true,
      overflowX: target.scrollWidth > target.clientWidth + 2,
      scrollWidth: target.scrollWidth,
      clientWidth: target.clientWidth,
      hasStats: Boolean(stats),
      hasTab: Boolean(tab),
      hiddenNotice: Boolean(hiddenNotice),
      recoveredNotice: Boolean(recoveredNotice),
    };
  });
  const new5xx = tracker.httpStats.status5xx.slice(start5xx);

  const errs = [];
  if (!drawerMetrics.open) errs.push('ProfileDrawer did not open');
  if (drawerMetrics.overflowX) errs.push(`horizontal overflow (${drawerMetrics.scrollWidth}>${drawerMetrics.clientWidth})`);
  if (new5xx.length > 0) errs.push(`http5xx=${new5xx.length}`);

  tracker.recordAssertion({
    scenario,
    id: 'user_dossier_readonly',
    status: errs.length > 0 ? 'FAIL' : 'PASS',
    source: 'real',
    view: 'ProfileDrawer',
    controls: ['profile:profile-stats', 'profile:profile-tab'],
    detail:
      errs.length > 0
        ? errs.join('; ')
        : `open=true, hasStats=${drawerMetrics.hasStats}, hiddenNotice=${drawerMetrics.hiddenNotice}, recoveredNotice=${drawerMetrics.recoveredNotice}, 5xx=0`,
    metrics: drawerMetrics,
  });

  await closeDrawer(page);
}
