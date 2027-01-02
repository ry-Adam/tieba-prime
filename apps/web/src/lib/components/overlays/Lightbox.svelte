<script lang="ts">
  import Check from 'lucide-svelte/icons/check';
  import ChevronLeft from 'lucide-svelte/icons/chevron-left';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Copy from 'lucide-svelte/icons/copy';
  import Download from 'lucide-svelte/icons/download';
  import ImageOff from 'lucide-svelte/icons/image-off';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import X from 'lucide-svelte/icons/x';
  import { copyText, saveBlob } from '$lib/actions';
  import { mediaStreamUrl } from '$lib/api';
  import { connection } from '$lib/stores/connection.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { createTimeoutSignal } from '$lib/utils/fetch';
  import type { IconType } from '$lib/utils/icon';
  import { lockScrollBleed } from '$lib/utils/keyboard';
  import { imageUrl } from '$lib/utils/links';
  import {
    LIGHTBOX_SWIPE,
    applyEdgeDamping,
    canDismissLongImageFromScroll,
    clampPanOffset,
    clampScale,
    computeDismissBackdropOpacity,
    computeDismissScale,
    computeGestureVelocity,
    computePanBounds,
    detectGestureAxis,
    distanceBetweenPoints,
    isLongImage,
    resolveLightboxSwipeStep,
    shouldDismissLightbox,
    type GestureAxis,
    type Point2D,
    type VelocitySample,
  } from '$lib/utils/media-gestures';

  let { images, thumbs = [], start }: { images: string[]; thumbs?: string[]; start: number } = $props();
  // svelte-ignore state_referenced_locally
  let index = $state(Math.max(0, Math.min(start, Math.max(0, images.length - 1))));
  let scale = $state(1);
  let offset = $state<Point2D>({ x: 0, y: 0 });
  let trackX = $state(0);
  let dismissY = $state(0);
  let dismissClosing = $state(false);
  let isAnimating = $state(false);
  let animMode = $state<'none' | 'slide' | 'dismiss'>('none');
  let pendingStep = $state<-1 | 0 | 1>(0);
  let viewportWidth = $state(typeof window !== 'undefined' ? window.innerWidth : 390);
  let viewportHeight = $state(typeof window !== 'undefined' ? window.innerHeight : 844);
  let zoomAnimating = $state(false);

  // Per-slide load/error status, retry nonce, and natural dimensions for long-image detection
  let slideStatus = $state<Record<string, 'loaded' | 'failed'>>({});
  let retryCounts = $state<Record<number, number>>({});
  let naturalSizes = $state<Record<string, { w: number; h: number }>>({});

  let dialog: HTMLDialogElement;
  let activeImgEl = $state<HTMLImageElement | null>(null);
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- imperative DOM ref map, never read in template/$derived
  const slideImgEls = new Map<number, HTMLImageElement>();
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- imperative DOM ref map, never read in template/$derived
  const slideScrollEls = new Map<number, HTMLDivElement>();

  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- imperative pointer tracking map, never read in template/$derived
  const pointers = new Map<number, Point2D>();
  let velocitySamples: VelocitySample[] = [];
  let gesture = {
    startX: 0,
    startY: 0,
    moved: false,
    axis: 'none' as GestureAxis,
    pinchStartDist: 0,
    pinchStartScale: 1,
    hadMultiTouch: false,
  };
  // Dedicated touch gesture tracking for long images so native vertical scrolling stays silky
  let longTouch = {
    active: false,
    startX: 0,
    startY: 0,
    startScrollTop: 0,
    moved: false,
    axis: 'none' as GestureAxis,
    intercepting: false,
    hadMultiTouch: false,
    pinchStartDist: 0,
    pinchStartScale: 1,
    lastTapTargetImg: false,
  };
  let longTouchSamples: VelocitySample[] = [];
  let lastTouchEventAt = 0;

  let lastTap = { time: 0, x: 0, y: 0 };
  let lastDoubleTapAt = 0;

  let animToken = 0;
  let animTimer: ReturnType<typeof setTimeout> | null = null;
  let zoomTimer: ReturnType<typeof setTimeout> | null = null;

  const slideStride = $derived(Math.max(1, viewportWidth) + LIGHTBOX_SWIPE.SLIDE_GAP);
  const current = $derived(imageUrl(images[index] ?? ''));
  const backdropOpacity = $derived(
    dismissClosing ? 0 : computeDismissBackdropOpacity(dismissY),
  );
  const dismissScale = $derived(
    dismissClosing ? 0.85 : computeDismissScale(dismissY),
  );

  interface SlideItem {
    idx: number;
    slot: -1 | 0 | 1;
    src: string;
    thumb: string;
    attempt: number;
    key: string;
    isCurrent: boolean;
    isLoaded: boolean;
    isFailed: boolean;
    isLong: boolean;
    slideTranslateY: number;
    slideScale: number;
  }

  const visibleSlides = $derived.by((): SlideItem[] => {
    const items: SlideItem[] = [];
    for (const slot of [-1, 0, 1] as const) {
      const idx = index + slot;
      if (idx < 0 || idx >= images.length) continue;
      const src = imageUrl(images[idx] ?? '');
      const thumb = thumbs[idx] ? imageUrl(thumbs[idx]!) : '';
      const attempt = retryCounts[idx] ?? 0;
      const key = `${idx}:${attempt}:${src}`;
      const status = slideStatus[key];
      const nat = naturalSizes[key];
      const isLong = Boolean(
        nat && isLongImage(nat.w, nat.h, viewportWidth, viewportHeight),
      );
      const isCurrent = slot === 0;
      items.push({
        idx,
        slot,
        src,
        thumb,
        attempt,
        key,
        isCurrent,
        isLoaded: status === 'loaded',
        isFailed: status === 'failed',
        isLong,
        slideTranslateY: isCurrent ? dismissY : 0,
        slideScale: isCurrent ? dismissScale : 1,
      });
    }
    return items;
  });

  const currentSlideIsLong = $derived(
    visibleSlides.find((s) => s.isCurrent)?.isLong ?? false,
  );

  const close = () => {
    clearAnimTimer();
    ui.lightbox = null;
  };

  let saving = $state(false);
  let copiedUrl = $state<string | null>(null);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  const copied = $derived(copiedUrl === current && Boolean(current));

  function clearAnimTimer() {
    if (animTimer) {
      clearTimeout(animTimer);
      animTimer = null;
    }
  }

  $effect(() => {
    return () => {
      clearAnimTimer();
      if (copyTimer) clearTimeout(copyTimer);
      if (zoomTimer) clearTimeout(zoomTimer);
    };
  });

  $effect(() => {
    // Keep activeImgEl synced and reset vertical scrollTop whenever switching slides
    const currentIdx = index;
    activeImgEl = slideImgEls.get(currentIdx) ?? null;
    const scroller = slideScrollEls.get(currentIdx);
    if (scroller && scroller.scrollTop !== 0) {
      scroller.scrollTop = 0;
    }
  });

  function recordNaturalSize(key: string, node: HTMLImageElement) {
    if (node.naturalWidth <= 0 || node.naturalHeight <= 0) return;
    const prev = naturalSizes[key];
    if (prev && prev.w === node.naturalWidth && prev.h === node.naturalHeight) return;
    naturalSizes = {
      ...naturalSizes,
      [key]: { w: node.naturalWidth, h: node.naturalHeight },
    };
  }

  function registerSlideImg(idx: number, key: string) {
    return (node: HTMLImageElement) => {
      slideImgEls.set(idx, node);
      if (idx === index) activeImgEl = node;
      if (node.complete && node.naturalWidth > 0) {
        recordNaturalSize(key, node);
        markSlideStatus(key, 'loaded');
      } else if (typeof node.decode === 'function') {
        // Proactively decode adjacent slides so swiping shows zero blank frame
        node.decode().then(
          () => {
            if (!node.isConnected) return;
            recordNaturalSize(key, node);
            markSlideStatus(key, 'loaded');
          },
          () => {
            // Ignore decode rejections here; onload/onerror will drive final state
          },
        );
      }
      return () => {
        if (slideImgEls.get(idx) === node) {
          slideImgEls.delete(idx);
          if (activeImgEl === node) activeImgEl = null;
        }
      };
    };
  }

  function registerSlideScroll(idx: number) {
    return (node: HTMLDivElement) => {
      slideScrollEls.set(idx, node);
      node.scrollTop = 0;

      const onTouchStart = (e: TouchEvent) => {
        if (idx !== index) return;
        const slideIsLong = visibleSlides.find((s) => s.idx === idx)?.isLong ?? false;
        if (!slideIsLong || scale > 1.01) return;
        if ((e.target as Element | null)?.closest('button')) return;
        if (dismissClosing) return;

        lastTouchEventAt = performance.now();
        if (isAnimating && animMode === 'slide') {
          flushPendingSlide();
        } else if (isAnimating && animMode === 'dismiss') {
          clearAnimTimer();
          animToken += 1;
          isAnimating = false;
          animMode = 'none';
        }

        if (e.touches.length === 2) {
          e.preventDefault();
          trackX = 0;
          dismissY = 0;
          const a = { x: e.touches[0]!.clientX, y: e.touches[0]!.clientY };
          const b = { x: e.touches[1]!.clientX, y: e.touches[1]!.clientY };
          longTouch = {
            ...longTouch,
            active: true,
            moved: true,
            axis: 'none',
            intercepting: true,
            hadMultiTouch: true,
            pinchStartDist: Math.max(1, distanceBetweenPoints(a, b)),
            pinchStartScale: scale,
          };
          return;
        }

        if (e.touches.length !== 1) return;
        const t = e.touches[0]!;
        longTouchSamples = [{ x: t.clientX, y: t.clientY, time: performance.now() }];
        longTouch = {
          active: true,
          startX: t.clientX,
          startY: t.clientY,
          startScrollTop: node.scrollTop,
          moved: false,
          axis: 'none',
          intercepting: false,
          hadMultiTouch: false,
          pinchStartDist: 0,
          pinchStartScale: scale,
          lastTapTargetImg: e.target instanceof HTMLImageElement,
        };
      };

      const onTouchMove = (e: TouchEvent) => {
        if (!longTouch.active || idx !== index) return;
        lastTouchEventAt = performance.now();

        if (e.touches.length >= 2) {
          e.preventDefault();
          const a = { x: e.touches[0]!.clientX, y: e.touches[0]!.clientY };
          const b = { x: e.touches[1]!.clientX, y: e.touches[1]!.clientY };
          const dist = distanceBetweenPoints(a, b);
          if (longTouch.pinchStartDist > 0) {
            zoom((longTouch.pinchStartScale * dist) / longTouch.pinchStartDist);
          }
          return;
        }

        if (longTouch.hadMultiTouch) return;
        const t = e.touches[0]!;
        const dx = t.clientX - longTouch.startX;
        const dy = t.clientY - longTouch.startY;
        if (Math.hypot(dx, dy) > 6) longTouch.moved = true;

        longTouchSamples.push({ x: t.clientX, y: t.clientY, time: performance.now() });
        if (longTouchSamples.length > 10) longTouchSamples.shift();

        if (longTouch.axis === 'none') {
          const axis = detectGestureAxis(dx, dy, LIGHTBOX_SWIPE.AXIS_LOCK_PX);
          if (axis === 'none') return;
          longTouch.axis = axis;
          if (axis === 'horizontal') {
            longTouch.intercepting = true;
          } else {
            // Vertical drag: only intercept to dismiss if already at top AND dragging downward
            const allowDismiss =
              canDismissLongImageFromScroll(true, longTouch.startScrollTop, dy) &&
              canDismissLongImageFromScroll(true, node.scrollTop, dy);
            longTouch.intercepting = allowDismiss;
          }
        }

        if (!longTouch.intercepting) {
          // Let native vertical inertial scroll run smoothly
          return;
        }

        e.preventDefault();
        if (longTouch.axis === 'horizontal') {
          trackX = applyEdgeDamping(dx, index > 0, index < images.length - 1);
        } else if (longTouch.axis === 'vertical') {
          dismissY = Math.max(0, dy);
        }
      };

      const onTouchEnd = (e: TouchEvent) => {
        if (!longTouch.active) return;
        lastTouchEventAt = performance.now();
        if (e.touches.length > 0) return;

        const state = { ...longTouch };
        const samples = longTouchSamples;
        longTouchSamples = [];
        longTouch.active = false;
        longTouch.axis = 'none';
        longTouch.intercepting = false;
        longTouch.hadMultiTouch = false;

        if (state.hadMultiTouch) {
          if (scale < 1.05) resetZoom(true);
          lastTap = { time: 0, x: 0, y: 0 };
          return;
        }

        const t = e.changedTouches[0];
        const endX = t ? t.clientX : state.startX;
        const endY = t ? t.clientY : state.startY;
        const dx = endX - state.startX;
        const dy = endY - state.startY;
        const { vx, vy } = computeGestureVelocity(samples);

        if (state.intercepting && state.axis === 'horizontal') {
          lastTap = { time: 0, x: 0, y: 0 };
          const step = resolveLightboxSwipeStep({
            dragX: dx,
            viewportWidth: Math.max(1, viewportWidth),
            velocityX: vx,
            canGoPrev: index > 0,
            canGoNext: index < images.length - 1,
          });
          animateSlide(step);
          return;
        }

        if (state.intercepting && state.axis === 'vertical') {
          lastTap = { time: 0, x: 0, y: 0 };
          if (shouldDismissLightbox(dy, vy)) {
            animateDismissClose();
          } else {
            animateDismissBack();
          }
          return;
        }

        if (!state.moved && state.lastTapTargetImg) {
          const now = performance.now();
          const dt = now - lastTap.time;
          const dist = Math.hypot(endX - lastTap.x, endY - lastTap.y);
          if (dt > 0 && dt < LIGHTBOX_SWIPE.DOUBLE_TAP_MS && dist < LIGHTBOX_SWIPE.DOUBLE_TAP_DIST_PX) {
            lastTap = { time: 0, x: 0, y: 0 };
            lastDoubleTapAt = now;
            if (scale > 1.01) resetZoom(true);
            else zoom(LIGHTBOX_SWIPE.DOUBLE_TAP_SCALE, { x: endX, y: endY }, true);
            return;
          }
          lastTap = { time: now, x: endX, y: endY };
        }
      };

      const onTouchCancel = () => {
        if (!longTouch.active) return;
        longTouch.active = false;
        longTouch.axis = 'none';
        longTouch.intercepting = false;
        longTouch.hadMultiTouch = false;
        longTouchSamples = [];
        if (trackX !== 0) animateSlide(0);
        if (dismissY !== 0) animateDismissBack();
      };

      node.addEventListener('touchstart', onTouchStart, { passive: false });
      node.addEventListener('touchmove', onTouchMove, { passive: false });
      node.addEventListener('touchend', onTouchEnd, { passive: false });
      node.addEventListener('touchcancel', onTouchCancel, { passive: false });

      return () => {
        node.removeEventListener('touchstart', onTouchStart);
        node.removeEventListener('touchmove', onTouchMove);
        node.removeEventListener('touchend', onTouchEnd);
        node.removeEventListener('touchcancel', onTouchCancel);
        if (slideScrollEls.get(idx) === node) {
          slideScrollEls.delete(idx);
        }
      };
    };
  }

  function markSlideStatus(key: string, status: 'loaded' | 'failed') {
    if (slideStatus[key] === status) return;
    slideStatus = { ...slideStatus, [key]: status };
  }

  function extensionFromType(contentType: string): string {
    const mime = contentType.split(';')[0]?.trim().toLowerCase() ?? '';
    if (mime === 'image/jpeg' || mime === 'image/jpg') return 'jpg';
    if (mime === 'image/png') return 'png';
    if (mime === 'image/webp') return 'webp';
    if (mime === 'image/gif') return 'gif';
    if (mime === 'image/avif') return 'avif';
    if (mime === 'image/bmp') return 'bmp';
    if (mime === 'image/svg+xml') return 'svg';
    return 'jpg';
  }

  function dataUrlToBlob(url: string): Blob | null {
    if (!url.startsWith('data:')) return null;
    const comma = url.indexOf(',');
    if (comma < 0) return null;
    const meta = url.slice(5, comma);
    const payload = url.slice(comma + 1);
    const parts = meta.split(';').filter(Boolean);
    const isBase64 = parts.includes('base64');
    const mime = parts.find((p) => p.includes('/')) || 'application/octet-stream';
    if (isBase64) {
      const bin = atob(payload);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      return new Blob([bytes], { type: mime });
    }
    return new Blob([decodeURIComponent(payload)], { type: mime });
  }

  async function copyImageLink() {
    if (!current) return;
    await copyText(current, '已复制图片链接');
    copiedUrl = current;
    if (copyTimer) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => (copiedUrl = null), 1800);
  }

  async function fetchImageBlob(url: string, withAuth = false): Promise<Blob> {
    const headers: Record<string, string> = {};
    if (withAuth && connection.token) headers.Authorization = `Bearer ${connection.token}`;
    const reqTimeout = createTimeoutSignal(30_000);
    try {
      const res = await fetch(url, { headers, signal: reqTimeout.signal });
      if (!res.ok) throw new Error('download');
      const contentType = res.headers.get('content-type')?.toLowerCase() ?? '';
      if (contentType.includes('text/html') || contentType.includes('application/json')) {
        throw new Error('invalid-content');
      }
      const blob = await res.blob();
      if (blob.size === 0) throw new Error('empty');
      return blob;
    } finally {
      reqTimeout.cleanup();
    }
  }

  async function saveImage() {
    if (!current || saving) return;
    saving = true;
    try {
      let blob: Blob;
      const inlineBlob = dataUrlToBlob(current);
      if (inlineBlob) {
        blob = inlineBlob;
      } else {
        try {
          blob = await fetchImageBlob(mediaStreamUrl(current, connection.baseUrl), true);
        } catch {
          blob = await fetchImageBlob(current);
        }
      }
      const filename = `tieba-image-${Date.now()}.${extensionFromType(blob.type)}`;
      const location = await saveBlob(filename, blob);
      ui.toast(location ? `图片已保存到${location}` : '图片已保存', 'success');
    } catch {
      await copyText(current, '已复制图片链接，可长按图片保存');
    } finally {
      saving = false;
    }
  }

  function resetZoom(animate = false) {
    if (animate) {
      triggerZoomTransition();
    }
    scale = 1;
    offset = { x: 0, y: 0 };
  }

  function triggerZoomTransition() {
    zoomAnimating = true;
    if (zoomTimer) clearTimeout(zoomTimer);
    zoomTimer = setTimeout(() => {
      zoomAnimating = false;
      zoomTimer = null;
    }, 220);
  }

  function clampOffsetForScale(next: Point2D, s = scale): Point2D {
    if (s <= LIGHTBOX_SWIPE.MIN_SCALE) return { x: 0, y: 0 };
    const vw = viewportWidth || dialog?.clientWidth || window.innerWidth || 0;
    const vh = viewportHeight || dialog?.clientHeight || window.innerHeight || 0;
    const baseW = activeImgEl?.clientWidth || vw;
    const baseH = activeImgEl?.clientHeight || vh;
    const bounds = computePanBounds(vw, vh, baseW, baseH, s);
    return clampPanOffset(next, bounds);
  }

  function zoom(next: number, anchor?: Point2D, animate = false) {
    const prevScale = scale;
    const targetScale = clampScale(next, LIGHTBOX_SWIPE.MIN_SCALE, LIGHTBOX_SWIPE.MAX_SCALE);
    if (animate) triggerZoomTransition();
    if (targetScale <= 1.001) {
      scale = 1;
      offset = { x: 0, y: 0 };
      return;
    }
    let nextOffset = offset;
    if (anchor && prevScale > 0 && targetScale > prevScale) {
      const rect = dialog?.getBoundingClientRect();
      const cx = (rect?.left ?? 0) + (rect?.width ?? viewportWidth) / 2;
      const cy = (rect?.top ?? 0) + (rect?.height ?? viewportHeight) / 2;
      const ratio = targetScale / prevScale;
      nextOffset = {
        x: (offset.x - (anchor.x - cx)) * ratio + (anchor.x - cx),
        y: (offset.y - (anchor.y - cy)) * ratio + (anchor.y - cy),
      };
    }
    scale = targetScale;
    offset = clampOffsetForScale(nextOffset, targetScale);
  }

  function flushPendingSlide() {
    if (animMode !== 'slide') return;
    clearAnimTimer();
    animToken += 1;
    const step = pendingStep;
    pendingStep = 0;
    isAnimating = false;
    animMode = 'none';
    trackX = 0;
    if (step !== 0) {
      const nextIdx = index + step;
      if (nextIdx >= 0 && nextIdx < images.length) {
        index = nextIdx;
        resetZoom(false);
        const scroller = slideScrollEls.get(nextIdx);
        if (scroller) scroller.scrollTop = 0;
      }
    }
  }

  function commitSlide(token: number) {
    if (token !== animToken) return;
    flushPendingSlide();
  }

  function animateSlide(step: -1 | 0 | 1) {
    const targetIdx = index + step;
    if (step !== 0 && (targetIdx < 0 || targetIdx >= images.length)) {
      step = 0;
    }
    clearAnimTimer();
    const token = ++animToken;
    pendingStep = step;
    animMode = 'slide';
    isAnimating = true;
    trackX = step === 0 ? 0 : -step * slideStride;
    animTimer = setTimeout(() => commitSlide(token), LIGHTBOX_SWIPE.SLIDE_ANIMATION_MS + 60);
  }

  function animateDismissBack() {
    clearAnimTimer();
    const token = ++animToken;
    animMode = 'dismiss';
    isAnimating = true;
    dismissY = 0;
    animTimer = setTimeout(() => {
      if (token !== animToken) return;
      isAnimating = false;
      animMode = 'none';
    }, 240);
  }

  function animateDismissClose() {
    clearAnimTimer();
    const token = ++animToken;
    animMode = 'dismiss';
    isAnimating = true;
    dismissClosing = true;
    dismissY = Math.max(240, viewportHeight * 0.45);
    animTimer = setTimeout(() => {
      if (token !== animToken) return;
      close();
    }, 170);
  }

  function go(step: -1 | 1) {
    if (images.length < 2) return;
    if (isAnimating && animMode === 'slide') flushPendingSlide();
    const target = index + step;
    if (target >= 0 && target < images.length) {
      resetZoom(false);
      animateSlide(step);
    } else {
      // Wrap around cleanly for desktop arrow buttons / keyboard navigation
      index = (target + images.length) % images.length;
      trackX = 0;
      dismissY = 0;
      resetZoom(false);
      const scroller = slideScrollEls.get(index);
      if (scroller) scroller.scrollTop = 0;
    }
  }

  function handleTrackTransitionEnd(e: TransitionEvent) {
    if (e.target !== e.currentTarget || e.propertyName !== 'transform') return;
    if (animMode === 'slide') {
      commitSlide(animToken);
    }
  }

  $effect(() => {
    dialog.showModal();
    return ui.pushLayer('lightbox', close);
  });

  const spread = (): number => {
    const [a, b] = [...pointers.values()];
    if (!a || !b) return 0;
    return distanceBetweenPoints(a, b);
  };

  function pushVelocitySample(x: number, y: number, time: number) {
    velocitySamples.push({ x, y, time });
    if (velocitySamples.length > 10) velocitySamples.shift();
  }

  function down(e: PointerEvent) {
    if (e.button !== 0 && e.pointerType === 'mouse') return;
    if ((e.target as Element | null)?.closest('button')) return;
    if (dismissClosing) return;
    // Touch gestures on unzoomed long images are handled by registerSlideScroll's non-passive touch listeners
    if (currentSlideIsLong && scale <= 1.01 && e.pointerType === 'touch') return;

    if (isAnimating && animMode === 'slide') {
      flushPendingSlide();
    } else if (isAnimating && animMode === 'dismiss') {
      clearAnimTimer();
      animToken += 1;
      isAnimating = false;
      animMode = 'none';
    }

    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });

    if (pointers.size === 1) {
      velocitySamples = [];
      pushVelocitySample(e.clientX, e.clientY, performance.now());
      gesture = {
        startX: e.clientX,
        startY: e.clientY,
        moved: false,
        axis: 'none',
        pinchStartDist: 0,
        pinchStartScale: scale,
        hadMultiTouch: false,
      };
    } else if (pointers.size === 2) {
      // Cancel any in-progress swipe/dismiss before pinching
      trackX = 0;
      dismissY = 0;
      gesture = {
        ...gesture,
        pinchStartDist: spread(),
        pinchStartScale: scale,
        moved: true,
        axis: 'none',
        hadMultiTouch: true,
      };
    }
  }

  function move(e: PointerEvent) {
    const last = pointers.get(e.pointerId);
    if (!last) return;
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });

    const dx = e.clientX - gesture.startX;
    const dy = e.clientY - gesture.startY;
    if (Math.hypot(dx, dy) > 6) gesture.moved = true;

    if (pointers.size === 2) {
      const dist = spread();
      if (gesture.pinchStartDist > 0) {
        zoom((gesture.pinchStartScale * dist) / gesture.pinchStartDist);
      }
      return;
    }

    if (pointers.size !== 1 || gesture.hadMultiTouch) return;
    pushVelocitySample(e.clientX, e.clientY, performance.now());

    // When zoomed in, pan the active image within bounds
    if (scale > 1.01) {
      offset = clampOffsetForScale({
        x: offset.x + (e.clientX - last.x),
        y: offset.y + (e.clientY - last.y),
      });
      return;
    }

    // Lock gesture axis cleanly on first >8px movement
    if (gesture.axis === 'none') {
      gesture.axis = detectGestureAxis(dx, dy, LIGHTBOX_SWIPE.AXIS_LOCK_PX);
    }

    if (gesture.axis === 'horizontal') {
      trackX = applyEdgeDamping(dx, index > 0, index < images.length - 1);
    } else if (gesture.axis === 'vertical') {
      const scroller = slideScrollEls.get(index);
      if (canDismissLongImageFromScroll(currentSlideIsLong, scroller?.scrollTop ?? 0, dy)) {
        dismissY = Math.max(0, dy);
      }
    }
  }

  function finishPointer(e: PointerEvent, cancelled = false) {
    if (!pointers.delete(e.pointerId)) return;
    if (pointers.size > 0) {
      // Transitioning from 2 fingers down to 1: keep current zoom cleanly without jumping
      const [remaining] = pointers.values();
      if (remaining) {
        gesture.startX = remaining.x;
        gesture.startY = remaining.y;
      }
      return;
    }

    const wasMultiTouch = gesture.hadMultiTouch;
    const axis = gesture.axis;
    const wasMoved = gesture.moved;
    const dx = e.clientX - gesture.startX;
    const dy = e.clientY - gesture.startY;
    const { vx, vy } = computeGestureVelocity(velocitySamples);
    velocitySamples = [];
    gesture.axis = 'none';
    gesture.hadMultiTouch = false;

    if (wasMultiTouch) {
      if (scale < 1.05) resetZoom(true);
      lastTap = { time: 0, x: 0, y: 0 };
      return;
    }

    if (cancelled) {
      if (trackX !== 0) animateSlide(0);
      if (dismissY !== 0) animateDismissBack();
      return;
    }

    if (scale <= 1.01 && axis === 'horizontal') {
      lastTap = { time: 0, x: 0, y: 0 };
      const step = resolveLightboxSwipeStep({
        dragX: dx,
        viewportWidth: Math.max(1, viewportWidth),
        velocityX: vx,
        canGoPrev: index > 0,
        canGoNext: index < images.length - 1,
      });
      animateSlide(step);
      return;
    }

    if (scale <= 1.01 && axis === 'vertical') {
      lastTap = { time: 0, x: 0, y: 0 };
      if (dismissY > 0 && shouldDismissLightbox(dy, vy)) {
        animateDismissClose();
      } else if (dismissY !== 0) {
        animateDismissBack();
      }
      return;
    }

    if (!wasMoved && e.pointerType !== 'mouse' && e.target instanceof HTMLImageElement) {
      const now = performance.now();
      const dt = now - lastTap.time;
      const dist = Math.hypot(e.clientX - lastTap.x, e.clientY - lastTap.y);
      if (dt > 0 && dt < LIGHTBOX_SWIPE.DOUBLE_TAP_MS && dist < LIGHTBOX_SWIPE.DOUBLE_TAP_DIST_PX) {
        lastTap = { time: 0, x: 0, y: 0 };
        lastDoubleTapAt = now;
        if (scale > 1.01) resetZoom(true);
        else zoom(LIGHTBOX_SWIPE.DOUBLE_TAP_SCALE, { x: e.clientX, y: e.clientY }, true);
        return;
      }
      lastTap = { time: now, x: e.clientX, y: e.clientY };
      return;
    }

    lastTap = { time: 0, x: 0, y: 0 };
    if (!wasMoved && !(e.target instanceof HTMLImageElement)) {
      close();
    }
  }

  function retrySlide(idx: number) {
    const src = imageUrl(images[idx] ?? '');
    const oldAttempt = retryCounts[idx] ?? 0;
    const oldKey = `${idx}:${oldAttempt}:${src}`;
    const nextStatus = { ...slideStatus };
    delete nextStatus[oldKey];
    slideStatus = nextStatus;
    retryCounts = { ...retryCounts, [idx]: oldAttempt + 1 };
  }
</script>

<!-- svelte-ignore a11y_no_redundant_roles -->
<dialog
  bind:this={dialog}
  role="dialog"
  aria-modal="true"
  aria-label="看图"
  class="m-0 size-full max-h-none max-w-none overflow-hidden border-0 p-0 text-white"
  style:background-color="rgba(0, 0, 0, {(0.92 * backdropOpacity).toFixed(3)})"
  style:transition={isAnimating && animMode === 'dismiss' ? 'background-color 200ms ease-out' : 'none'}
  {@attach lockScrollBleed}
  oncancel={(e) => {
    e.preventDefault();
    close();
  }}
  onkeydown={(e) => {
    if (e.key === 'ArrowLeft') go(-1);
    if (e.key === 'ArrowRight') go(1);
  }}
>
  <div
    class="relative size-full overflow-hidden select-none {currentSlideIsLong && scale <= 1.01 ? 'touch-pan-y' : 'touch-none'}"
    role="presentation"
    bind:clientWidth={viewportWidth}
    bind:clientHeight={viewportHeight}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={(e) => finishPointer(e, false)}
    onpointercancel={(e) => finishPointer(e, true)}
    onwheel={(e) => {
      // Allow native vertical wheel scrolling on unzoomed long images unless Ctrl pinch-zooming
      if (currentSlideIsLong && scale <= 1.01 && !e.ctrlKey) return;
      e.preventDefault();
      zoom(scale * (e.deltaY < 0 ? 1.18 : 1 / 1.18), { x: e.clientX, y: e.clientY });
    }}
    ondblclick={(e) => {
      if ((e.target as Element | null)?.closest('button')) return;
      if (performance.now() - lastDoubleTapAt < 500 || performance.now() - lastTouchEventAt < 400) return;
      if (scale > 1.01) resetZoom(true);
      else zoom(LIGHTBOX_SWIPE.DOUBLE_TAP_SCALE, { x: e.clientX, y: e.clientY }, true);
    }}
  >
    <div
      class="relative size-full will-change-transform"
      style:transform="translate3d({trackX}px, 0, 0)"
      style:transition={isAnimating && animMode === 'slide'
        ? `transform ${LIGHTBOX_SWIPE.SLIDE_ANIMATION_MS}ms cubic-bezier(0.22, 1, 0.36, 1)`
        : 'none'}
      ontransitionend={handleTrackTransitionEnd}
    >
      {#each visibleSlides as slide (slide.idx)}
        <div
          class="absolute inset-0 flex will-change-transform {slide.isLong && scale <= 1.01
            ? 'touch-pan-y items-start justify-center overflow-x-hidden overflow-y-auto overscroll-contain p-0 [-webkit-overflow-scrolling:touch]'
            : 'items-center justify-center overflow-hidden p-4'}"
          style:transform="translate3d({slide.slot * slideStride}px, {slide.slideTranslateY}px, 0) scale({slide.slideScale})"
          style:transition={slide.isCurrent && isAnimating && animMode === 'dismiss'
            ? 'transform 200ms cubic-bezier(0.22, 1, 0.36, 1)'
            : 'none'}
          aria-hidden={!slide.isCurrent}
          {@attach registerSlideScroll(slide.idx)}
        >
          {#if slide.isFailed}
            <div class="my-auto flex flex-col items-center gap-3 text-sm text-white/80">
              <ImageOff size={28} />图片加载失败
              <button
                type="button"
                class="h-10 rounded-lg border border-white/40 px-4 hover:bg-white/10"
                onpointerdown={(e) => e.stopPropagation()}
                onclick={() => retrySlide(slide.idx)}
              >重试</button>
            </div>
          {:else}
            {#if !slide.isLoaded}
              {#if slide.thumb && slide.thumb !== slide.src}
                <img
                  src={slide.thumb}
                  alt=""
                  aria-hidden="true"
                  referrerpolicy="no-referrer"
                  class="pointer-events-none absolute inset-4 m-auto max-h-[calc(100%-2rem)] max-w-[calc(100%-2rem)] scale-[1.02] object-contain opacity-55 blur-md"
                />
              {/if}
              {#if slide.isCurrent}
                <div
                  class="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-2 text-white/85"
                  role="status"
                  aria-live="polite"
                >
                  <LoaderCircle size={26} class="animate-spin drop-shadow-sm" />
                  <span class="rounded-full bg-black/45 px-2.5 py-0.5 text-xs backdrop-blur-xs">正在加载原图…</span>
                </div>
              {/if}
            {/if}
            {#key slide.attempt}
              <img
                src={slide.src}
                alt="第 {slide.idx + 1} 张，共 {images.length} 张"
                draggable="false"
                decoding="async"
                loading="eager"
                referrerpolicy="no-referrer"
                class="relative select-none {slide.isLong && scale <= 1.01
                  ? 'h-auto w-full object-cover object-top'
                  : 'max-h-full max-w-full object-contain'} {slide.isLoaded ? 'opacity-100' : 'opacity-0'} {slide.isCurrent && scale > 1.01 ? 'cursor-grab active:cursor-grabbing' : 'cursor-zoom-in'}"
                style:transform={slide.isCurrent
                  ? `translate3d(${offset.x}px, ${offset.y}px, 0) scale(${scale})`
                  : 'none'}
                style:transition={slide.isCurrent && zoomAnimating
                  ? 'transform 200ms cubic-bezier(0.22, 1, 0.36, 1)'
                  : 'none'}
                {@attach registerSlideImg(slide.idx, slide.key)}
                onload={(e) => {
                  recordNaturalSize(slide.key, e.currentTarget as HTMLImageElement);
                  markSlideStatus(slide.key, 'loaded');
                }}
                onerror={() => markSlideStatus(slide.key, 'failed')}
              />
            {/key}
          {/if}
        </div>
      {/each}
    </div>
  </div>
  {#snippet control(label: string, position: string, Icon: IconType, run: () => void, busy = false)}
    <button
      type="button"
      class="absolute flex size-11 items-center justify-center rounded-full bg-black/50 transition-colors hover:bg-white/20 disabled:cursor-wait disabled:opacity-70 {position}"
      aria-label={label}
      disabled={busy}
      onpointerdown={(e) => e.stopPropagation()}
      onclick={run}
    >
      {#if busy}
        <LoaderCircle size={20} class="animate-spin" />
      {:else}
        <Icon size={20} />
      {/if}
    </button>
  {/snippet}
  {@render control('关闭', 'top-[max(16px,env(safe-area-inset-top,0px))] right-[max(16px,env(safe-area-inset-right,0px))]', X, close)}
  {@render control('复制图片链接', 'top-[max(16px,env(safe-area-inset-top,0px))] right-[calc(max(16px,env(safe-area-inset-right,0px))+3.5rem)]', copied ? Check : Copy, () => void copyImageLink())}
  {@render control('保存原图', 'top-[max(16px,env(safe-area-inset-top,0px))] right-[calc(max(16px,env(safe-area-inset-right,0px))+7rem)]', Download, () => void saveImage(), saving)}
  {#if images.length > 1}
    {@render control('上一张', 'top-1/2 left-[max(16px,env(safe-area-inset-left,0px))] -translate-y-1/2 max-md:hidden', ChevronLeft, () => go(-1))}
    {@render control('下一张', 'top-1/2 right-[max(16px,env(safe-area-inset-right,0px))] -translate-y-1/2 max-md:hidden', ChevronRight, () => go(1))}
    <span
      class="pointer-events-none absolute bottom-[max(24px,env(safe-area-inset-bottom,0px))] left-1/2 -translate-x-1/2 rounded-full bg-black/50 px-3 py-1 text-sm tabular-nums"
      style:opacity={backdropOpacity}
    >{index + 1} / {images.length}</span>
  {/if}
</dialog>
