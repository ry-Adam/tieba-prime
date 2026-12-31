/**
 * Shared pure helpers, safety guards, gesture dispatchers, and AST-denominator
 * coverage tracking for `tests/real-smoke/mobile-touch-ime.mjs`.
 *
 * All helpers in this module are strictly read-only against real Baidu APIs.
 */

import assert from 'node:assert/strict';

export const ALL_SCENARIOS = [
  'unfollowed_forum_matrix',
  'cold_restart_0ms_cache',
  'media_gestures_and_long_image',
  'deeplink_smart_paste_matrix',
  'sign_bar_and_dossier',
];

export const DEFAULT_ALLOWED_MUTATING_API_RE = /^\/api\/(auth\/ws-ticket|accounts\/qr\/start|links\/resolve)$/;
export const DEFAULT_BAIDU_HOST_RE = /(^|\.)(baidu\.com|bdstatic\.com|tieba\.baidu\.com)$/i;

export const SKELETON_SELECTORS = [
  '.skeleton',
  '.animate-pulse',
  '[data-testid="pm-contacts-skeleton"]',
  '[data-testid="profile-posts-skeleton"]',
  '[data-testid="profile-forums-skeleton"]',
  '[data-testid="profile-people-skeleton"]',
  '[aria-busy="true"]',
];

export const ERROR_BANNER_PATTERNS = [
  '贴吧名称与编号不符',
  'protobuf',
  'decode error',
  'DecodeError',
  '解析失败',
  '解码失败',
  '话题加载失败',
  '热点榜加载失败',
  '请求失败',
  '加载失败',
  'Internal Server Error',
  'Bad Gateway',
  'Service Unavailable',
];

/**
 * Parse `--scenarios <csv>` CLI value.
 * Supports: `all`, `none`, or comma-separated subset of `ALL_SCENARIOS`.
 */
export function parseScenariosFlag(raw) {
  if (raw === undefined || raw === null || raw === '') {
    return [...ALL_SCENARIOS];
  }
  const normalized = String(raw).trim().toLowerCase();
  if (normalized === 'all') return [...ALL_SCENARIOS];
  if (normalized === 'none' || normalized === 'skip') return [];
  const ids = normalized
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  if (ids.length === 0) {
    throw new Error('--scenarios requires "all", "none", or at least one valid scenario ID');
  }
  const invalid = ids.filter((id) => !ALL_SCENARIOS.includes(id));
  if (invalid.length > 0) {
    throw new Error(
      `Unknown scenario ID(s) in --scenarios: ${invalid.join(', ')}. Valid: all, none, ${ALL_SCENARIOS.join(', ')}`,
    );
  }
  return [...new Set(ids)];
}

export function normalizeForumName(raw) {
  return String(raw ?? '')
    .trim()
    .replace(/吧$/, '')
    .trim()
    .toLowerCase();
}

export function redactUrl(raw) {
  try {
    const u = new URL(raw);
    return `${u.origin}${u.pathname}`;
  } catch {
    return String(raw ?? '').split('?')[0];
  }
}

export function parseTranslateMatrix(transformValue) {
  if (!transformValue || transformValue === 'none') {
    return { tx: 0, ty: 0, scaleX: 1, scaleY: 1 };
  }
  const m3d = transformValue.match(/^matrix3d\(([^)]+)\)$/);
  if (m3d) {
    const nums = m3d[1].split(',').map((n) => parseFloat(n.trim()));
    if (nums.length === 16 && nums.every(Number.isFinite)) {
      return {
        tx: nums[12],
        ty: nums[13],
        scaleX: Math.hypot(nums[0], nums[1]),
        scaleY: Math.hypot(nums[4], nums[5]),
      };
    }
  }
  const m2d = transformValue.match(/^matrix\(([^)]+)\)$/);
  if (m2d) {
    const nums = m2d[1].split(',').map((n) => parseFloat(n.trim()));
    if (nums.length === 6 && nums.every(Number.isFinite)) {
      return {
        tx: nums[4],
        ty: nums[5],
        scaleX: Math.hypot(nums[0], nums[1]),
        scaleY: Math.hypot(nums[2], nums[3]),
      };
    }
  }
  const t3d = transformValue.match(/translate3d\(([-0-9.]+)px,\s*([-0-9.]+)px/);
  if (t3d) {
    const s = transformValue.match(/scale\(([-0-9.]+)\)/);
    const scale = s ? parseFloat(s[1]) : 1;
    return { tx: parseFloat(t3d[1]) || 0, ty: parseFloat(t3d[2]) || 0, scaleX: scale, scaleY: scale };
  }
  return { tx: 0, ty: 0, scaleX: 1, scaleY: 1 };
}

export function hasMojibake(text) {
  if (!text) return false;
  if (text.includes('\uFFFD')) return true;
  // Detect obvious UTF-8-as-Latin-1/Windows-1252 mojibake sequences like "æ‘„å½±" or "Ã¤Ã¶Ã¼"
  return /[\u00C0-\u00FF][\u0080-\u00FF\u2018-\u203A]{2,}/.test(text);
}

/**
 * Generate a crisp, strictly local SVG data-URL image.
 * Used only for tagged `synthetic_probe` media tests when real feed samples lack
 * tall images or multi-slide images.
 */
export function buildSyntheticImageDataUrl({
  width = 400,
  height = 1600,
  label = 'SYNTHETIC PROBE',
  accent = '#2563eb',
  bg = '#0f172a',
} = {}) {
  const bandHeight = 200;
  const bands = Math.max(1, Math.ceil(height / bandHeight));
  const rects = [];
  for (let i = 0; i < bands; i += 1) {
    const y = i * bandHeight;
    const fill = i % 2 === 0 ? bg : '#1e293b';
    rects.push(
      `<rect x="0" y="${y}" width="${width}" height="${bandHeight}" fill="${fill}"/>` +
        `<line x1="0" y1="${y}" x2="${width}" y2="${y}" stroke="${accent}" stroke-width="2" stroke-opacity="0.55"/>` +
        `<text x="${Math.round(width / 2)}" y="${y + Math.round(bandHeight / 2) + 8}" fill="#e2e8f0" ` +
        `font-family="sans-serif" font-size="24" font-weight="600" text-anchor="middle">${label} #${i + 1}</text>`,
    );
  }
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">` +
    rects.join('') +
    `</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

export async function politeWait(page, minMs = 260, maxMs = 420) {
  const lo = Math.max(0, Math.round(minMs));
  const hi = Math.max(lo, Math.round(maxMs));
  const ms = hi > lo ? lo + Math.floor(Math.random() * (hi - lo + 1)) : lo;
  await page.waitForTimeout(ms);
  return ms;
}

/**
 * Compute diff between baseline and post-scenario `GET /api/forums` snapshots.
 */
export function computeForumsDiff(baselineForums, afterForums, visitedUnfollowed = []) {
  const baseList = Array.isArray(baselineForums) ? baselineForums : [];
  const afterList = Array.isArray(afterForums) ? afterForums : [];

  const baseByFid = new Map();
  const baseByName = new Map();
  for (const f of baseList) {
    if (f?.fid) baseByFid.set(Number(f.fid), f);
    const n = normalizeForumName(f?.fname);
    if (n) baseByName.set(n, f);
  }

  const added = [];
  const flippedToFollowed = [];
  const fidZeroEntries = [];

  for (const f of afterList) {
    const fid = Number(f?.fid || 0);
    const norm = normalizeForumName(f?.fname);
    if (fid === 0) fidZeroEntries.push({ fid, fname: f?.fname ?? '' });
    const prev = (fid > 0 && baseByFid.get(fid)) || (norm && baseByName.get(norm)) || null;
    if (!prev) {
      added.push({ fid, fname: f?.fname ?? '', is_followed: f?.is_followed ?? null });
    } else if (!prev.is_followed && f?.is_followed === true) {
      flippedToFollowed.push({ fid, fname: f?.fname ?? '' });
    }
  }

  const visitedSet = new Set(visitedUnfollowed.map((x) => normalizeForumName(x)).filter(Boolean));
  const visitedPolluted = added.filter((a) => visitedSet.has(normalizeForumName(a.fname)));

  return {
    baselineCount: baseList.length,
    afterCount: afterList.length,
    delta: afterList.length - baseList.length,
    added,
    flippedToFollowed,
    fidZeroEntries,
    visitedPolluted,
    clean:
      afterList.length === baseList.length &&
      added.length === 0 &&
      flippedToFollowed.length === 0 &&
      fidZeroEntries.length === 0,
  };
}

/**
 * Create a scenario tracker that records assertions, visited views, exercised
 * controls, HTTP 4xx/5xx counts, skeleton flashes, and `forumsCountDelta`.
 */
export function createScenarioTracker({ apiBase, outDir } = {}) {
  const assertions = [];
  const visitedViews = new Set();
  const exercisedControls = new Set();
  const scenarioMeta = {};
  const httpStats = {
    totalApiRequests: 0,
    status4xx: [],
    status5xx: [],
  };
  let skeletonFlashCount = 0;
  let forumsCountDelta = null;
  let forumsDiff = null;

  function markView(viewName) {
    if (viewName) visitedViews.add(String(viewName));
  }

  function markControl(controlId) {
    if (controlId) exercisedControls.add(String(controlId));
  }

  function markControls(list) {
    if (!Array.isArray(list)) return;
    for (const c of list) markControl(c);
  }

  function recordHttpResponse({ status, method, url }) {
    if (!apiBase || !url.startsWith(apiBase)) return;
    httpStats.totalApiRequests += 1;
    const entry = { status, method, url: redactUrl(url) };
    if (status >= 500) httpStats.status5xx.push(entry);
    else if (status >= 400) httpStats.status4xx.push(entry);
  }

  function recordAssertion({
    scenario,
    id,
    status,
    source = 'real',
    detail = '',
    view = null,
    controls = [],
    metrics = null,
    viewport = '360x800',
  }) {
    if (!['PASS', 'FAIL', 'SKIP'].includes(status)) {
      throw new Error(`Invalid assertion status "${status}" for ${scenario}/${id}`);
    }
    if (!['real', 'synthetic_probe'].includes(source)) {
      throw new Error(`Invalid assertion source "${source}" for ${scenario}/${id}`);
    }
    if (view) markView(view);
    markControls(controls);
    const entry = {
      scenario,
      id,
      status,
      source,
      viewport,
      detail: String(detail || ''),
      view,
      controls: Array.isArray(controls) ? [...controls] : [],
      metrics,
      at: new Date().toISOString(),
    };
    assertions.push(entry);
    const tag = `[${status}][${source}]`;
    console.log(`  ${tag} ${scenario}/${id}${detail ? ` :: ${detail}` : ''}`);
    return entry;
  }

  function setScenarioMeta(scenario, meta) {
    scenarioMeta[scenario] = { ...(scenarioMeta[scenario] || {}), ...meta };
  }

  function addSkeletonFlashes(n) {
    if (Number.isFinite(n) && n > 0) skeletonFlashCount += n;
  }

  function setForumsDiff(diff) {
    forumsDiff = diff;
    forumsCountDelta = typeof diff?.delta === 'number' ? diff.delta : null;
  }

  function snapshot() {
    return {
      outDir: outDir || null,
      assertions,
      visitedViews: [...visitedViews].sort(),
      exercisedControls: [...exercisedControls].sort(),
      scenarioMeta,
      httpStats,
      skeletonFlashCount,
      forumsCountDelta,
      forumsDiff,
    };
  }

  return {
    assertions,
    visitedViews,
    exercisedControls,
    scenarioMeta,
    httpStats,
    markView,
    markControl,
    markControls,
    recordHttpResponse,
    recordAssertion,
    setScenarioMeta,
    addSkeletonFlashes,
    setForumsDiff,
    snapshot,
  };
}

/**
 * Attach the deny-by-default read-only route guard and listeners to a Playwright page.
 * Call this on EVERY page created in the BrowserContext (including reopened pages
 * after cold-restart kill+reopen).
 */
export async function attachPageGuardAndListeners(page, {
  apiBase,
  allowedMutatingApiRe = DEFAULT_ALLOWED_MUTATING_API_RE,
  baiduHostRe = DEFAULT_BAIDU_HOST_RE,
  blockedRequests,
  consoleErrors,
  pageErrors,
  apiErrors,
  tracker,
}) {
  await page.route('**/*', (route) => {
    const req = route.request();
    const method = req.method().toUpperCase();
    if (method === 'GET' || method === 'HEAD' || method === 'OPTIONS') {
      return route.continue();
    }
    let parsed;
    try {
      parsed = new URL(req.url());
    } catch {
      return route.continue();
    }
    const isLocalApi = parsed.origin === apiBase && parsed.pathname.startsWith('/api/');
    const isBaidu = baiduHostRe.test(parsed.hostname);
    if (isBaidu || (isLocalApi && !allowedMutatingApiRe.test(parsed.pathname))) {
      blockedRequests.push({
        method,
        path: isBaidu ? `${parsed.origin}${parsed.pathname}` : parsed.pathname,
      });
      console.log(`  [GUARD ABORTED] ${method} ${parsed.pathname}`);
      return route.abort('blockedbyclient');
    }
    return route.continue();
  });

  page.on('console', (msg) => {
    if (msg.type() !== 'error') return;
    const text = msg.text();
    if (text.includes('net::ERR_BLOCKED_BY_CLIENT')) return;
    consoleErrors.push(text.slice(0, 300));
  });
  page.on('pageerror', (err) => pageErrors.push(String(err).slice(0, 300)));
  page.on('response', (res) => {
    const status = res.status();
    const url = res.url();
    const method = res.request().method();
    tracker?.recordHttpResponse?.({ status, method, url });
    if (url.startsWith(apiBase) && status >= 400) {
      apiErrors.push({ status, method, url: redactUrl(url) });
    }
  });
}

/**
 * Perform a read-only GET (or allowlisted POST /api/links/resolve) against the local
 * guarded server with the ephemeral Bearer token.
 */
export async function apiRequestJson(apiBase, localToken, pathname, { method = 'GET', body = null, timeoutMs = 15000 } = {}) {
  const upper = method.toUpperCase();
  const isAllowed =
    upper === 'GET' || upper === 'HEAD' || (upper === 'POST' && DEFAULT_ALLOWED_MUTATING_API_RE.test(pathname.split('?')[0]));
  if (!isAllowed) {
    throw new Error(`SAFETY REFUSAL: apiRequestJson blocked non-read-only ${upper} ${pathname}`);
  }
  const res = await fetch(`${apiBase}${pathname}`, {
    method: upper,
    headers: {
      ...(localToken ? { Authorization: `Bearer ${localToken}` } : {}),
      ...(body !== null ? { 'Content-Type': 'application/json' } : {}),
    },
    ...(body !== null ? { body: JSON.stringify(body) } : {}),
    signal: AbortSignal.timeout(timeoutMs),
  });
  const text = await res.text().catch(() => '');
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    json = null;
  }
  return { status: res.status, ok: res.ok, json, rawText: text.slice(0, 400) };
}

/**
 * Scan visible alerts, toasts, and state containers for backend/protobuf/decode errors.
 */
export async function scanVisibleErrorBanners(page, extraPatterns = []) {
  const patterns = [...ERROR_BANNER_PATTERNS, ...extraPatterns];
  return page.evaluate((pats) => {
    const isVis = (el) => {
      if (!(el instanceof HTMLElement)) return false;
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return false;
      const s = getComputedStyle(el);
      return s.visibility !== 'hidden' && s.display !== 'none' && parseFloat(s.opacity) > 0.05;
    };
    const hits = [];
    const candidates = document.querySelectorAll(
      '[role="alert"], [role="status"], [data-testid*="toast"], [data-testid*="error"], main:not([aria-hidden="true"]) h2, main:not([aria-hidden="true"]) p',
    );
    for (const el of candidates) {
      if (!isVis(el)) continue;
      const txt = (el.textContent || '').trim().replace(/\s+/g, ' ');
      if (!txt || txt.length > 260) continue;
      for (const pat of pats) {
        if (txt.toLowerCase().includes(pat.toLowerCase())) {
          hits.push({ pattern: pat, text: txt.slice(0, 140) });
          break;
        }
      }
      if (hits.length >= 6) break;
    }
    return hits;
  }, patterns);
}

/**
 * Detect whether BindForumDialog / bind-wall modal is currently visible.
 */
export async function isBindForumDialogVisible(page) {
  return page.evaluate(() => {
    const dlgs = [...document.querySelectorAll('dialog[open], [role="dialog"]')];
    for (const d of dlgs) {
      if (!(d instanceof HTMLElement)) continue;
      const r = d.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) continue;
      const txt = (d.textContent || '').trim();
      if (txt.includes('添加并进入') || (txt.includes('添加贴吧') && txt.includes('贴吧名称'))) {
        return true;
      }
    }
    return false;
  });
}

/**
 * Dispatch a multi-step touch or pointer drag inside the page context so Svelte
 * gesture listeners receive incremental moves and we can sample computed styles
 * mid-drag (e.g. verifying finger-following `translate3d`).
 */
export async function dispatchMultiStepDrag(page, {
  targetSelector,
  startX,
  startY,
  endX,
  endY,
  steps = 5,
  stepDelayMs = 35,
  mode = 'both', // 'touch' | 'pointer' | 'both'
  sampleAtStep = null,
  sampleSelector = null,
}) {
  return page.evaluate(
    async ({
      targetSelector,
      startX,
      startY,
      endX,
      endY,
      steps,
      stepDelayMs,
      mode,
      sampleAtStep,
      sampleSelector,
    }) => {
      const target = document.querySelector(targetSelector);
      if (!target) return { ok: false, reason: `target not found: ${targetSelector}` };

      const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
      const useTouch = mode === 'touch' || mode === 'both';
      const usePointer = mode === 'pointer' || mode === 'both';
      const pointerId = 101;
      const touchId = 1;

      const makeTouchEvent = (type, x, y, active) => {
        if (typeof Touch !== 'function' || typeof TouchEvent !== 'function') return null;
        const touch = new Touch({
          identifier: touchId,
          target,
          clientX: x,
          clientY: y,
          pageX: x,
          pageY: y,
          screenX: x,
          screenY: y,
          radiusX: 12,
          radiusY: 12,
          force: 0.6,
        });
        const list = active ? [touch] : [];
        return new TouchEvent(type, {
          bubbles: true,
          cancelable: true,
          composed: true,
          touches: list,
          targetTouches: list,
          changedTouches: [touch],
        });
      };

      const makePointerEvent = (type, x, y) =>
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          composed: true,
          pointerId,
          pointerType: 'touch',
          isPrimary: true,
          button: 0,
          buttons: type === 'pointerup' ? 0 : 1,
          clientX: x,
          clientY: y,
        });

      const sampleNode = () => {
        const el = sampleSelector ? document.querySelector(sampleSelector) : target;
        if (!el) return null;
        const cs = getComputedStyle(el);
        return {
          transform: cs.transform,
          inlineTransform: el.style?.transform || '',
          opacity: cs.opacity,
          scrollTop: el.scrollTop ?? null,
          text: (el.textContent || '').trim().slice(0, 120),
        };
      };

      if (usePointer) target.dispatchEvent(makePointerEvent('pointerdown', startX, startY));
      if (useTouch) {
        const ev = makeTouchEvent('touchstart', startX, startY, true);
        if (ev) target.dispatchEvent(ev);
      }

      const samples = [];
      const pickStep = sampleAtStep ?? Math.max(1, Math.floor(steps * 0.65));
      let midSample = null;

      for (let i = 1; i <= steps; i += 1) {
        await sleep(stepDelayMs);
        const ratio = i / steps;
        const x = startX + (endX - startX) * ratio;
        const y = startY + (endY - startY) * ratio;
        if (usePointer) target.dispatchEvent(makePointerEvent('pointermove', x, y));
        if (useTouch) {
          const ev = makeTouchEvent('touchmove', x, y, true);
          if (ev) target.dispatchEvent(ev);
        }
        const snap = sampleNode();
        samples.push({ step: i, x: Math.round(x), y: Math.round(y), ...snap });
        if (i === pickStep) midSample = { step: i, x: Math.round(x), y: Math.round(y), ...snap };
      }

      await sleep(stepDelayMs);
      if (usePointer) target.dispatchEvent(makePointerEvent('pointerup', endX, endY));
      if (useTouch) {
        const ev = makeTouchEvent('touchend', endX, endY, false);
        if (ev) target.dispatchEvent(ev);
      }

      return { ok: true, midSample, samples };
    },
    { targetSelector, startX, startY, endX, endY, steps, stepDelayMs, mode, sampleAtStep, sampleSelector },
  );
}

/**
 * Dispatch a 2-finger pinch touch gesture on `targetSelector`.
 */
export async function dispatchPinchTouch(page, {
  targetSelector,
  centerX,
  centerY,
  startSpread = 60,
  endSpread = 200,
  steps = 5,
  stepDelayMs = 35,
}) {
  return page.evaluate(
    async ({ targetSelector, centerX, centerY, startSpread, endSpread, steps, stepDelayMs }) => {
      const target = document.querySelector(targetSelector);
      if (!target) return { ok: false, reason: `target not found: ${targetSelector}` };
      if (typeof Touch !== 'function' || typeof TouchEvent !== 'function') {
        return { ok: false, reason: 'TouchEvent constructor unavailable' };
      }
      const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
      const mkTouch = (id, x, y) =>
        new Touch({
          identifier: id,
          target,
          clientX: x,
          clientY: y,
          pageX: x,
          pageY: y,
          radiusX: 10,
          radiusY: 10,
          force: 0.6,
        });
      const emit = (type, spread, active) => {
        const half = spread / 2;
        const t1 = mkTouch(11, centerX - half, centerY);
        const t2 = mkTouch(12, centerX + half, centerY);
        const ev = new TouchEvent(type, {
          bubbles: true,
          cancelable: true,
          composed: true,
          touches: active ? [t1, t2] : [],
          targetTouches: active ? [t1, t2] : [],
          changedTouches: [t1, t2],
        });
        target.dispatchEvent(ev);
      };
      emit('touchstart', startSpread, true);
      for (let i = 1; i <= steps; i += 1) {
        await sleep(stepDelayMs);
        emit('touchmove', startSpread + ((endSpread - startSpread) * i) / steps, true);
      }
      await sleep(stepDelayMs);
      emit('touchend', endSpread, false);
      return { ok: true };
    },
    { targetSelector, centerX, centerY, startSpread, endSpread, steps, stepDelayMs },
  );
}

/**
 * Build the AST-denominator report summarizing exercised controls, per-view
 * breakdown, scenario outcomes (`PASS`/`FAIL`/`SKIP` + `real` vs `synthetic_probe`),
 * HTTP 4xx/5xx counts, skeleton flashes, and `forumsCountDelta`.
 */
export function buildAstDenominatorReport({
  astInventory,
  runtimeEventCoverage,
  trackerSnapshot,
  checks = [],
  runtimeCounts = {},
  meta = {},
}) {
  const totalAstControls = astInventory?.screens?.totalStaticControls ?? 0;
  const totalAstViews = astInventory?.screens?.perView?.length ?? 0;
  const totalTier2Screens = astInventory?.screens?.tier2BaseScreens ?? 0;

  const exercisedControls = trackerSnapshot?.exercisedControls ?? [];
  const visitedViews = new Set(trackerSnapshot?.visitedViews ?? []);
  const assertions = trackerSnapshot?.assertions ?? [];

  // Map interacted control signatures & testids to AST views honestly without inflating counts.
  const VIEW_PREFIX_MAP = {
    home: ['HomeView', 'ForumsHubView'],
    forums: ['ForumsHubView', 'HomeView'],
    forum: ['ForumView'],
    thread: ['ThreadView'],
    search: ['SearchView'],
    messages: ['MessagesView'],
    hottopic: ['HotTopicView'],
    bookmarks: ['BookmarksView'],
    history: ['HistoryView'],
    mine: ['MineView'],
    settings: ['SettingsView'],
    modhub: ['ModHubView'],
  };

  for (const c of checks) {
    const mapped = VIEW_PREFIX_MAP[String(c.suite || '').toLowerCase()];
    if (mapped) {
      for (const v of mapped) visitedViews.add(v);
    }
  }

  // Unique DOM targets triggered via the runtime event tracer also reflect exercised controls.
  const uniqueRuntimeTargets = runtimeEventCoverage?.totalUniqueTargets ?? null;
  const exercisedControlsCount = exercisedControls.length;
  const exercisedControlPct =
    totalAstControls > 0 ? Number(((exercisedControlsCount / totalAstControls) * 100).toFixed(2)) : 0;

  const perView = (astInventory?.screens?.perView ?? []).map((row) => {
    const viewName = row.view;
    const viewVisited = visitedViews.has(viewName);
    const matchedControls = exercisedControls.filter((sig) => {
      const lower = sig.toLowerCase();
      const base = viewName.replace(/View$/, '').toLowerCase();
      return lower.startsWith(`${base}:`) || lower.includes(`/${base}`) || lower.includes(base);
    });
    return {
      view: viewName,
      visited: viewVisited,
      astControls: row.controls ?? 0,
      exercisedControls: matchedControls.length,
      controlPct:
        row.controls > 0 ? Number(((matchedControls.length / row.controls) * 100).toFixed(1)) : 0,
      astOverlays: row.overlays ?? 0,
      astTabValues: row.tabValues ?? 0,
      estSingleLayer: row.estSingleLayer ?? 0,
    };
  });

  const scenarioMap = new Map();
  for (const id of ALL_SCENARIOS) {
    scenarioMap.set(id, {
      scenario: id,
      pass: 0,
      fail: 0,
      skip: 0,
      realCount: 0,
      syntheticProbeCount: 0,
      status: 'SKIP',
      sources: [],
    });
  }
  for (const a of assertions) {
    if (!scenarioMap.has(a.scenario)) {
      scenarioMap.set(a.scenario, {
        scenario: a.scenario,
        pass: 0,
        fail: 0,
        skip: 0,
        realCount: 0,
        syntheticProbeCount: 0,
        status: 'SKIP',
        sources: [],
      });
    }
    const row = scenarioMap.get(a.scenario);
    if (a.status === 'PASS') row.pass += 1;
    else if (a.status === 'FAIL') row.fail += 1;
    else row.skip += 1;
    if (a.source === 'real') row.realCount += 1;
    else row.syntheticProbeCount += 1;
    if (!row.sources.includes(a.source)) row.sources.push(a.source);
  }
  for (const row of scenarioMap.values()) {
    if (row.fail > 0) row.status = 'FAIL';
    else if (row.pass > 0) row.status = 'PASS';
    else row.status = 'SKIP';
  }

  const assertionTotals = {
    total: assertions.length,
    pass: assertions.filter((a) => a.status === 'PASS').length,
    fail: assertions.filter((a) => a.status === 'FAIL').length,
    skip: assertions.filter((a) => a.status === 'SKIP').length,
    real: assertions.filter((a) => a.source === 'real').length,
    synthetic_probe: assertions.filter((a) => a.source === 'synthetic_probe').length,
  };

  const summaryJson = {
    generatedAt: new Date().toISOString(),
    meta,
    legacyChecks: {
      total: checks.length,
      pass: checks.filter((c) => c.status === 'PASS').length,
      fail: checks.filter((c) => c.status === 'FAIL').length,
      skip: checks.filter((c) => c.status === 'SKIP').length,
    },
    scenarios: [...scenarioMap.values()],
    scenarioAssertions: assertionTotals,
    astDenominator: {
      totalAstControls,
      exercisedControlsCount,
      exercisedControlPct,
      exercisedControls,
      totalAstViews,
      visitedViewsCount: perView.filter((v) => v.visited).length,
      visitedViews: [...visitedViews].sort(),
      totalTier2BaseScreens: totalTier2Screens,
      realEventTypesFired: runtimeEventCoverage?.firedEventTypesCount ?? 0,
      realEventTypesTotal: runtimeEventCoverage?.distinctAstEventTypes ?? 0,
      eventTypeCoveragePct: runtimeEventCoverage?.typeCoveragePct ?? 0,
      uniqueRuntimeTargets,
      perView,
    },
    reliability: {
      http4xxCount: trackerSnapshot?.httpStats?.status4xx?.length ?? 0,
      http5xxCount: trackerSnapshot?.httpStats?.status5xx?.length ?? 0,
      http4xx: trackerSnapshot?.httpStats?.status4xx ?? [],
      http5xx: trackerSnapshot?.httpStats?.status5xx ?? [],
      totalApiRequests: trackerSnapshot?.httpStats?.totalApiRequests ?? 0,
      consoleErrorCount: runtimeCounts.consoleErrors ?? 0,
      pageErrorCount: runtimeCounts.pageErrors ?? 0,
      handlerErrorCount: runtimeCounts.handlerErrors ?? 0,
      blockedMutatingCount: runtimeCounts.blockedRequests ?? 0,
      skeletonFlashCount: trackerSnapshot?.skeletonFlashCount ?? 0,
      forumsCountDelta: trackerSnapshot?.forumsCountDelta ?? null,
      forumsDiff: trackerSnapshot?.forumsDiff ?? null,
    },
    scenarioMeta: trackerSnapshot?.scenarioMeta ?? {},
    assertions,
  };

  const lines = [
    '# Real-Account Usage Scenario & AST Denominator Report',
    '',
    `- Generated: ${summaryJson.generatedAt}`,
    `- Scenarios Requested: ${(meta.scenarios ?? []).join(', ') || 'none'}`,
    `- Legacy Suites Requested: ${(meta.suites ?? []).join(', ') || 'none'}`,
    `- Guard Active: ${meta.testGuardActive === true ? 'YES (read-only)' : String(meta.testGuardActive)}`,
    '',
    '## Key Denominator & Reliability Metrics',
    '',
    '| Metric | Value |',
    '| --- | --- |',
    `| AST Exercised Controls | ${exercisedControlsCount} / ${totalAstControls} (${exercisedControlPct}%) |`,
    `| AST Visited Views | ${summaryJson.astDenominator.visitedViewsCount} / ${totalAstViews} |`,
    `| Real DOM Event Types Fired | ${summaryJson.astDenominator.realEventTypesFired} / ${summaryJson.astDenominator.realEventTypesTotal} (${summaryJson.astDenominator.eventTypeCoveragePct}%) |`,
    `| Scenario Assertions | ${assertionTotals.pass} PASS / ${assertionTotals.fail} FAIL / ${assertionTotals.skip} SKIP (${assertionTotals.real} real, ${assertionTotals.synthetic_probe} synthetic_probe) |`,
    `| Legacy Smoke Checks | ${summaryJson.legacyChecks.pass} PASS / ${summaryJson.legacyChecks.fail} FAIL / ${summaryJson.legacyChecks.skip} SKIP |`,
    `| HTTP 4xx / 5xx | ${summaryJson.reliability.http4xxCount} / ${summaryJson.reliability.http5xxCount} (of ${summaryJson.reliability.totalApiRequests} local API responses) |`,
    `| Console / Page / Handler Errors | ${summaryJson.reliability.consoleErrorCount} / ${summaryJson.reliability.pageErrorCount} / ${summaryJson.reliability.handlerErrorCount} |`,
    `| Blocked Mutating Requests | ${summaryJson.reliability.blockedMutatingCount} |`,
    `| Cold-Restart Skeleton Flashes | ${summaryJson.reliability.skeletonFlashCount} |`,
    `| forumsCountDelta | ${summaryJson.reliability.forumsCountDelta === null ? 'N/A' : summaryJson.reliability.forumsCountDelta} |`,
    '',
    '## Scenario Matrix Summary',
    '',
    '| Scenario | Status | PASS | FAIL | SKIP | Real | Synthetic Probe | Sources |',
    '| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |',
  ];

  for (const s of summaryJson.scenarios) {
    lines.push(
      `| \`${s.scenario}\` | **${s.status}** | ${s.pass} | ${s.fail} | ${s.skip} | ${s.realCount} | ${s.syntheticProbeCount} | ${s.sources.join(', ') || 'none'} |`,
    );
  }

  lines.push('', '## Detailed Scenario Assertions', '', '| Scenario | Check | Status | Source | Detail |', '| --- | --- | --- | --- | --- |');
  for (const a of assertions) {
    const cleanDetail = a.detail.replace(/\|/g, '\\|').replace(/\n/g, ' ');
    lines.push(`| \`${a.scenario}\` | \`${a.id}\` | **${a.status}** | \`${a.source}\` | ${cleanDetail} |`);
  }

  lines.push('', '## AST Per-View Coverage Breakdown', '', '| View | Visited | Exercised Controls | AST Controls | Control % | Overlays | Tab Values |', '| --- | --- | ---: | ---: | ---: | ---: | ---: |');
  for (const v of perView) {
    lines.push(
      `| \`${v.view}\` | ${v.visited ? 'YES' : 'no'} | ${v.exercisedControls} | ${v.astControls} | ${v.controlPct}% | ${v.astOverlays} | ${v.astTabValues} |`,
    );
  }

  if (summaryJson.reliability.http5xx.length > 0) {
    lines.push('', '## HTTP 5xx Responses', '');
    for (const r of summaryJson.reliability.http5xx) {
      lines.push(`- \`${r.status} ${r.method} ${r.url}\``);
    }
  }

  lines.push('');
  return { summaryJson, reportMarkdown: lines.join('\n') };
}

/**
 * Pure non-network self-checks for helper functions, CLI parsing, safety guards,
 * and AST denominator report generation.
 */
export function runPureSelfChecks() {
  const results = [];
  const check = (name, fn) => {
    fn();
    results.push(`PASS ${name}`);
  };

  check('parseScenariosFlag defaults to all 5', () => {
    assert.deepEqual(parseScenariosFlag(undefined), ALL_SCENARIOS);
    assert.deepEqual(parseScenariosFlag('all'), ALL_SCENARIOS);
    assert.deepEqual(parseScenariosFlag('none'), []);
    assert.deepEqual(
      parseScenariosFlag('unfollowed_forum_matrix, sign_bar_and_dossier'),
      ['unfollowed_forum_matrix', 'sign_bar_and_dossier'],
    );
    assert.throws(() => parseScenariosFlag('nonexistent_scenario'), /Unknown scenario ID/);
  });

  check('computeForumsDiff detects pollution, flip, and fid=0', () => {
    const base = [{ fid: 100, fname: '吧A', is_followed: true }];
    const clean = computeForumsDiff(base, [{ fid: 100, fname: '吧A', is_followed: true }], ['摄影']);
    assert.equal(clean.clean, true);
    assert.equal(clean.delta, 0);

    const polluted = computeForumsDiff(
      base,
      [
        { fid: 100, fname: '吧A', is_followed: true },
        { fid: 999, fname: '摄影', is_followed: true },
        { fid: 0, fname: '摄影', is_followed: false },
      ],
      ['摄影'],
    );
    assert.equal(polluted.clean, false);
    assert.equal(polluted.delta, 2);
    assert.equal(polluted.visitedPolluted.length, 2);
    assert.equal(polluted.fidZeroEntries.length, 1);
  });

  check('parseTranslateMatrix handles 2d, 3d, and none', () => {
    assert.deepEqual(parseTranslateMatrix('none'), { tx: 0, ty: 0, scaleX: 1, scaleY: 1 });
    assert.deepEqual(parseTranslateMatrix('matrix(1.5, 0, 0, 1.5, -120, 42)'), {
      tx: -120,
      ty: 42,
      scaleX: 1.5,
      scaleY: 1.5,
    });
    const m3 = parseTranslateMatrix('matrix3d(1,0,0,0,0,1,0,0,0,0,1,0,-95,18,0,1)');
    assert.equal(m3.tx, -95);
    assert.equal(m3.ty, 18);
  });

  check('hasMojibake catches replacement chars', () => {
    assert.equal(hasMojibake('打开摄影吧'), false);
    assert.equal(hasMojibake('打开\uFFFD\uFFFD吧'), true);
    assert.equal(hasMojibake('æ‘„å½±'), true);
  });

  check('buildSyntheticImageDataUrl produces tall SVG data URL', () => {
    const url = buildSyntheticImageDataUrl({ width: 400, height: 1600, label: 'LONG' });
    assert.ok(url.startsWith('data:image/svg+xml;charset=utf-8,'));
    const decoded = decodeURIComponent(url.slice('data:image/svg+xml;charset=utf-8,'.length));
    assert.ok(decoded.includes('width="400" height="1600"'));
    assert.ok(decoded.includes('LONG #8'));
  });

  check('DEFAULT_ALLOWED_MUTATING_API_RE allows only read-only bootstrap + links/resolve', () => {
    assert.equal(DEFAULT_ALLOWED_MUTATING_API_RE.test('/api/links/resolve'), true);
    assert.equal(DEFAULT_ALLOWED_MUTATING_API_RE.test('/api/auth/ws-ticket'), true);
    assert.equal(DEFAULT_ALLOWED_MUTATING_API_RE.test('/api/accounts/qr/start'), true);
    assert.equal(DEFAULT_ALLOWED_MUTATING_API_RE.test('/api/sign/all'), false);
    assert.equal(DEFAULT_ALLOWED_MUTATING_API_RE.test('/api/forums/bind'), false);
    assert.equal(DEFAULT_ALLOWED_MUTATING_API_RE.test('/api/threads/123/reply'), false);
  });

  check('buildAstDenominatorReport produces valid summaryJson and markdown', () => {
    const tracker = createScenarioTracker({ apiBase: 'http://127.0.0.1:9999' });
    tracker.recordAssertion({
      scenario: 'unfollowed_forum_matrix',
      id: 'sort_reply',
      status: 'PASS',
      source: 'real',
      view: 'ForumView',
      controls: ['forum:forum-sort-reply'],
      detail: 'threads=20',
    });
    tracker.setForumsDiff(computeForumsDiff([], [], []));
    const { summaryJson, reportMarkdown } = buildAstDenominatorReport({
      astInventory: {
        screens: {
          totalStaticControls: 100,
          tier2BaseScreens: 20,
          perView: [{ view: 'ForumView', controls: 25, overlays: 2, tabValues: 4, estSingleLayer: 8 }],
        },
      },
      runtimeEventCoverage: { firedEventTypesCount: 5, distinctAstEventTypes: 10, typeCoveragePct: '50.0' },
      trackerSnapshot: tracker.snapshot(),
      checks: [{ suite: 'home', status: 'PASS' }],
      runtimeCounts: { consoleErrors: 0, pageErrors: 0, handlerErrors: 0, blockedRequests: 1 },
      meta: { scenarios: ALL_SCENARIOS, suites: ['home'], testGuardActive: true },
    });
    assert.equal(summaryJson.astDenominator.exercisedControlsCount, 1);
    assert.equal(summaryJson.astDenominator.exercisedControlPct, 1);
    assert.equal(summaryJson.scenarioAssertions.pass, 1);
    assert.equal(summaryJson.reliability.forumsCountDelta, 0);
    assert.ok(reportMarkdown.includes('unfollowed_forum_matrix'));
    assert.ok(reportMarkdown.includes('ForumView'));
  });

  return results;
}
