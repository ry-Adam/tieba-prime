/**
 * Scenario 1: `unfollowed_forum_matrix`
 *
 * Verifies real unfollowed-forum browsing across ALL sorts/filters
 * (`sort=0` 回复, `sort=1` 发布, `sort=2` 热门, `good_only` 精华), plus the
 * name-only / `fid=0` entry path, asserting zero BindForumDialog walls,
 * zero HTTP 5xx, zero protobuf/decode error banners, and zero pollution of
 * `GET /api/forums`.
 */

import {
  apiRequestJson,
  computeForumsDiff,
  isBindForumDialogVisible,
  normalizeForumName,
  politeWait,
  scanVisibleErrorBanners,
} from './helpers.mjs';

const CANDIDATE_FORUMS = ['摄影', '显卡', '旅行', '美食', '数码', '钓鱼', '汽车'];

export async function runUnfollowedForumMatrix({
  page,
  apiBase,
  localToken,
  tracker,
  tapRootTab,
  activeMain,
  dismissDialogs,
}) {
  const scenario = 'unfollowed_forum_matrix';
  tracker.markView('SearchView');
  tracker.markView('ForumView');

  // 1. Baseline GET /api/forums
  const baseRes = await apiRequestJson(apiBase, localToken, '/api/forums');
  if (!baseRes.ok || !Array.isArray(baseRes.json?.data)) {
    tracker.recordAssertion({
      scenario,
      id: 'baseline_forums_fetch',
      status: 'FAIL',
      source: 'real',
      view: 'ForumsHubView',
      detail: `GET /api/forums failed: HTTP ${baseRes.status}`,
    });
    return { discoveredForum: null, discoveredTid: null, discoveredPid: null };
  }

  const baselineForums = baseRes.json.data;
  const baselineNames = new Set(baselineForums.map((f) => normalizeForumName(f?.fname)).filter(Boolean));
  const baselineFids = new Set(baselineForums.map((f) => Number(f?.fid || 0)).filter((n) => n > 0));
  tracker.recordAssertion({
    scenario,
    id: 'baseline_forums_fetch',
    status: 'PASS',
    source: 'real',
    view: 'ForumsHubView',
    detail: `baselineCount=${baselineForums.length}`,
  });

  // 2. Open Search UI and pick a real forum NOT in baselineSet
  await dismissDialogs(page);
  await tapRootTab(page, 'home');
  await politeWait(page, 280, 380);

  const openSearchBtn = page
    .locator('[data-testid="mobile-search-btn"], [data-testid="topbar-full-search-btn"]')
    .first();
  if (!(await openSearchBtn.isVisible().catch(() => false))) {
    tracker.recordAssertion({
      scenario,
      id: 'open_search_ui',
      status: 'FAIL',
      source: 'real',
      view: 'SearchView',
      detail: 'Search trigger button not visible',
    });
    return { discoveredForum: null, discoveredTid: null, discoveredPid: null };
  }
  await openSearchBtn.tap().catch(() => openSearchBtn.click());
  tracker.markControl('shell:mobile-search-btn');
  await politeWait(page, 300, 420);

  let chosenForum = null;
  const searchInput = page.locator('input[aria-label="搜索关键词"], input[type="search"]').first();
  if (!(await searchInput.isVisible().catch(() => false))) {
    tracker.recordAssertion({
      scenario,
      id: 'search_input_visible',
      status: 'FAIL',
      source: 'real',
      view: 'SearchView',
      detail: 'Search input not visible after tapping search button',
    });
    return { discoveredForum: null, discoveredTid: null, discoveredPid: null };
  }

  for (const cand of CANDIDATE_FORUMS) {
    if (baselineNames.has(normalizeForumName(cand))) continue;
    await searchInput.fill(cand);
    tracker.markControl('search:keyword-input');
    const res = await apiRequestJson(
      apiBase,
      localToken,
      `/api/search/forums?q=${encodeURIComponent(cand)}`,
    );
    await politeWait(page, 260, 380);
    const items = Array.isArray(res.json?.data?.items)
      ? res.json.data.items
      : Array.isArray(res.json?.data)
        ? res.json.data
        : [];
    const match = items.find((item) => {
      const fid = Number(item?.fid || 0);
      const norm = normalizeForumName(item?.fname || item?.name);
      return norm && !baselineNames.has(norm) && !(fid > 0 && baselineFids.has(fid));
    });
    if (match) {
      chosenForum = {
        fid: Number(match.fid || 0),
        fname: String(match.fname || match.name || cand).replace(/吧$/, '').trim(),
        query: cand,
      };
      break;
    }
  }

  if (!chosenForum) {
    tracker.recordAssertion({
      scenario,
      id: 'find_unfollowed_forum',
      status: 'SKIP',
      source: 'real',
      view: 'SearchView',
      detail: `No unfollowed forum returned from candidates: ${CANDIDATE_FORUMS.join(',')}`,
    });
    return { discoveredForum: null, discoveredTid: null, discoveredPid: null };
  }

  tracker.setScenarioMeta(scenario, { chosenForum });
  tracker.recordAssertion({
    scenario,
    id: 'find_unfollowed_forum',
    status: 'PASS',
    source: 'real',
    view: 'SearchView',
    detail: `chosen=${chosenForum.fname} (fid=${chosenForum.fid})`,
  });

  // Perform UI search and open the unfollowed forum
  await searchInput.fill(chosenForum.query);
  await searchInput.press('Enter').catch(async () => {
    const submitBtn = page.locator('form button[type="submit"]:has-text("搜索")').first();
    if (await submitBtn.isVisible().catch(() => false)) await submitBtn.tap().catch(() => submitBtn.click());
  });
  await politeWait(page, 900, 1200);

  const forumsTab = page.locator('[data-testid="search-tab-forums"]').first();
  if (await forumsTab.isVisible().catch(() => false)) {
    await forumsTab.tap().catch(() => forumsTab.click());
    tracker.markControl('search:search-tab-forums');
    await politeWait(page, 400, 600);
  }

  const forumResult = activeMain(page)
    .locator(`button:has-text("${chosenForum.fname}"), a:has-text("${chosenForum.fname}")`)
    .first();
  let openedViaUi = false;
  if (await forumResult.isVisible().catch(() => false)) {
    await forumResult.tap().catch(() => forumResult.click());
    tracker.markControl('search:open-forum-result');
    await politeWait(page, 1200, 1600);
    openedViaUi = true;
  } else {
    // Fallback: open via SearchBarHeader smart-paste link pill
    await searchInput.fill(`https://tieba.baidu.com/f?kw=${encodeURIComponent(chosenForum.fname)}`);
    await politeWait(page, 300, 420);
    const pill = page.locator('[data-testid="search-smart-link-pill"]').first();
    if (await pill.isVisible().catch(() => false)) {
      await pill.tap().catch(() => pill.click());
      tracker.markControl('search:search-smart-link-pill');
      await politeWait(page, 1200, 1600);
      openedViaUi = true;
    }
  }

  const bindWall = await isBindForumDialogVisible(page);
  tracker.recordAssertion({
    scenario,
    id: 'no_bind_forum_dialog',
    status: !openedViaUi ? 'SKIP' : bindWall ? 'FAIL' : 'PASS',
    source: 'real',
    view: 'ForumView',
    detail: !openedViaUi
      ? `Could not trigger UI open for ${chosenForum.fname}`
      : bindWall
        ? `BindForumDialog appeared when opening unfollowed forum ${chosenForum.fname}`
        : `Opened ${chosenForum.fname} directly with no BindForumDialog`,
  });

  if (bindWall) {
    await dismissDialogs(page);
  }

  // Wait for initial forum feed to settle
  await page
    .locator('[data-testid="forum-native-tabs"]')
    .first()
    .waitFor({ state: 'visible', timeout: 8000 })
    .catch(() => {});

  let discoveredTid = null;
  let discoveredPid = null;

  const sortMatrix = [
    {
      id: 'sort_0_reply',
      label: 'sort=0 (按回复)',
      allowEmpty: false,
      activate: async () => {
        const latest = page.locator('[data-testid="forum-tab-latest"]').first();
        if (await latest.isVisible().catch(() => false)) {
          await latest.tap().catch(() => latest.click());
          tracker.markControl('forum:forum-tab-latest');
          await politeWait(page, 260, 380);
        }
        const reply = page.locator('[data-testid="forum-sort-reply"]').first();
        if (!(await reply.isVisible().catch(() => false))) return { ok: false, reason: 'forum-sort-reply not visible' };
        await reply.tap().catch(() => reply.click());
        tracker.markControl('forum:forum-sort-reply');
        return { ok: true };
      },
    },
    {
      id: 'sort_1_publish',
      label: 'sort=1 (按发帖时间)',
      allowEmpty: false,
      activate: async () => {
        const latest = page.locator('[data-testid="forum-tab-latest"]').first();
        if (await latest.isVisible().catch(() => false)) {
          await latest.tap().catch(() => latest.click());
          tracker.markControl('forum:forum-tab-latest');
          await politeWait(page, 260, 380);
        }
        const pub = page.locator('[data-testid="forum-sort-publish"]').first();
        if (!(await pub.isVisible().catch(() => false))) return { ok: false, reason: 'forum-sort-publish not visible' };
        await pub.tap().catch(() => pub.click());
        tracker.markControl('forum:forum-sort-publish');
        return { ok: true };
      },
    },
    {
      id: 'sort_2_hot',
      label: 'sort=2 (热门/最新)',
      allowEmpty: false,
      activate: async () => {
        const hot = page.locator('[data-testid="forum-tab-hot"]').first();
        if (!(await hot.isVisible().catch(() => false))) return { ok: false, reason: 'forum-tab-hot not visible' };
        await hot.tap().catch(() => hot.click());
        tracker.markControl('forum:forum-tab-hot');
        return { ok: true };
      },
    },
    {
      id: 'good_only',
      label: 'good_only (精品)',
      allowEmpty: true,
      activate: async () => {
        const good = page.locator('[data-testid="forum-tab-good"]').first();
        if (!(await good.isVisible().catch(() => false))) return { ok: false, reason: 'forum-tab-good not visible' };
        await good.tap().catch(() => good.click());
        tracker.markControl('forum:forum-tab-good');
        return { ok: true };
      },
    },
  ];

  // 3. Switch across all sorts/filters with polite 260-400ms spacing
  for (const step of sortMatrix) {
    const start5xx = tracker.httpStats.status5xx.length;
    const act = await step.activate();
    if (!act.ok) {
      tracker.recordAssertion({
        scenario,
        id: step.id,
        status: openedViaUi ? 'FAIL' : 'SKIP',
        source: 'real',
        view: 'ForumView',
        detail: `${step.label}: ${act.reason}`,
      });
      continue;
    }

    await politeWait(page, 300, 420);
    // Allow upstream thread list to finish rendering
    await page
      .waitForFunction(
        () => {
          const main = document.querySelector('main:not([aria-hidden="true"])');
          if (!main) return false;
          if (main.querySelectorAll('article').length > 0) return true;
          const txt = main.textContent || '';
          return txt.includes('暂无') || txt.includes('没有更多') || txt.includes('失败') || txt.includes('不符');
        },
        null,
        { timeout: 10000 },
      )
      .catch(() => {});
    await politeWait(page, 260, 380);

    const new5xx = tracker.httpStats.status5xx.slice(start5xx);
    const banners = await scanVisibleErrorBanners(page);
    const state = await activeMain(page).evaluate((el) => {
      const articles = el.querySelectorAll('article');
      const txt = el.textContent || '';
      const emptyOk = /暂无|还没有帖子|没有精品/.test(txt);
      return { threadCount: articles.length, emptyOk };
    });

    const reasons = [];
    if (new5xx.length > 0) reasons.push(`http5xx=${new5xx.map((r) => `${r.status}:${r.url}`).join(',')}`);
    if (banners.length > 0) reasons.push(`errorBanner=${banners[0].pattern}(${banners[0].text})`);
    if (state.threadCount === 0 && !(step.allowEmpty && state.emptyOk)) {
      reasons.push(`noThreadsRendered(emptyOk=${state.emptyOk})`);
    }

    tracker.recordAssertion({
      scenario,
      id: step.id,
      status: reasons.length > 0 ? 'FAIL' : 'PASS',
      source: 'real',
      view: 'ForumView',
      detail:
        reasons.length > 0
          ? `${step.label}: ${reasons.join('; ')}`
          : `${step.label}: threads=${state.threadCount}, 5xx=0, banners=0${state.threadCount === 0 ? ' (honest empty state)' : ''}`,
      metrics: { threadCount: state.threadCount, http5xx: new5xx.length, errorBanners: banners.length },
    });
  }

  // Capture a real tid/fid/pid from the unfollowed forum API for downstream scenarios
  const threadProbe = await apiRequestJson(
    apiBase,
    localToken,
    `/api/forums/${chosenForum.fid > 0 ? chosenForum.fid : 0}/threads?fname=${encodeURIComponent(chosenForum.fname)}&page=1&sort=0`,
  );
  const probeItems = Array.isArray(threadProbe.json?.data?.items) ? threadProbe.json.data.items : [];
  if (probeItems.length > 0 && Number(probeItems[0]?.tid) > 0) {
    discoveredTid = Number(probeItems[0].tid);
    if (Number(probeItems[0]?.first_post_id || probeItems[0]?.pid) > 0) {
      discoveredPid = Number(probeItems[0].first_post_id || probeItems[0].pid);
    }
  }

  // 4. Explicit fid=0 / name-only entry path check (read-only API + UI smart-paste)
  await politeWait(page, 280, 400);
  const fidZeroRes = await apiRequestJson(
    apiBase,
    localToken,
    `/api/forums/0/threads?fname=${encodeURIComponent(chosenForum.fname)}&page=1&sort=0`,
  );
  const fidZeroMsg = String(fidZeroRes.json?.error || fidZeroRes.json?.message || fidZeroRes.rawText || '');
  const fidZeroMismatch = fidZeroMsg.includes('贴吧名称与编号不符');
  const fidZeroReasons = [];
  if (fidZeroRes.status >= 500) fidZeroReasons.push(`HTTP ${fidZeroRes.status}`);
  if (fidZeroMismatch) fidZeroReasons.push('ERROR_NAME_FID_MISMATCH(贴吧名称与编号不符)');
  if (!fidZeroRes.ok && fidZeroReasons.length === 0) fidZeroReasons.push(`HTTP ${fidZeroRes.status}: ${fidZeroMsg.slice(0, 120)}`);

  tracker.recordAssertion({
    scenario,
    id: 'fid_zero_name_only_api',
    status: fidZeroReasons.length > 0 ? 'FAIL' : 'PASS',
    source: 'real',
    view: 'ForumView',
    detail:
      fidZeroReasons.length > 0
        ? `fid=0&fname=${chosenForum.fname}: ${fidZeroReasons.join('; ')}`
        : `fid=0&fname=${chosenForum.fname}: HTTP ${fidZeroRes.status}, threads=${Array.isArray(fidZeroRes.json?.data?.items) ? fidZeroRes.json.data.items.length : 0}, no mismatch`,
    metrics: { status: fidZeroRes.status, fidZeroMismatch },
  });

  // Also exercise smart-paste `/f?kw=<unfollowed_name>` in SearchBarHeader
  await tapRootTab(page, 'home');
  await politeWait(page, 260, 380);
  if (await openSearchBtn.isVisible().catch(() => false)) {
    await openSearchBtn.tap().catch(() => openSearchBtn.click());
    await politeWait(page, 280, 380);
    const inp = page.locator('input[aria-label="搜索关键词"], input[type="search"]').first();
    if (await inp.isVisible().catch(() => false)) {
      const start5xx = tracker.httpStats.status5xx.length;
      await inp.fill(`https://tieba.baidu.com/f?kw=${encodeURIComponent(chosenForum.fname)}`);
      await politeWait(page, 280, 380);
      const pill = page.locator('[data-testid="search-smart-link-pill"]').first();
      if (await pill.isVisible().catch(() => false)) {
        await pill.tap().catch(() => pill.click());
        tracker.markControl('search:search-smart-link-pill');
        await politeWait(page, 900, 1300);
        const banners = await scanVisibleErrorBanners(page, ['贴吧名称与编号不符']);
        const new5xx = tracker.httpStats.status5xx.slice(start5xx);
        const wall = await isBindForumDialogVisible(page);
        const errs = [];
        if (wall) errs.push('BindForumDialog opened');
        if (new5xx.length > 0) errs.push(`http5xx=${new5xx.length}`);
        if (banners.length > 0) errs.push(`banner=${banners[0].pattern}`);
        tracker.recordAssertion({
          scenario,
          id: 'fid_zero_smart_paste_ui',
          status: errs.length > 0 ? 'FAIL' : 'PASS',
          source: 'real',
          view: 'ForumView',
          detail: errs.length > 0 ? errs.join('; ') : `Smart-paste /f?kw=${chosenForum.fname} opened cleanly`,
        });
      } else {
        tracker.recordAssertion({
          scenario,
          id: 'fid_zero_smart_paste_ui',
          status: 'FAIL',
          source: 'real',
          view: 'SearchView',
          detail: 'search-smart-link-pill did not appear for /f?kw URL',
        });
      }
    }
  }

  // 5. Verify zero pollution of GET /api/forums
  await politeWait(page, 280, 400);
  const afterRes = await apiRequestJson(apiBase, localToken, '/api/forums');
  if (!afterRes.ok || !Array.isArray(afterRes.json?.data)) {
    tracker.recordAssertion({
      scenario,
      id: 'zero_forums_pollution',
      status: 'FAIL',
      source: 'real',
      view: 'ForumsHubView',
      detail: `Post-scenario GET /api/forums failed: HTTP ${afterRes.status}`,
    });
  } else {
    const diff = computeForumsDiff(baselineForums, afterRes.json.data, [chosenForum.fname]);
    tracker.setForumsDiff(diff);
    const reasons = [];
    if (diff.delta !== 0) reasons.push(`count changed ${diff.baselineCount}->${diff.afterCount} (delta=${diff.delta})`);
    if (diff.visitedPolluted.length > 0) {
      reasons.push(`visited unfollowed forum added: ${diff.visitedPolluted.map((f) => `${f.fname}:${f.fid}`).join(',')}`);
    }
    if (diff.flippedToFollowed.length > 0) {
      reasons.push(`flippedToFollowed: ${diff.flippedToFollowed.map((f) => f.fname).join(',')}`);
    }
    if (diff.fidZeroEntries.length > 0) {
      reasons.push(`fid=0 entry in /api/forums: ${diff.fidZeroEntries.map((f) => f.fname).join(',')}`);
    }
    tracker.recordAssertion({
      scenario,
      id: 'zero_forums_pollution',
      status: reasons.length > 0 ? 'FAIL' : 'PASS',
      source: 'real',
      view: 'ForumsHubView',
      detail:
        reasons.length > 0
          ? reasons.join('; ')
          : `baseline=${diff.baselineCount}, after=${diff.afterCount}, delta=0, fid0=0`,
      metrics: diff,
    });
  }

  return { discoveredForum: chosenForum, discoveredTid, discoveredPid };
}
