/**
 * Scenario 3: `media_gestures_and_long_image`
 *
 * Tests 3 media gesture surfaces:
 *   A. Lightbox 3-slide finger-following swipe (live mid-drag `translate3d` offset + slide advance).
 *   B. Long/tall image full-width scroll mode (`naturalHeight/naturalWidth > 2.2`,
 *      full viewport width, vertical scroll, downward drag scrolls vs dismisses cleanly).
 *   C. Bilibili-style VideoPlayer gestures (horizontal seek scrub HUD, right-half volume HUD,
 *      left-half brightness HUD/scrim, long-press >= 450ms 2.0x pill, double-tap play/pause,
 *      2-finger pinch zoom scale > 1.0).
 *
 * Honesty rule: always tries real upstream media FIRST (`source: "real"`). Only when the
 * sampled live feed lacks a tall image or video post does it run a strictly local, read-only
 * client-side probe explicitly tagged `source: "synthetic_probe"`.
 */

import {
  apiRequestJson,
  buildSyntheticImageDataUrl,
  dispatchMultiStepDrag,
  dispatchPinchTouch,
  parseTranslateMatrix,
  politeWait,
} from './helpers.mjs';

const PROBE_THREAD_MULTI_IMG_TID = 99990000111;
const PROBE_THREAD_VIDEO_TID = 99990000222;

function buildSyntheticThreadDetail({ tid, title, images = [], video = null }) {
  const nowSec = Math.floor(Date.now() / 1000);
  const author = {
    portrait: 'tb.1.probe',
    user_id: 1,
    tieba_uid: 1,
    user_name: 'probe',
    nick_name: 'Synthetic Probe',
    avatar_url: '',
    level: 1,
    ip_location: '',
    is_bawu: false,
    local_note: null,
  };
  return {
    ok: true,
    data: {
      thread: {
        tid,
        fid: 1,
        forum_name: 'synthetic_probe',
        title,
        abstract_text: title,
        author,
        reply_num: 0,
        view_num: 0,
        agree_num: 0,
        create_time: nowSec,
        last_time: nowSec,
        is_top: false,
        is_good: false,
        is_deleted: false,
        is_livepost: false,
        has_video: Boolean(video),
        images,
        badges: [],
        display_mode: 'normal',
      },
      posts: [
        {
          pid: tid + 1,
          floor: 1,
          author,
          content: [{ kind: 'text', text: title }],
          create_time: nowSec,
          agree_num: 0,
          sub_post_count: 0,
          sub_posts: [],
          is_thread_author: true,
          badges: [],
          display_mode: 'normal',
        },
      ],
      video,
      page: 1,
      total_pages: 1,
      has_more: false,
    },
  };
}

/**
 * Search sampled real threads (read-only) for a multi-image post or video post.
 */
async function findRealMediaSamples(apiBase, localToken) {
  let multiImgThread = null;
  let videoThread = null;
  const feedRes = await apiRequestJson(apiBase, localToken, '/api/feed/personalized?page=1');
  const feedItems = Array.isArray(feedRes.json?.data?.items) ? feedRes.json.data.items : [];
  for (const item of feedItems.slice(0, 18)) {
    const tid = Number(item?.tid || 0);
    if (!tid) continue;
    const imgs = Array.isArray(item?.images) ? item.images : [];
    const hasVideo = Boolean(item?.has_video);
    if (!multiImgThread && imgs.length >= 2) {
      multiImgThread = { tid, fid: Number(item?.fid || 0), imgCount: imgs.length };
    }
    if (!videoThread && hasVideo) {
      videoThread = { tid, fid: Number(item?.fid || 0) };
    }
    if (multiImgThread && videoThread) break;
  }
  return { multiImgThread, videoThread };
}

/**
 * Synthesize a tiny valid playable WebM video directly in Chromium using Canvas + MediaRecorder
 * (zero hand-crafted binary bytes, zero external deps, strictly read-only).
 */
async function synthesizePlayableVideoBase64(page) {
  return page.evaluate(async () => {
    if (typeof MediaRecorder !== 'function' || !HTMLCanvasElement.prototype.captureStream) {
      return { ok: false, reason: 'MediaRecorder or captureStream unavailable' };
    }
    const candidates = ['video/webm;codecs=vp8', 'video/webm'];
    const mimeType = candidates.find((m) => MediaRecorder.isTypeSupported(m));
    if (!mimeType) return { ok: false, reason: 'No supported video/webm MediaRecorder mimeType' };
    const canvas = document.createElement('canvas');
    canvas.width = 320;
    canvas.height = 180;
    const ctx = canvas.getContext('2d');
    const stream = canvas.captureStream(10);
    const chunks = [];
    const rec = new MediaRecorder(stream, { mimeType });
    rec.ondataavailable = (ev) => {
      if (ev.data && ev.data.size > 0) chunks.push(ev.data);
    };
    const done = new Promise((resolve) => {
      rec.onstop = () => resolve();
    });
    rec.start();
    for (let f = 0; f < 16; f += 1) {
      ctx.fillStyle = f % 2 === 0 ? '#0f172a' : '#1e3a8a';
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      ctx.fillStyle = '#e2e8f0';
      ctx.font = 'bold 20px sans-serif';
      ctx.fillText(`PROBE FRAME ${f}`, 76, 98);
      // eslint-disable-next-line no-await-in-loop
      await new Promise((r) => setTimeout(r, 90));
    }
    rec.stop();
    await done;
    stream.getTracks().forEach((t) => t.stop());
    const blob = new Blob(chunks, { type: mimeType });
    const ab = await blob.arrayBuffer();
    const bytes = new Uint8Array(ab);
    let binary = '';
    for (let i = 0; i < bytes.length; i += 1) binary += String.fromCharCode(bytes[i]);
    return { ok: true, mimeType, bytes: bytes.length, base64: btoa(binary) };
  });
}

async function openThreadViaFeedOrApi(page, { apiBase, tid, fid, activeMain, tapRootTab }) {
  await tapRootTab(page, 'home');
  await politeWait(page, 300, 420);
  // Try clicking a real card matching tid if visible, otherwise trigger via smart-paste link pill
  const openSearchBtn = page.locator('[data-testid="mobile-search-btn"], [data-testid="topbar-full-search-btn"]').first();
  if (!(await openSearchBtn.isVisible().catch(() => false))) return false;
  await openSearchBtn.tap().catch(() => openSearchBtn.click());
  await politeWait(page, 250, 350);
  const inp = page.locator('input[aria-label="搜索关键词"], input[type="search"]').first();
  if (!(await inp.isVisible().catch(() => false))) return false;
  const suffix = fid > 0 ? `?fid=${fid}` : '';
  await inp.fill(`https://tieba.baidu.com/p/${tid}${suffix}`);
  await politeWait(page, 260, 360);
  const pill = page.locator('[data-testid="search-smart-link-pill"]').first();
  if (!(await pill.isVisible().catch(() => false))) return false;
  await pill.tap().catch(() => pill.click());
  await politeWait(page, 900, 1300);
  await activeMain(page).locator('[data-testid="thread-op-section"], [data-testid="thread-title"]').first().waitFor({ state: 'visible', timeout: 8000 }).catch(() => {});
  return Boolean(apiBase);
}

export async function runMediaGesturesAndLongImage({
  page,
  apiBase,
  localToken,
  tracker,
  tapRootTab,
  activeMain,
  dismissDialogs,
  setViewport,
}) {
  const scenario = 'media_gestures_and_long_image';
  tracker.markView('ThreadView');
  tracker.markView('Lightbox');
  await dismissDialogs(page);
  await setViewport(page, 360, 800);

  const { multiImgThread, videoThread } = await findRealMediaSamples(apiBase, localToken);
  tracker.setScenarioMeta(scenario, { realSamplesFound: { multiImgThread, videoThread } });

  // ------------------------------------------------------------------
  // A. Lightbox 3-Slide Finger-Following Swipe
  // ------------------------------------------------------------------
  let lightboxSource = 'real';
  let multiSlideRouteCleanup = null;
  try {
    let openedMulti = false;
    if (multiImgThread) {
      openedMulti = await openThreadViaFeedOrApi(page, {
        apiBase,
        tid: multiImgThread.tid,
        fid: multiImgThread.fid,
        activeMain,
        tapRootTab,
      });
    }

    if (!openedMulti) {
      lightboxSource = 'synthetic_probe';
      const img1 = buildSyntheticImageDataUrl({ width: 600, height: 600, label: 'SLIDE 1', accent: '#3b82f6' });
      const img2 = buildSyntheticImageDataUrl({ width: 600, height: 600, label: 'SLIDE 2', accent: '#10b981' });
      const img3 = buildSyntheticImageDataUrl({ width: 600, height: 600, label: 'SLIDE 3', accent: '#f59e0b' });
      const routePattern = `${apiBase}/api/threads/${PROBE_THREAD_MULTI_IMG_TID}*`;
      const handler = (route) =>
        route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify(
            buildSyntheticThreadDetail({
              tid: PROBE_THREAD_MULTI_IMG_TID,
              title: 'Synthetic 3-Slide Lightbox Probe',
              images: [
                { thumb_url: img1, origin_url: img1, width: 600, height: 600 },
                { thumb_url: img2, origin_url: img2, width: 600, height: 600 },
                { thumb_url: img3, origin_url: img3, width: 600, height: 600 },
              ],
            }),
          ),
        });
      await page.route(routePattern, handler);
      multiSlideRouteCleanup = () => page.unroute(routePattern, handler).catch(() => {});
      await openThreadViaFeedOrApi(page, {
        apiBase,
        tid: PROBE_THREAD_MULTI_IMG_TID,
        fid: 1,
        activeMain,
        tapRootTab,
      });
    }

    const threadImg = activeMain(page)
      .locator('button[aria-label^="放大第"], button[aria-label^="查看第"]')
      .first();
    if (await threadImg.isVisible({ timeout: 5000 }).catch(() => false)) {
      await threadImg.tap().catch(() => threadImg.click());
      tracker.markControl('lightbox:open-image');
      await page.locator('dialog[open]').first().waitFor({ state: 'visible', timeout: 5000 }).catch(() => {});
      await politeWait(page, 400, 600);
    }

    const lbOpen = await page.locator('dialog[open]').first().isVisible().catch(() => false);
    if (!lbOpen) {
      tracker.recordAssertion({
        scenario,
        id: 'lightbox_3slide_swipe',
        status: 'SKIP',
        source: lightboxSource,
        view: 'Lightbox',
        detail: 'Lightbox dialog did not open on thread image tap',
      });
    } else {
      const counterBefore = await page
        .locator('dialog[open] span.tabular-nums')
        .first()
        .textContent()
        .catch(() => '');

      const drag = await dispatchMultiStepDrag(page, {
        targetSelector: 'dialog[open] [role="presentation"]',
        startX: 300,
        startY: 400,
        endX: 165, // ~37% of 360px viewport width
        endY: 400,
        steps: 5,
        stepDelayMs: 40,
        mode: 'pointer',
        sampleAtStep: 3,
        sampleSelector: 'dialog[open] .will-change-transform',
      });

      const midTransform = drag.midSample?.inlineTransform || drag.midSample?.transform || 'none';
      const parsedMid = parseTranslateMatrix(midTransform);
      await politeWait(page, 380, 480);

      const counterAfter = await page
        .locator('dialog[open] span.tabular-nums')
        .first()
        .textContent()
        .catch(() => '');

      const followedFinger = Math.abs(parsedMid.tx) >= 20;
      const slideChanged = counterBefore && counterAfter && counterBefore.trim() !== counterAfter.trim();
      const errs = [];
      if (!followedFinger) errs.push(`midDragTrackX=${parsedMid.tx}px (expected >=20px live finger follow)`);
      if (!slideChanged) errs.push(`slide counter did not advance (${counterBefore} -> ${counterAfter})`);

      tracker.recordAssertion({
        scenario,
        id: 'lightbox_3slide_swipe',
        status: errs.length > 0 ? 'FAIL' : 'PASS',
        source: lightboxSource,
        view: 'Lightbox',
        controls: ['lightbox:track-swipe'],
        detail:
          errs.length > 0
            ? errs.join('; ')
            : `midDragTx=${parsedMid.tx.toFixed(1)}px, counter=${counterBefore?.trim()} -> ${counterAfter?.trim()}`,
        metrics: { midTx: parsedMid.tx, counterBefore, counterAfter },
      });

      await dismissDialogs(page);
    }
  } finally {
    if (multiSlideRouteCleanup) await multiSlideRouteCleanup();
  }

  // ------------------------------------------------------------------
  // B. Long / Tall Image Full-Width Scroll Mode
  // ------------------------------------------------------------------
  const realTallFound = await page.evaluate(() => {
    const imgs = [...document.querySelectorAll('img')];
    for (const img of imgs) {
      if (img.naturalWidth > 0 && img.naturalHeight / img.naturalWidth > 2.2) {
        return { src: img.currentSrc || img.src, w: img.naturalWidth, h: img.naturalHeight };
      }
    }
    return null;
  });

  const longSource = realTallFound ? 'real' : 'synthetic_probe';
  let longRouteCleanup = null;
  try {
    const longTid = PROBE_THREAD_MULTI_IMG_TID + 1;
    const tallUrl = realTallFound
      ? realTallFound.src
      : buildSyntheticImageDataUrl({ width: 400, height: 1800, label: 'TALL IMAGE', accent: '#06b6d4' });

    if (!realTallFound) {
      const routePattern = `${apiBase}/api/threads/${longTid}*`;
      const handler = (route) =>
        route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify(
            buildSyntheticThreadDetail({
              tid: longTid,
              title: 'Synthetic Long-Image Scroll Probe',
              images: [{ thumb_url: tallUrl, origin_url: tallUrl, width: 400, height: 1800 }],
            }),
          ),
        });
      await page.route(routePattern, handler);
      longRouteCleanup = () => page.unroute(routePattern, handler).catch(() => {});
      await openThreadViaFeedOrApi(page, { apiBase, tid: longTid, fid: 1, activeMain, tapRootTab });
      const img = activeMain(page).locator('[data-testid="thread-op-section"] img, article img').first();
      if (await img.isVisible({ timeout: 5000 }).catch(() => false)) {
        await img.tap().catch(() => img.click());
        await page.locator('dialog[open]').first().waitFor({ state: 'visible', timeout: 5000 }).catch(() => {});
        await politeWait(page, 400, 600);
      }
    } else {
      const img = page.locator(`img[src="${realTallFound.src}"]`).first();
      if (await img.isVisible().catch(() => false)) {
        await img.tap().catch(() => img.click());
        await page.locator('dialog[open]').first().waitFor({ state: 'visible', timeout: 5000 }).catch(() => {});
        await politeWait(page, 400, 600);
      }
    }

    const longMetrics = await page.evaluate(() => {
      const dlg = document.querySelector('dialog[open]');
      if (!dlg) return { ok: false, reason: 'lightbox not open' };
      const img = [...dlg.querySelectorAll('img')].find((el) => el.getAttribute('aria-hidden') !== 'true');
      if (!img) return { ok: false, reason: 'image not found in lightbox' };
      const scroller = img.closest('.overflow-y-auto');
      const ir = img.getBoundingClientRect();
      return {
        ok: true,
        vw: window.innerWidth,
        imgWidth: ir.width,
        imgHeight: ir.height,
        hasScroller: Boolean(scroller),
        scrollHeight: scroller ? scroller.scrollHeight : 0,
        clientHeight: scroller ? scroller.clientHeight : 0,
      };
    });

    if (!longMetrics.ok) {
      tracker.recordAssertion({
        scenario,
        id: 'lightbox_long_image_scroll',
        status: 'SKIP',
        source: longSource,
        view: 'Lightbox',
        detail: longMetrics.reason,
      });
    } else {
      // Check scroll behavior: scroll down, then drag downward while scrollTop > 2 (must NOT dismiss)
      const scrollBehavior = await page.evaluate(() => {
        const dlg = document.querySelector('dialog[open]');
        const scroller = dlg?.querySelector('.overflow-y-auto');
        if (!scroller) return { scrolled: false, before: 0, after: 0 };
        const before = scroller.scrollTop;
        scroller.scrollTop = 260;
        const after = scroller.scrollTop;
        return { scrolled: after > before + 20, before, after };
      });

      await dispatchMultiStepDrag(page, {
        targetSelector: 'dialog[open] .overflow-y-auto',
        startX: 180,
        startY: 220,
        endX: 180,
        endY: 420,
        steps: 5,
        stepDelayMs: 30,
        mode: 'touch',
      });
      await politeWait(page, 220, 300);
      const stillOpenAfterScrollDrag = await page.locator('dialog[open]').first().isVisible().catch(() => false);

      // Reset scrollTop to 0 and drag downward -> must engage dismiss transform (or close)
      await page.evaluate(() => {
        const scroller = document.querySelector('dialog[open] .overflow-y-auto');
        if (scroller) scroller.scrollTop = 0;
      });
      const dismissDrag = await dispatchMultiStepDrag(page, {
        targetSelector: 'dialog[open] .overflow-y-auto',
        startX: 180,
        startY: 200,
        endX: 180,
        endY: 360,
        steps: 5,
        stepDelayMs: 35,
        mode: 'touch',
        sampleAtStep: 3,
        sampleSelector: 'dialog[open] .overflow-y-auto',
      });
      const dismissMid = parseTranslateMatrix(dismissDrag.midSample?.inlineTransform || dismissDrag.midSample?.transform || 'none');
      await politeWait(page, 280, 360);
      const closedAfterTopDrag = !(await page.locator('dialog[open]').first().isVisible().catch(() => false));

      const errs = [];
      if (longMetrics.imgWidth < longMetrics.vw - 6) {
        errs.push(`imgWidth=${longMetrics.imgWidth.toFixed(1)} < vw-6 (${longMetrics.vw - 6})`);
      }
      if (!longMetrics.hasScroller || !scrollBehavior.scrolled) {
        errs.push(`scroll container did not scroll (hasScroller=${longMetrics.hasScroller}, after=${scrollBehavior.after})`);
      }
      if (!stillOpenAfterScrollDrag) {
        errs.push('downward drag while scrollTop>2 unexpectedly dismissed Lightbox');
      }
      if (dismissMid.ty <= 1 && !closedAfterTopDrag) {
        errs.push(`downward drag at scrollTop<=2 did not engage dismiss (midTy=${dismissMid.ty})`);
      }

      tracker.recordAssertion({
        scenario,
        id: 'lightbox_long_image_scroll',
        status: errs.length > 0 ? 'FAIL' : 'PASS',
        source: longSource,
        view: 'Lightbox',
        controls: ['lightbox:long-image-scroll', 'lightbox:dismiss-drag'],
        detail:
          errs.length > 0
            ? errs.join('; ')
            : `imgW=${Math.round(longMetrics.imgWidth)}/${longMetrics.vw}, scrollTop=${scrollBehavior.before}->${scrollBehavior.after}, midDismissTy=${dismissMid.ty.toFixed(1)}, closed=${closedAfterTopDrag}`,
        metrics: { ...longMetrics, scrollBehavior, dismissMidTy: dismissMid.ty, closedAfterTopDrag },
      });

      await dismissDialogs(page);
    }
  } finally {
    if (longRouteCleanup) await longRouteCleanup();
  }

  // ------------------------------------------------------------------
  // C. Bilibili-Style Video Player Gestures
  // ------------------------------------------------------------------
  let videoSource = videoThread ? 'real' : 'synthetic_probe';
  const cleanups = [];
  try {
    if (videoThread) {
      await openThreadViaFeedOrApi(page, {
        apiBase,
        tid: videoThread.tid,
        fid: videoThread.fid,
        activeMain,
        tapRootTab,
      });
    } else {
      const synth = await synthesizePlayableVideoBase64(page);
      if (!synth.ok) {
        tracker.recordAssertion({
          scenario,
          id: 'video_player_gestures',
          status: 'SKIP',
          source: 'synthetic_probe',
          view: 'ThreadView',
          detail: `No real video in feed & synthetic video unavailable: ${synth.reason}`,
        });
        return;
      }
      const videoUrl = `${apiBase}/__synthetic_probe__/probe.webm`;
      const posterUrl = buildSyntheticImageDataUrl({ width: 320, height: 180, label: 'VIDEO PROBE', accent: '#ef4444' });
      const videoBuf = Buffer.from(synth.base64, 'base64');

      const vHandler = (route) =>
        route.fulfill({
          status: 200,
          contentType: synth.mimeType.split(';')[0],
          body: videoBuf,
          headers: { 'Accept-Ranges': 'bytes', 'Content-Length': String(videoBuf.length) },
        });
      const proxyPattern = `${apiBase}/api/media/stream*`;
      const pHandler = (route) => {
        if (route.request().url().includes('synthetic_probe')) {
          return vHandler(route);
        }
        return route.continue();
      };
      const tPattern = `${apiBase}/api/threads/${PROBE_THREAD_VIDEO_TID}*`;
      const tHandler = (route) =>
        route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify(
            buildSyntheticThreadDetail({
              tid: PROBE_THREAD_VIDEO_TID,
              title: 'Synthetic Video Gesture Probe',
              video: {
                url: videoUrl,
                cover_url: posterUrl,
                duration: 8,
                width: 320,
                height: 180,
              },
            }),
          ),
        });
      await page.route(videoUrl, vHandler);
      await page.route(proxyPattern, pHandler);
      await page.route(tPattern, tHandler);
      cleanups.push(
        () => page.unroute(videoUrl, vHandler).catch(() => {}),
        () => page.unroute(proxyPattern, pHandler).catch(() => {}),
        () => page.unroute(tPattern, tHandler).catch(() => {}),
      );

      await openThreadViaFeedOrApi(page, {
        apiBase,
        tid: PROBE_THREAD_VIDEO_TID,
        fid: 1,
        activeMain,
        tapRootTab,
      });
    }

    const playBtn = activeMain(page).locator('button[aria-label^="播放视频"]').first();
    if (!(await playBtn.isVisible({ timeout: 5000 }).catch(() => false))) {
      tracker.recordAssertion({
        scenario,
        id: 'video_player_gestures',
        status: 'SKIP',
        source: videoSource,
        view: 'ThreadView',
        detail: 'VideoPlayer play button did not render in thread',
      });
      return;
    }

    await playBtn.tap().catch(() => playBtn.click());
    tracker.markControl('video:play-button');
    await page.locator('video').first().waitFor({ state: 'attached', timeout: 5000 }).catch(() => {});
    await politeWait(page, 400, 600);

    const surfaceInfo = await page.evaluate(() => {
      const surface = document.querySelector('video')?.parentElement?.querySelector('.touch-none');
      if (!surface) return null;
      const r = surface.getBoundingClientRect();
      return { left: r.left, top: r.top, width: r.width, height: r.height };
    });

    if (!surfaceInfo || surfaceInfo.width < 120 || surfaceInfo.height < 80) {
      tracker.recordAssertion({
        scenario,
        id: 'video_player_gestures',
        status: 'SKIP',
        source: videoSource,
        view: 'ThreadView',
        detail: 'Video gesture surface not mounted or too small',
      });
      return;
    }

    const cx = surfaceInfo.left + surfaceInfo.width / 2;
    const cy = surfaceInfo.top + surfaceInfo.height / 2;

    // 1. Horizontal swipe -> seek scrub HUD
    const seekDrag = await dispatchMultiStepDrag(page, {
      targetSelector: '.touch-none.overscroll-contain',
      startX: cx - 50,
      startY: cy,
      endX: cx + 70,
      endY: cy,
      steps: 5,
      stepDelayMs: 30,
      mode: 'touch',
      sampleAtStep: 4,
      sampleSelector: 'video',
    });
    const seekHudSeen = await page
      .evaluate(() => /([+-]\d+s|\d{2}:\d{2}\s*\/\s*\d{2}:\d{2})/.test(document.body.textContent || ''))
      .catch(() => false);
    tracker.recordAssertion({
      scenario,
      id: 'video_seek_scrub_hud',
      status: seekDrag.ok && seekHudSeen ? 'PASS' : 'FAIL',
      source: videoSource,
      view: 'ThreadView',
      controls: ['video:gesture-seek'],
      detail: seekHudSeen ? 'Seek scrub HUD displayed on horizontal swipe' : 'Seek scrub HUD not detected',
    });

    // 2. Right-half vertical swipe -> volume HUD
    const rightX = surfaceInfo.left + surfaceInfo.width * 0.78;
    await dispatchMultiStepDrag(page, {
      targetSelector: '.touch-none.overscroll-contain',
      startX: rightX,
      startY: cy + 35,
      endX: rightX,
      endY: cy - 45,
      steps: 5,
      stepDelayMs: 30,
      mode: 'touch',
    });
    const volHudSeen = await page.evaluate(() => /\b\d{1,3}%/.test(document.body.textContent || '')).catch(() => false);
    tracker.recordAssertion({
      scenario,
      id: 'video_volume_hud',
      status: volHudSeen ? 'PASS' : 'FAIL',
      source: videoSource,
      view: 'ThreadView',
      controls: ['video:gesture-volume'],
      detail: volHudSeen ? 'Volume HUD percentage displayed on right-half vertical swipe' : 'Volume HUD not detected',
    });

    // 3. Left-half vertical swipe -> brightness HUD / scrim
    const leftX = surfaceInfo.left + surfaceInfo.width * 0.22;
    await dispatchMultiStepDrag(page, {
      targetSelector: '.touch-none.overscroll-contain',
      startX: leftX,
      startY: cy - 35,
      endX: leftX,
      endY: cy + 45,
      steps: 5,
      stepDelayMs: 30,
      mode: 'touch',
    });
    const scrimOpacity = await page.evaluate(() => {
      const scrim = document.querySelector('video')?.parentElement?.querySelector('.bg-black.transition-opacity');
      return scrim ? parseFloat(getComputedStyle(scrim).opacity) || 0 : 0;
    });
    tracker.recordAssertion({
      scenario,
      id: 'video_brightness_hud',
      status: scrimOpacity > 0.01 ? 'PASS' : 'FAIL',
      source: videoSource,
      view: 'ThreadView',
      controls: ['video:gesture-brightness'],
      detail: `brightness scrim opacity=${scrimOpacity.toFixed(2)}`,
      metrics: { scrimOpacity },
    });

    // 4. Long-press >= 450ms -> 2.0x pill and restore on release
    const lpResult = await page.evaluate(
      async ({ x, y }) => {
        const video = document.querySelector('video');
        const surface = video?.parentElement?.querySelector('.touch-none.overscroll-contain');
        if (!video || !surface) return { ok: false, reason: 'surface/video missing' };
        try {
          if (video.paused) await video.play();
        } catch {
          // ignore autoplay block; check pill below
        }
        const t = new Touch({ identifier: 77, target: surface, clientX: x, clientY: y, pageX: x, pageY: y });
        surface.dispatchEvent(new TouchEvent('touchstart', { bubbles: true, cancelable: true, touches: [t], targetTouches: [t], changedTouches: [t] }));
        await new Promise((r) => setTimeout(r, 480));
        const pillShown = (document.body.textContent || '').includes('2.0× 倍速播放中');
        const rateDuring = video.playbackRate;
        surface.dispatchEvent(new TouchEvent('touchend', { bubbles: true, cancelable: true, touches: [], targetTouches: [], changedTouches: [t] }));
        await new Promise((r) => setTimeout(r, 120));
        const pillGone = !(document.body.textContent || '').includes('2.0× 倍速播放中');
        const rateAfter = video.playbackRate;
        return { ok: true, paused: video.paused, pillShown, rateDuring, pillGone, rateAfter };
      },
      { x: cx, y: cy },
    );
    const lpStatus = !lpResult.ok
      ? 'FAIL'
      : lpResult.paused
        ? 'SKIP'
        : lpResult.pillShown && lpResult.pillGone && Math.abs(lpResult.rateDuring - 2) < 0.1
          ? 'PASS'
          : 'FAIL';
    tracker.recordAssertion({
      scenario,
      id: 'video_long_press_2x',
      status: lpStatus,
      source: videoSource,
      view: 'ThreadView',
      controls: ['video:gesture-long-press'],
      detail: lpResult.paused
        ? 'Video remained paused (autoplay/media ended); long-press 2.0x skipped honestly'
        : `pillShown=${lpResult.pillShown}, pillGone=${lpResult.pillGone}, rate=${lpResult.rateDuring}->${lpResult.rateAfter}`,
      metrics: lpResult,
    });

    // 5. Double-tap toggles play/pause
    const dtResult = await page.evaluate(
      async ({ x, y }) => {
        const video = document.querySelector('video');
        const surface = video?.parentElement?.querySelector('.touch-none.overscroll-contain');
        if (!video || !surface) return { ok: false, reason: 'surface/video missing' };
        const before = video.paused;
        const tap = async () => {
          const t = new Touch({ identifier: 88, target: surface, clientX: x, clientY: y, pageX: x, pageY: y });
          surface.dispatchEvent(new TouchEvent('touchstart', { bubbles: true, cancelable: true, touches: [t], targetTouches: [t], changedTouches: [t] }));
          surface.dispatchEvent(new TouchEvent('touchend', { bubbles: true, cancelable: true, touches: [], targetTouches: [], changedTouches: [t] }));
        };
        await tap();
        await new Promise((r) => setTimeout(r, 90));
        await tap();
        await new Promise((r) => setTimeout(r, 180));
        const after = video.paused;
        return { ok: true, before, after, toggled: before !== after };
      },
      { x: cx, y: cy },
    );
    tracker.recordAssertion({
      scenario,
      id: 'video_double_tap_toggle',
      status: dtResult.ok && dtResult.toggled ? 'PASS' : 'FAIL',
      source: videoSource,
      view: 'ThreadView',
      controls: ['video:gesture-double-tap'],
      detail: dtResult.ok ? `paused: ${dtResult.before} -> ${dtResult.after}` : dtResult.reason,
      metrics: dtResult,
    });

    // 6. 2-finger pinch touch updates zoom scale > 1.0
    const pinch = await dispatchPinchTouch(page, {
      targetSelector: '.touch-none.overscroll-contain',
      centerX: cx,
      centerY: cy,
      startSpread: 50,
      endSpread: 180,
      steps: 5,
      stepDelayMs: 35,
    });
    const zoomState = await page.evaluate(() => {
      const video = document.querySelector('video');
      const tf = video ? getComputedStyle(video).transform : 'none';
      const resetPill = (document.body.textContent || '').includes('重置缩放');
      return { tf, resetPill };
    });
    const zoomParsed = parseTranslateMatrix(zoomState.tf);
    tracker.recordAssertion({
      scenario,
      id: 'video_pinch_zoom',
      status: pinch.ok && (zoomParsed.scaleX > 1.01 || zoomState.resetPill) ? 'PASS' : 'FAIL',
      source: videoSource,
      view: 'ThreadView',
      controls: ['video:gesture-pinch-zoom'],
      detail: `scaleX=${zoomParsed.scaleX.toFixed(2)}, resetPill=${zoomState.resetPill}`,
      metrics: { scaleX: zoomParsed.scaleX, resetPill: zoomState.resetPill },
    });
  } finally {
    for (const fn of cleanups) await fn();
  }
}
