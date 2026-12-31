/**
 * Scenario 4: `deeplink_smart_paste_matrix`
 *
 * Tests all 4 Tieba deep-link formats in `SearchBarHeader` (`search-smart-link-pill`)
 * AND via read-only `POST /api/links/resolve`:
 *   1. `https://tieba.baidu.com/p/<tid>?pid=<pid>&see_lz=1`
 *   2. `https://tieba.baidu.com/f?kw=%C9%E3%D3%B0` (GBK percent-encoded `摄影`)
 *   3. `com.baidu.tieba://unidispatch/pb?tid=<tid>`
 *   4. Mixed Chinese share text: `快来看这个帖子 https://tieba.baidu.com/p/<tid> 分享给你`
 */

import {
  apiRequestJson,
  hasMojibake,
  isBindForumDialogVisible,
  politeWait,
} from './helpers.mjs';

const FALLBACK_PUBLIC_TID = 8900000001;

export async function runDeeplinkSmartPasteMatrix({
  page,
  apiBase,
  localToken,
  tracker,
  tapRootTab,
  dismissDialogs,
  discoveredTid,
  discoveredPid,
}) {
  const scenario = 'deeplink_smart_paste_matrix';
  tracker.markView('SearchView');
  await dismissDialogs(page);

  let tid = Number(discoveredTid || 0);
  let pid = Number(discoveredPid || 0);
  let tidSource = 'real';

  if (!tid) {
    const feedRes = await apiRequestJson(apiBase, localToken, '/api/feed/personalized?page=1');
    const items = Array.isArray(feedRes.json?.data?.items) ? feedRes.json.data.items : [];
    const hit = items.find((i) => Number(i?.tid) > 0);
    if (hit) {
      tid = Number(hit.tid);
      pid = Number(hit.first_post_id || hit.pid || 0);
    }
  }
  if (!tid) {
    tid = FALLBACK_PUBLIC_TID;
    pid = 123456;
    tidSource = 'synthetic_probe';
  }
  if (!pid) pid = 123456;

  const cases = [
    {
      id: 'web_thread_see_lz',
      input: `https://tieba.baidu.com/p/${tid}?pid=${pid}&see_lz=1`,
      expectKind: 'thread',
      expectTid: tid,
      expectSeeLz: true,
      expectText: null,
      source: tidSource,
    },
    {
      id: 'gbk_forum_kw',
      input: 'https://tieba.baidu.com/f?kw=%C9%E3%D3%B0',
      expectKind: 'forum',
      expectTid: null,
      expectSeeLz: null,
      expectText: '摄影',
      source: 'real',
    },
    {
      id: 'app_scheme_unidispatch_pb',
      input: `com.baidu.tieba://unidispatch/pb?tid=${tid}`,
      expectKind: 'thread',
      expectTid: tid,
      expectSeeLz: null,
      expectText: null,
      source: tidSource,
    },
    {
      id: 'mixed_chinese_share_text',
      input: `快来看这个帖子 https://tieba.baidu.com/p/${tid} 分享给你`,
      expectKind: 'thread',
      expectTid: tid,
      expectSeeLz: null,
      expectText: null,
      source: tidSource,
    },
  ];

  for (const tc of cases) {
    // 1. Read-only POST /api/links/resolve check
    const res = await apiRequestJson(apiBase, localToken, '/api/links/resolve', {
      method: 'POST',
      body: { input: tc.input },
    });
    const data = res.json?.data ?? null;
    const apiErrs = [];
    if (res.status !== 200) apiErrs.push(`HTTP ${res.status}`);
    if (!data || data.kind !== tc.expectKind) {
      apiErrs.push(`kind=${data?.kind ?? 'null'} (expected ${tc.expectKind})`);
    }
    if (tc.expectTid !== null && Number(data?.tid) !== tc.expectTid) {
      apiErrs.push(`tid=${data?.tid} (expected ${tc.expectTid})`);
    }
    if (tc.expectSeeLz === true && data?.see_lz !== true) {
      apiErrs.push(`see_lz=${data?.see_lz} (expected true)`);
    }
    if (tc.expectText && !String(data?.kw || data?.fname || '').includes(tc.expectText)) {
      apiErrs.push(`kw="${data?.kw ?? ''}" (expected "${tc.expectText}")`);
    }
    tracker.recordAssertion({
      scenario,
      id: `api_resolve_${tc.id}`,
      status: apiErrs.length > 0 ? 'FAIL' : 'PASS',
      source: tc.source,
      view: 'SearchView',
      detail: apiErrs.length > 0 ? apiErrs.join('; ') : `HTTP 200 kind=${data.kind}${data.kw ? ` kw=${data.kw}` : ''}${data.tid ? ` tid=${data.tid}` : ''}`,
      metrics: data,
    });

    // 2. SearchBarHeader UI pill check + click routing check
    await dismissDialogs(page);
    await tapRootTab(page, 'home');
    await politeWait(page, 260, 360);
    const openSearchBtn = page.locator('[data-testid="mobile-search-btn"], [data-testid="topbar-full-search-btn"]').first();
    if (!(await openSearchBtn.isVisible().catch(() => false))) {
      tracker.recordAssertion({
        scenario,
        id: `ui_pill_${tc.id}`,
        status: 'FAIL',
        source: tc.source,
        view: 'SearchView',
        detail: 'Search trigger not visible',
      });
      continue;
    }
    await openSearchBtn.tap().catch(() => openSearchBtn.click());
    await politeWait(page, 260, 360);
    const inp = page.locator('input[aria-label="搜索关键词"], input[type="search"]').first();
    await inp.fill(tc.input);
    tracker.markControl('search:keyword-input');
    await politeWait(page, 260, 360);

    const pill = page.locator('[data-testid="search-smart-link-pill"]').first();
    const pillVis = await pill.isVisible().catch(() => false);
    const pillText = pillVis ? (await pill.textContent().catch(() => ''))?.trim().replace(/\s+/g, ' ') : '';

    const uiErrs = [];
    if (!pillVis) {
      uiErrs.push('search-smart-link-pill not visible');
    } else {
      if (hasMojibake(pillText)) uiErrs.push(`mojibake detected in pill: "${pillText}"`);
      if (tc.expectText && !pillText.includes(tc.expectText)) {
        uiErrs.push(`expected "${tc.expectText}" in pill label "${pillText}"`);
      }
      const start5xx = tracker.httpStats.status5xx.length;
      await pill.tap().catch(() => pill.click());
      tracker.markControl('search:search-smart-link-pill');
      await politeWait(page, 800, 1100);
      const wall = await isBindForumDialogVisible(page);
      const new5xx = tracker.httpStats.status5xx.slice(start5xx);
      if (wall) uiErrs.push('BindForumDialog appeared after clicking smart pill');
      if (new5xx.length > 0) uiErrs.push(`http5xx=${new5xx.length}`);
    }

    tracker.recordAssertion({
      scenario,
      id: `ui_pill_${tc.id}`,
      status: uiErrs.length > 0 ? 'FAIL' : 'PASS',
      source: tc.source,
      view: 'SearchView',
      controls: ['search:search-smart-link-pill'],
      detail: uiErrs.length > 0 ? uiErrs.join('; ') : `pill="${pillText}", clean route, 0 5xx`,
    });
  }
}
